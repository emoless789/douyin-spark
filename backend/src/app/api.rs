use crate::middleware::auth::{
    AuthUser, clear_session_cookie_value, dummy_password_hash, hash_password, issue_session,
    read_session_token, session_cookie_value, token_hash, verify_password,
};
use crate::common::error::ApiError;
use crate::domain::models::{
    Delivery, DouyinAccount, Schedule, Spark, SparkMessage, SparkStatus, StickerMessage, TONES,
    User, UserState, StateSnapshot, schedule_message,
};
use crate::domain::seed;
use crate::app::settings;
use crate::app::state::AppState;
use crate::domain::time_util::is_valid_time;
use crate::common::util::now_ms;
use axum::Json;
use axum::extract::{
    ConnectInfo, DefaultBodyLimit, FromRequestParts, Path, Query, Request, State,
};
use axum::http::header::{self, HeaderMap, HeaderValue};
use axum::http::request::Parts;
use axum::http::{Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::Router;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::net::SocketAddr;
use std::time::Instant;
use tower_http::cors::{AllowOrigin, CorsLayer};
use url::Url;
use uuid::Uuid;

// ---------------------------------------------------------------------------
// Validation helpers
// ---------------------------------------------------------------------------

/// Client address for rate limiting. Falls back to a shared `"ip:local"`
/// bucket when the server was not started with connect info (tests).
pub(crate) struct ClientIp(pub(crate) String);

impl FromRequestParts<AppState> for ClientIp {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(
        parts: &mut Parts,
        _state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let key = parts
            .extensions
            .get::<ConnectInfo<SocketAddr>>()
            .map(|ConnectInfo(addr)| format!("ip:{}", addr.ip()))
            .unwrap_or_else(|| "ip:local".to_string());
        Ok(Self(key))
    }
}

pub(crate) fn enforce_rate(
    state: &AppState,
    bucket: &str,
    key: &str,
    limit: u32,
    window_ms: i64,
) -> Result<(), ApiError> {
    state
        .rate
        .check(&format!("{bucket}:{key}"), limit, window_ms, now_ms())
        .map_err(|retry_after| {
            ApiError::TooManyRequests(format!("操作过于频繁，请约 {retry_after} 秒后再试"))
        })
}

fn internal<E: std::fmt::Display>(err: E) -> ApiError {
    ApiError::Internal(anyhow::anyhow!("{err}"))
}

fn validate_name(raw: &str) -> Result<String, ApiError> {
    let name = raw.trim();
    let count = name.chars().count();
    if count == 0 {
        return Err(ApiError::bad_request("昵称不能为空"));
    }
    if count > 20 {
        return Err(ApiError::bad_request("昵称最多 20 个字符"));
    }
    if name.chars().any(|c| c.is_control()) {
        return Err(ApiError::bad_request("昵称包含无效字符"));
    }
    Ok(name.to_string())
}

pub(crate) fn validate_email(raw: &str) -> Result<String, ApiError> {
    let email = raw.trim();
    if email.is_empty() {
        return Err(ApiError::bad_request("邮箱不能为空"));
    }
    if email.len() > 254 || email.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(ApiError::bad_request("邮箱格式不正确"));
    }
    let Some((local, domain)) = email.split_once('@') else {
        return Err(ApiError::bad_request("邮箱格式不正确"));
    };
    if local.is_empty()
        || domain.is_empty()
        || domain.contains('@')
        || !domain.contains('.')
        || domain.starts_with('.')
        || domain.ends_with('.')
    {
        return Err(ApiError::bad_request("邮箱格式不正确"));
    }
    Ok(email.to_string())
}

fn validate_password(password: &str) -> Result<(), ApiError> {
    let len = password.chars().count();
    if len < 6 {
        return Err(ApiError::bad_request("密码至少需要 6 位"));
    }
    if len > 128 {
        return Err(ApiError::bad_request("密码太长"));
    }
    Ok(())
}

fn clean_message(raw: SparkMessage) -> Result<SparkMessage, ApiError> {
    match raw {
        SparkMessage::Text(text) => {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                return Err(ApiError::bad_request("文案不能为空"));
            }
            if trimmed.chars().count() > 200 {
                return Err(ApiError::bad_request("单条文案最多 200 个字符"));
            }
            Ok(SparkMessage::Text(trimmed.to_string()))
        }
        SparkMessage::Sticker(sticker) => {
            let sticker_id = sticker.sticker_id.trim();
            if sticker_id.is_empty() || sticker_id.chars().count() > 128 {
                return Err(ApiError::bad_request("表情标识无效"));
            }
            let name = sticker.name.trim();
            if name.chars().count() > 64 {
                return Err(ApiError::bad_request("表情名称太长"));
            }
            let url = sticker.url.trim();
            if url.chars().count() > 2048
                || !crate::modules::douyin::is_allowed_sticker_url(url)
            {
                return Err(ApiError::bad_request("表情链接无效，请重新选择表情"));
            }
            let dim = |value: Option<u32>| value.filter(|n| (1..=1024).contains(n));
            Ok(SparkMessage::Sticker(StickerMessage {
                sticker_id: sticker_id.to_string(),
                name: name.to_string(),
                url: url.to_string(),
                width: dim(sticker.width),
                height: dim(sticker.height),
            }))
        }
    }
}

fn clean_time(raw: &str) -> Result<String, ApiError> {
    let time = raw.trim();
    if !is_valid_time(time) {
        return Err(ApiError::bad_request("时间格式应为 HH:mm"));
    }
    Ok(time.to_string())
}

/// Normalises a batch id list: trims, drops blanks and duplicates, and caps
/// the size so one request cannot fan out unbounded work.
fn clean_ids(
    raw: &[String],
    empty_message: &str,
    too_many_message: &str,
) -> Result<Vec<String>, ApiError> {
    let mut seen = HashSet::new();
    let mut ids = Vec::with_capacity(raw.len());
    for id in raw {
        let id = id.trim();
        if id.is_empty() {
            continue;
        }
        if seen.insert(id.to_string()) {
            ids.push(id.to_string());
        }
    }
    if ids.is_empty() {
        return Err(ApiError::bad_request(empty_message));
    }
    if ids.len() > 200 {
        return Err(ApiError::bad_request(too_many_message));
    }
    Ok(ids)
}

async fn view_for_user(state: &AppState, user_id: &str) -> Result<StateSnapshot, ApiError> {
    let row = state
        .db
        .find_user_by_id(user_id)
        .await
        .map_err(internal)?
        .ok_or_else(|| ApiError::not_found("用户不存在"))?;
    let current = settings::load_or_default(state).await;
    Ok(StateSnapshot {
        user: User {
            name: row.name,
            email: row.email,
        },
        data: row.data,
        fallback_poll_secs: current.fallback_poll_secs,
    })
}

// ---------------------------------------------------------------------------
// Health
// ---------------------------------------------------------------------------

pub(crate) async fn health(State(state): State<AppState>) -> Json<Value> {
    let signer = state.douyin.signer_health().await.ok();
    let current = settings::load_or_default(&state).await;
    let worker = state.douyin.playwright_health(&current).await.ok();
    let playwright_ready = worker
        .as_ref()
        .is_some_and(|w| w.ok && w.playwright && !w.browser.is_empty());
    let configured = !current.playwright_executable.trim().is_empty();
    Json(json!({
        "ok": true,
        "service": "douyin-fire",
        "version": env!("CARGO_PKG_VERSION"),
        "signer": signer.is_some(),
        "signer_bdms": signer.as_ref().map(|h| h.bdms.clone()),
        // Which sign-in methods the connect panel should offer. Enforced
        // server-side by the login endpoints as well.
        "loginMethods": current.login_methods,
        // Whether the optional Playwright login worker is reachable and can
        // launch a browser right now (the protocol signer is unaffected).
        "playwright": {
            "ready": playwright_ready,
            "worker": worker.is_some(),
            "browser": worker
                .as_ref()
                .map(|w| w.browser.clone())
                .filter(|b| !b.is_empty() || configured)
                .map(Value::String)
                .unwrap_or(Value::Null),
            "error": worker
                .as_ref()
                .map(|w| w.error.clone())
                .filter(|e| !e.is_empty()),
        },
    }))
}

// ---------------------------------------------------------------------------
// Auth
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
pub(crate) struct RegisterReq {
    name: String,
    email: String,
    password: String,
    #[serde(default)]
    code: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct EmailCodeReq {
    email: String,
}

/// Sends a registration code to an unregistered address. Rate limited per
/// address (one per minute) and per client IP.
pub(crate) async fn send_email_code(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    Json(req): Json<EmailCodeReq>,
) -> Result<Json<Value>, ApiError> {
    let settings = crate::infrastructure::email::load_settings(&state).await?;
    if !settings.enabled {
        return Err(ApiError::unavailable("邮箱验证码服务未开启"));
    }
    let email = validate_email(&req.email)?;
    if email.contains(['"', '\\']) {
        return Err(ApiError::bad_request("邮箱地址包含不支持的字符"));
    }
    let lower = email.to_lowercase();
    enforce_rate(&state, "email_code_ip", &ip, 10, 600_000)?;
    enforce_rate(&state, "email_code_email", &lower, 1, 60_000)?;
    if state
        .db
        .find_user_by_email(&lower)
        .await
        .map_err(internal)?
        .is_some()
    {
        return Err(ApiError::conflict("该邮箱已注册"));
    }
    let code = crate::infrastructure::email::generate_code();
    let now = now_ms();
    let ttl_secs = settings.code_ttl_minutes.clamp(1, 30) * 60;
    state
        .db
        .save_email_code(
            &lower,
            crate::infrastructure::email::PURPOSE_REGISTER,
            &crate::infrastructure::email::code_hash(&lower, &code),
            now,
            now + ttl_secs * 1000,
        )
        .await?;
    let outcome = crate::infrastructure::email::send_code(&settings, &email, &code).await;
    crate::infrastructure::email::record_attempt(
        &state,
        crate::infrastructure::email::PURPOSE_REGISTER,
        &email,
        &settings.provider,
        &ip,
        &outcome,
    )
    .await;
    outcome.map_err(ApiError::BadGateway)?;
    Ok(Json(json!({ "ok": true, "expiresInSeconds": ttl_secs })))
}

/// Sends a code to the address a signed-in user wants to switch to.
/// `update_profile` only accepts an email change with a valid code for it.
pub(crate) async fn send_email_change_code(
    State(state): State<AppState>,
    user: AuthUser,
    ClientIp(ip): ClientIp,
    Json(req): Json<EmailCodeReq>,
) -> Result<Json<Value>, ApiError> {
    let settings = crate::infrastructure::email::load_settings(&state).await?;
    if !settings.enabled {
        return Err(ApiError::unavailable("邮箱验证码服务未开启"));
    }
    let email = validate_email(&req.email)?;
    if email.contains(['"', '\\']) {
        return Err(ApiError::bad_request("邮箱地址包含不支持的字符"));
    }
    let row = state
        .db
        .find_user_by_id(&user.id)
        .await
        .map_err(internal)?
        .ok_or_else(|| ApiError::unauthorized("账号不存在"))?;
    let lower = email.to_lowercase();
    if lower == row.email.to_lowercase() {
        return Err(ApiError::bad_request("新邮箱与当前邮箱相同"));
    }
    enforce_rate(&state, "email_change_code_ip", &ip, 10, 600_000)?;
    enforce_rate(&state, "email_change_code_user", &user.id, 5, 600_000)?;
    enforce_rate(&state, "email_change_code_email", &lower, 1, 60_000)?;
    if state
        .db
        .find_user_by_email(&lower)
        .await
        .map_err(internal)?
        .is_some()
    {
        return Err(ApiError::conflict("该邮箱已注册"));
    }
    let code = crate::infrastructure::email::generate_code();
    let now = now_ms();
    let ttl_secs = settings.code_ttl_minutes.clamp(1, 30) * 60;
    state
        .db
        .save_email_code(
            &lower,
            crate::infrastructure::email::PURPOSE_CHANGE_EMAIL,
            &crate::infrastructure::email::code_hash(&lower, &code),
            now,
            now + ttl_secs * 1000,
        )
        .await?;
    let outcome = crate::infrastructure::email::send_code(&settings, &email, &code).await;
    crate::infrastructure::email::record_attempt(
        &state,
        crate::infrastructure::email::PURPOSE_CHANGE_EMAIL,
        &email,
        &settings.provider,
        &ip,
        &outcome,
    )
    .await;
    outcome.map_err(ApiError::BadGateway)?;
    Ok(Json(json!({ "ok": true, "expiresInSeconds": ttl_secs })))
}


/// Turns a failed verification-code check into a client-facing error.
fn ensure_code_valid(check: crate::modules::admin::db::CodeCheck) -> Result<(), ApiError> {
    use crate::modules::admin::db::CodeCheck;
    match check {
        CodeCheck::Ok => Ok(()),
        CodeCheck::Missing => Err(ApiError::bad_request("请先获取邮箱验证码")),
        CodeCheck::Expired => Err(ApiError::bad_request("验证码已过期，请重新获取")),
        CodeCheck::TooManyAttempts => {
            Err(ApiError::bad_request("错误次数过多，请重新获取验证码"))
        }
        CodeCheck::Mismatch => Err(ApiError::bad_request("验证码不正确")),
    }
}


#[derive(Deserialize)]
pub(crate) struct LoginReq {
    email: String,
    password: String,
}

async fn session_headers(state: &AppState, user_id: &str) -> Result<HeaderMap, ApiError> {
    let token = issue_session(state, user_id).await?;
    let mut headers = HeaderMap::new();
    headers.insert(
        header::SET_COOKIE,
        session_cookie_value(&token, state.cfg.session_ttl_secs, state.cfg.cookie_secure),
    );
    Ok(headers)
}

pub(crate) async fn register(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    Json(req): Json<RegisterReq>,
) -> Result<(StatusCode, HeaderMap, Json<StateSnapshot>), ApiError> {
    let name = validate_name(&req.name)?;
    let email = validate_email(&req.email)?;
    validate_password(&req.password)?;
    // Every account proves ownership of its address, so sign-up is closed
    // while the code channel is switched off or unconfigured.
    let settings = crate::infrastructure::email::load_settings(&state).await?;
    if !settings.enabled {
        return Err(ApiError::unavailable("邮箱验证码服务未开启，暂时无法注册"));
    }
    enforce_rate(&state, "register_ip", &ip, 20, 600_000)?;
    enforce_rate(&state, "register_email", &email.to_lowercase(), 5, 600_000)?;
    let now = now_ms();

    if state
        .db
        .find_user_by_email(&email.to_lowercase())
        .await
        .map_err(internal)?
        .is_some()
    {
        return Err(ApiError::conflict("该邮箱已注册"));
    }
    let hash = {
        let _permit = state
            .hash_permits
            .acquire()
            .await
            .map_err(|e| ApiError::Internal(e.into()))?;
        hash_password(req.password).await?
    };
    let user_id = format!("usr_{}", Uuid::new_v4().simple());
    let data = seed::empty_state(now);
    let code = req.code.as_deref().map(str::trim).unwrap_or_default();
    if code.len() != 6 || !code.chars().all(|c| c.is_ascii_digit()) {
        return Err(ApiError::bad_request("请输入 6 位邮箱验证码"));
    }
    let check = state
        .db
        .check_email_code(
            &email.to_lowercase(),
            crate::infrastructure::email::PURPOSE_REGISTER,
            &crate::infrastructure::email::code_hash(&email.to_lowercase(), code),
            now,
        )
        .await
        .map_err(internal)?;
    ensure_code_valid(check)?;
    state
        .db
        .create_user(&user_id, &name, &email, &hash, now, &data)
        .await?;
    let headers = session_headers(&state, &user_id).await?;
    let fallback_poll_secs = settings::load_or_default(&state).await.fallback_poll_secs;
    Ok((
        StatusCode::CREATED,
        headers,
        Json(StateSnapshot {
            user: User { name, email },
            data,
            fallback_poll_secs,
        }),
    ))
}

pub(crate) async fn login(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    Json(req): Json<LoginReq>,
) -> Result<(HeaderMap, Json<StateSnapshot>), ApiError> {
    let email = validate_email(&req.email)?;
    let email_lower = email.to_lowercase();
    enforce_rate(&state, "login_ip", &ip, 30, 300_000)?;
    enforce_rate(&state, "login_email", &email_lower, 8, 300_000)?;
    let row = state
        .db
        .find_user_by_email(&email_lower)
        .await
        .map_err(internal)?;
    let verified = {
        let _permit = state
            .hash_permits
            .acquire()
            .await
            .map_err(|e| ApiError::Internal(e.into()))?;
        match &row {
            Some(row) => verify_password(row.password_hash.clone(), req.password).await,
            None => {
                // Equalize timing so unknown emails are not distinguishable.
                let _ = verify_password(dummy_password_hash().to_string(), req.password).await;
                false
            }
        }
    };
    let Some(row) = row.filter(|_| verified) else {
        return Err(ApiError::unauthorized("邮箱或密码不正确"));
    };
    if state.db.user_disabled(&row.id).await.map_err(internal)? {
        return Err(ApiError::Forbidden("该账号已被停用，请联系管理员".to_string()));
    }
    let now = now_ms();
    let _ = state.db.purge_expired_sessions(now).await;
    let _ = state.db.set_last_login(&row.id, now).await;
    let headers = session_headers(&state, &row.id).await?;
    let fallback_poll_secs = settings::load_or_default(&state).await.fallback_poll_secs;
    Ok((
        headers,
        Json(StateSnapshot {
            user: User {
                name: row.name,
                email: row.email,
            },
            data: row.data,
            fallback_poll_secs,
        }),
    ))
}

pub(crate) async fn logout(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<(HeaderMap, Json<Value>), ApiError> {
    if let Some(token) = read_session_token(&headers) {
        state
            .db
            .delete_session(&token_hash(&token))
            .await
            .map_err(internal)?;
    }
    let mut out = HeaderMap::new();
    out.insert(
        header::SET_COOKIE,
        clear_session_cookie_value(state.cfg.cookie_secure),
    );
    Ok((out, Json(json!({ "ok": true }))))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ChangePasswordReq {
    current_password: String,
    new_password: String,
}

#[derive(Deserialize)]
pub(crate) struct DeleteAccountReq {
    password: String,
}

/// Re-checks the caller's current password before a sensitive account action.
/// A wrong password is 400 (not 401) so the client does not treat it as an
/// expired session.
async fn confirm_current_password(
    state: &AppState,
    user_id: &str,
    password: String,
) -> Result<(), ApiError> {
    enforce_rate(state, "password_confirm", user_id, 8, 300_000)?;
    let row = state
        .db
        .find_user_by_id(user_id)
        .await
        .map_err(internal)?
        .ok_or_else(|| ApiError::unauthorized("账号不存在"))?;
    let verified = {
        let _permit = state
            .hash_permits
            .acquire()
            .await
            .map_err(|e| ApiError::Internal(e.into()))?;
        verify_password(row.password_hash, password).await
    };
    if verified {
        Ok(())
    } else {
        Err(ApiError::bad_request("当前密码不正确"))
    }
}

pub(crate) async fn change_password(
    State(state): State<AppState>,
    user: AuthUser,
    headers: HeaderMap,
    Json(req): Json<ChangePasswordReq>,
) -> Result<Json<Value>, ApiError> {
    validate_password(&req.new_password)?;
    confirm_current_password(&state, &user.id, req.current_password).await?;
    let hash = {
        let _permit = state
            .hash_permits
            .acquire()
            .await
            .map_err(|e| ApiError::Internal(e.into()))?;
        hash_password(req.new_password).await?
    };
    state
        .db
        .update_password(&user.id, &hash)
        .await
        .map_err(internal)?;
    // Keep the session that made the change; revoke all others.
    let keep = read_session_token(&headers)
        .map(|token| token_hash(&token))
        .unwrap_or_default();
    state
        .db
        .delete_other_sessions(&user.id, &keep)
        .await
        .map_err(internal)?;
    Ok(Json(json!({ "ok": true })))
}

pub(crate) async fn delete_account(
    State(state): State<AppState>,
    user: AuthUser,
    Json(req): Json<DeleteAccountReq>,
) -> Result<(HeaderMap, Json<Value>), ApiError> {
    confirm_current_password(&state, &user.id, req.password).await?;
    state.douyin.cancel_playwright_login(&user.id).await;
    state.db.delete_user(&user.id).await.map_err(internal)?;
    let mut out = HeaderMap::new();
    out.insert(
        header::SET_COOKIE,
        clear_session_cookie_value(state.cfg.cookie_secure),
    );
    Ok((out, Json(json!({ "ok": true }))))
}

// ---------------------------------------------------------------------------
// User state
// ---------------------------------------------------------------------------

pub(crate) async fn get_state(
    State(state): State<AppState>,
    user: AuthUser,
) -> Result<Json<StateSnapshot>, ApiError> {
    view_for_user(&state, &user.id).await.map(Json)
}

#[derive(Deserialize)]
pub(crate) struct ProfileReq {
    name: String,
    email: String,
    /// Code sent to the new address; required only when the email changes.
    #[serde(default)]
    code: Option<String>,
}

pub(crate) async fn update_profile(
    State(state): State<AppState>,
    user: AuthUser,
    Json(req): Json<ProfileReq>,
) -> Result<Json<StateSnapshot>, ApiError> {
    let name = validate_name(&req.name)?;
    let email = validate_email(&req.email)?;
    let lower = email.to_lowercase();
    let row = state
        .db
        .find_user_by_id(&user.id)
        .await
        .map_err(internal)?
        .ok_or_else(|| ApiError::unauthorized("账号不存在"))?;
    if lower != row.email.to_lowercase() {
        if state
            .db
            .find_user_by_email(&lower)
            .await
            .map_err(internal)?
            .is_some()
        {
            return Err(ApiError::conflict("该邮箱已注册"));
        }
        let code = req.code.as_deref().map(str::trim).unwrap_or_default();
        if code.len() != 6 || !code.chars().all(|c| c.is_ascii_digit()) {
            return Err(ApiError::bad_request("请输入 6 位邮箱验证码"));
        }
        let check = state
            .db
            .check_email_code(
                &lower,
                crate::infrastructure::email::PURPOSE_CHANGE_EMAIL,
                &crate::infrastructure::email::code_hash(&lower, code),
                now_ms(),
            )
            .await
            .map_err(internal)?;
        ensure_code_valid(check)?;
    }
    state.db.update_profile(&user.id, &name, &email).await?;
    view_for_user(&state, &user.id).await.map(Json)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PrefsReq {
    #[serde(default)]
    notify_failure: Option<bool>,
    #[serde(default)]
    notify_summary: Option<bool>,
}

pub(crate) async fn update_prefs(
    State(state): State<AppState>,
    user: AuthUser,
    Json(req): Json<PrefsReq>,
) -> Result<Json<StateSnapshot>, ApiError> {
    state.db.mutate_state(&user.id, |ws| {
        if let Some(v) = req.notify_failure {
            ws.prefs.notify_failure = v;
        }
        if let Some(v) = req.notify_summary {
            ws.prefs.notify_summary = v;
        }
        Ok(())
    }).await?;
    view_for_user(&state, &user.id).await.map(Json)
}

// ---------------------------------------------------------------------------
// Sparks & schedules
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AddSparkReq {
    name: String,
    #[serde(default)]
    douyin_id: String,
    tone: String,
    time: String,
    message: SparkMessage,
    #[serde(default)]
    enabled: Option<bool>,
    #[serde(default)]
    conversation_id: Option<String>,
    #[serde(default)]
    conversation_short_id: Option<String>,
    #[serde(default)]
    conversation_type: Option<u8>,
    /// 火花 streak read from the Douyin chat list when the friend was picked.
    #[serde(default)]
    streak: Option<i64>,
    /// 火花 status read from the Douyin chat list when the friend was picked.
    #[serde(default)]
    spark_status: Option<SparkStatus>,
    #[serde(default)]
    spark_status_text: Option<String>,
    #[serde(default)]
    spark_status_until: Option<i64>,
    #[serde(default)]
    avatar: Option<String>,
}

struct PreparedSpark {
    name: String,
    douyin_id: String,
    tone: String,
    time: String,
    message: SparkMessage,
    enabled: bool,
    conversation_id: Option<String>,
    conversation_short_id: Option<String>,
    conversation_type: Option<u8>,
    streak: i64,
    spark_status: Option<SparkStatus>,
    spark_status_text: Option<String>,
    spark_status_until: Option<i64>,
    avatar: Option<String>,
}

fn prepare_spark(req: AddSparkReq) -> Result<PreparedSpark, ApiError> {
    let name = req.name.trim().to_string();
    if name.is_empty() {
        return Err(ApiError::bad_request("好友备注不能为空"));
    }
    if name.chars().count() > 40 {
        return Err(ApiError::bad_request("好友备注最多 40 个字符"));
    }
    if !TONES.contains(&req.tone.as_str()) {
        return Err(ApiError::bad_request("好友色调无效"));
    }
    let douyin_id = req.douyin_id.trim().to_string();
    if douyin_id.chars().count() > 128 {
        return Err(ApiError::bad_request("抖音号太长"));
    }
    let time = clean_time(&req.time)?;
    let message = clean_message(req.message)?;
    let enabled = req.enabled.unwrap_or(true);
    let conversation_id = req
        .conversation_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    if conversation_id
        .as_ref()
        .is_some_and(|s| s.chars().count() > 256)
    {
        return Err(ApiError::bad_request("会话 ID 太长"));
    }
    let conversation_short_id = req
        .conversation_short_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    if conversation_short_id
        .as_ref()
        .is_some_and(|s| s.parse::<u64>().is_err())
    {
        return Err(ApiError::bad_request("会话短 ID 无效"));
    }
    let conversation_type = match req.conversation_type {
        Some(t) if t == 1 || t == 2 => Some(t),
        Some(_) => return Err(ApiError::bad_request("会话类型无效")),
        None => None,
    };
    let avatar = req
        .avatar
        .as_deref()
        .map(str::trim)
        .filter(|s| s.starts_with("https://") || s.starts_with("http://"))
        .filter(|s| s.chars().count() <= 2048)
        .map(str::to_string);
    // Only a bound real conversation can carry a live streak or spark status.
    let bound = conversation_id.is_some();
    let streak = match (&conversation_id, req.streak) {
        (Some(_), Some(days)) => days.clamp(0, 100_000),
        _ => 0,
    };
    let spark_status = if bound { req.spark_status } else { None };
    let spark_status_text = if bound {
        req.spark_status_text
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty() && s.chars().count() <= 40)
            .map(str::to_string)
    } else {
        None
    };
    let spark_status_until = if bound {
        req.spark_status_until.filter(|ms| *ms > 0)
    } else {
        None
    };
    Ok(PreparedSpark {
        name,
        douyin_id,
        tone: req.tone,
        time,
        message,
        enabled,
        conversation_id,
        conversation_short_id,
        conversation_type,
        streak,
        spark_status,
        spark_status_text,
        spark_status_until,
        avatar,
    })
}

fn insert_spark(ws: &mut UserState, spark: PreparedSpark, now: i64) -> Result<(), ApiError> {
    if ws.douyin.is_none() {
        return Err(ApiError::bad_request("请先连接抖音账号"));
    }
    if ws.sparks.iter().any(|s| {
        s.name == spark.name
            || (!spark.douyin_id.is_empty() && s.douyin_id == spark.douyin_id)
            || (spark.conversation_id.is_some() && s.conversation_id == spark.conversation_id)
    }) {
        return Err(ApiError::conflict("该好友已添加守护"));
    }
    let spark_id = format!("spark-{}", Uuid::new_v4().simple());
    let schedule_id = format!("schedule-{}", Uuid::new_v4().simple());
    ws.sparks.push(Spark {
        id: spark_id.clone(),
        name: spark.name,
        douyin_id: spark.douyin_id,
        tone: spark.tone,
        streak: spark.streak,
        spark_status: spark.spark_status,
        spark_status_text: spark.spark_status_text,
        spark_status_until: spark.spark_status_until,
        avatar: spark.avatar,
        conversation_id: spark.conversation_id,
        conversation_short_id: spark.conversation_short_id,
        conversation_type: spark.conversation_type,
    });
    ws.schedules.push(Schedule {
        id: schedule_id,
        spark_id,
        time: spark.time,
        message: spark.message,
        enabled: spark.enabled,
        created_at: now,
        enabled_at: now,
    });
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AddSparksReq {
    sparks: Vec<AddSparkReq>,
}

pub(crate) async fn add_sparks(
    State(state): State<AppState>,
    user: AuthUser,
    Json(req): Json<AddSparksReq>,
) -> Result<Json<StateSnapshot>, ApiError> {
    if req.sparks.is_empty() {
        return Err(ApiError::bad_request("请至少选择一位好友"));
    }
    if req.sparks.len() > 100 {
        return Err(ApiError::bad_request("一次最多添加 100 位好友"));
    }
    // Validate every entry up front so a bad one doesn't leave a partial batch.
    let prepared = req
        .sparks
        .into_iter()
        .map(prepare_spark)
        .collect::<Result<Vec<_>, _>>()?;
    let now = now_ms();
    state.db.mutate_state(&user.id, |ws| {
        for spark in prepared {
            insert_spark(ws, spark, now)?;
        }
        Ok(())
    }).await?;
    view_for_user(&state, &user.id).await.map(Json)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SaveScheduleReq {
    time: String,
    message: SparkMessage,
    enabled: bool,
}

pub(crate) async fn save_schedule(
    State(state): State<AppState>,
    user: AuthUser,
    Path(schedule_id): Path<String>,
    Json(req): Json<SaveScheduleReq>,
) -> Result<Json<StateSnapshot>, ApiError> {
    let time = clean_time(&req.time)?;
    let message = clean_message(req.message)?;
    let now = now_ms();

    state.db.mutate_state(&user.id, |ws| {
        let Some(schedule) = ws.schedules.iter_mut().find(|s| s.id == schedule_id) else {
            return Err(ApiError::not_found("计划不存在"));
        };
        schedule.time = time;
        schedule.message = message;
        schedule.enabled = req.enabled;
        if req.enabled {
            schedule.enabled_at = now;
        }
        Ok(())
    }).await?;
    view_for_user(&state, &user.id).await.map(Json)
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ToggleReq {
    #[serde(default)]
    enabled: Option<bool>,
}

/// Flip a plan, or set it to an explicit desired state. Explicit state makes
/// repeated clicks from a laggy client idempotent instead of double-flipping.
pub(crate) async fn toggle_schedule(
    State(state): State<AppState>,
    user: AuthUser,
    Path(schedule_id): Path<String>,
    body: Option<Json<ToggleReq>>,
) -> Result<Json<StateSnapshot>, ApiError> {
    let desired = body.and_then(|b| b.enabled);
    let now = now_ms();
    state.db.mutate_state(&user.id, |ws| {
        let Some(schedule) = ws.schedules.iter_mut().find(|s| s.id == schedule_id) else {
            return Err(ApiError::not_found("计划不存在"));
        };
        let was_enabled = schedule.enabled;
        let next_enabled = desired.unwrap_or(!was_enabled);
        schedule.enabled = next_enabled;
        if next_enabled && !was_enabled {
            schedule.enabled_at = now;
        }
        Ok(())
    }).await?;
    view_for_user(&state, &user.id).await.map(Json)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ScheduleIdsReq {
    schedule_ids: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ToggleSchedulesReq {
    schedule_ids: Vec<String>,
    enabled: bool,
}

/// Flip several plans to the same explicit state in one state write.
pub(crate) async fn toggle_schedules(
    State(state): State<AppState>,
    user: AuthUser,
    Json(req): Json<ToggleSchedulesReq>,
) -> Result<Json<StateSnapshot>, ApiError> {
    let ids = clean_ids(
        &req.schedule_ids,
        "请至少选择一位好友",
        "一次最多操作 200 位好友",
    )?;
    let wanted: HashSet<&str> = ids.iter().map(String::as_str).collect();
    let enabled = req.enabled;
    let now = now_ms();
    state
        .db
        .mutate_state(&user.id, |ws| {
            let mut changed = 0usize;
            for schedule in ws.schedules.iter_mut() {
                if !wanted.contains(schedule.id.as_str()) {
                    continue;
                }
                let was_enabled = schedule.enabled;
                schedule.enabled = enabled;
                if enabled && !was_enabled {
                    schedule.enabled_at = now;
                }
                changed += 1;
            }
            if changed == 0 {
                return Err(ApiError::not_found("计划不存在"));
            }
            Ok(())
        })
        .await?;
    view_for_user(&state, &user.id).await.map(Json)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SaveSchedulesReq {
    schedule_ids: Vec<String>,
    time: String,
    message: SparkMessage,
    enabled: bool,
}

/// Apply one schedule configuration (time, message, enabled state) to
/// several friends at once.
pub(crate) async fn save_schedules(
    State(state): State<AppState>,
    user: AuthUser,
    Json(req): Json<SaveSchedulesReq>,
) -> Result<Json<StateSnapshot>, ApiError> {
    let ids = clean_ids(
        &req.schedule_ids,
        "请至少选择一位好友",
        "一次最多操作 200 位好友",
    )?;
    let time = clean_time(&req.time)?;
    let message = clean_message(req.message)?;
    let wanted: HashSet<&str> = ids.iter().map(String::as_str).collect();
    let now = now_ms();
    state
        .db
        .mutate_state(&user.id, |ws| {
            let mut changed = 0usize;
            for schedule in ws.schedules.iter_mut() {
                if !wanted.contains(schedule.id.as_str()) {
                    continue;
                }
                schedule.time = time.clone();
                schedule.message = message.clone();
                schedule.enabled = req.enabled;
                if req.enabled {
                    schedule.enabled_at = now;
                }
                changed += 1;
            }
            if changed == 0 {
                return Err(ApiError::not_found("计划不存在"));
            }
            Ok(())
        })
        .await?;
    view_for_user(&state, &user.id).await.map(Json)
}

/// Remove several friends together with their schedules and delivery history.
pub(crate) async fn delete_sparks(
    State(state): State<AppState>,
    user: AuthUser,
    Json(req): Json<SparkIdsReq>,
) -> Result<Json<StateSnapshot>, ApiError> {
    let ids = clean_ids(
        &req.spark_ids,
        "请至少选择一位好友",
        "一次最多操作 200 位好友",
    )?;
    let wanted: HashSet<String> = ids.into_iter().collect();
    state
        .db
        .mutate_state(&user.id, |ws| {
            let removed: HashSet<String> = ws
                .sparks
                .iter()
                .filter(|spark| wanted.contains(&spark.id))
                .map(|spark| spark.id.clone())
                .collect();
            if removed.is_empty() {
                return Err(ApiError::not_found("好友不存在"));
            }
            ws.sparks.retain(|spark| !removed.contains(&spark.id));
            ws.schedules
                .retain(|schedule| !removed.contains(&schedule.spark_id));
            ws.history
                .retain(|delivery| !removed.contains(&delivery.spark_id));
            Ok(())
        })
        .await?;
    view_for_user(&state, &user.id).await.map(Json)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SparkIdsReq {
    spark_ids: Vec<String>,
}

pub(crate) async fn send_now(
    State(state): State<AppState>,
    user: AuthUser,
    Path(schedule_id): Path<String>,
) -> Result<Json<StateSnapshot>, ApiError> {
    let lock = state.send_lock(&user.id);
    let _guard = lock.lock().await;

    let ws = state
        .db
        .load_state(&user.id)
        .await
        .map_err(internal)?
        .ok_or_else(|| ApiError::not_found("用户不存在"))?;
    if ws.douyin.is_none() {
        return Err(ApiError::bad_request("请先连接抖音账号"));
    }
    let schedule = ws
        .schedules
        .iter()
        .find(|s| s.id == schedule_id)
        .cloned()
        .ok_or_else(|| ApiError::not_found("计划不存在"))?;
    let message = schedule_message(&schedule)
        .ok_or_else(|| ApiError::bad_request("该计划还没有可发送的文案"))?;
    let now = now_ms();
    let spark = ws
        .sparks
        .iter()
        .find(|s| s.id == schedule.spark_id)
        .cloned()
        .ok_or_else(|| ApiError::not_found("好友不存在"))?;

    let send_result = state
        .douyin
        .send_message(&user.id, &spark, &message)
        .await;
    let (status, error): (&str, Option<String>) = match send_result {
        Ok(()) => ("sent", None),
        Err(err) => ("failed", Some(err)),
    };

    state.db.mutate_state(&user.id, |latest| {
        if latest.douyin.is_none() {
            return Err(ApiError::bad_request("请先连接抖音账号"));
        }
        latest.history.push(Delivery {
            id: format!("delivery-{}", Uuid::new_v4().simple()),
            schedule_id: schedule_id.clone(),
            spark_id: spark.id.clone(),
            message: message.clone(),
            status: status.to_string(),
            scheduled_for: now,
            sent_at: now_ms(),
            error: error.clone(),
        });
        latest.history.sort_by(|a, b| b.sent_at.cmp(&a.sent_at));
        Ok(())
    }).await?;
    view_for_user(&state, &user.id).await.map(Json)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BatchSendItem {
    schedule_id: String,
    spark_id: String,
    name: String,
    /// `sent`, `failed`, or `skipped` when the plan or its message is missing.
    status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BatchSendResponse {
    state: StateSnapshot,
    results: Vec<BatchSendItem>,
}

struct BatchAttempt {
    schedule_id: String,
    spark_id: String,
    message: SparkMessage,
    status: &'static str,
    error: Option<String>,
}

/// Send each selected plan's next message in one request. Sends run
/// sequentially under the user's send lock, and one recipient failing never
/// aborts the rest of the batch; every attempt is recorded in delivery history
/// and reported back in `results`.
pub(crate) async fn send_now_batch(
    State(state): State<AppState>,
    user: AuthUser,
    Json(req): Json<ScheduleIdsReq>,
) -> Result<Json<BatchSendResponse>, ApiError> {
    let ids = clean_ids(
        &req.schedule_ids,
        "请至少选择一位好友",
        "一次最多操作 200 位好友",
    )?;
    let lock = state.send_lock(&user.id);
    let _guard = lock.lock().await;

    let ws = state
        .db
        .load_state(&user.id)
        .await
        .map_err(internal)?
        .ok_or_else(|| ApiError::not_found("用户不存在"))?;
    if ws.douyin.is_none() {
        return Err(ApiError::bad_request("请先连接抖音账号"));
    }

    let mut results = Vec::with_capacity(ids.len());
    let mut attempts = Vec::new();
    let now = now_ms();
    for id in &ids {
        let Some(schedule) = ws.schedules.iter().find(|s| &s.id == id) else {
            results.push(BatchSendItem {
                schedule_id: id.clone(),
                spark_id: String::new(),
                name: String::new(),
                status: "skipped",
                error: Some("计划不存在".to_string()),
            });
            continue;
        };
        let Some(spark) = ws.sparks.iter().find(|s| s.id == schedule.spark_id) else {
            results.push(BatchSendItem {
                schedule_id: schedule.id.clone(),
                spark_id: schedule.spark_id.clone(),
                name: String::new(),
                status: "skipped",
                error: Some("好友不存在".to_string()),
            });
            continue;
        };
        let Some(message) = schedule_message(schedule) else {
            results.push(BatchSendItem {
                schedule_id: schedule.id.clone(),
                spark_id: spark.id.clone(),
                name: spark.name.clone(),
                status: "skipped",
                error: Some("该计划还没有设置文案".to_string()),
            });
            continue;
        };
        let send_result = state.douyin.send_message(&user.id, spark, &message).await;
        let (status, error) = match send_result {
            Ok(()) => ("sent", None),
            Err(err) => ("failed", Some(err)),
        };
        results.push(BatchSendItem {
            schedule_id: schedule.id.clone(),
            spark_id: spark.id.clone(),
            name: spark.name.clone(),
            status,
            error: error.clone(),
        });
        attempts.push(BatchAttempt {
            schedule_id: schedule.id.clone(),
            spark_id: spark.id.clone(),
            message,
            status,
            error,
        });
    }

    if !attempts.is_empty() {
        state
            .db
            .mutate_state(&user.id, |latest| {
                for attempt in &attempts {
                    latest.history.push(Delivery {
                        id: format!("delivery-{}", Uuid::new_v4().simple()),
                        schedule_id: attempt.schedule_id.clone(),
                        spark_id: attempt.spark_id.clone(),
                        message: attempt.message.clone(),
                        status: attempt.status.to_string(),
                        scheduled_for: now,
                        sent_at: now_ms(),
                        error: attempt.error.clone(),
                    });
                }
                latest.history.sort_by(|a, b| b.sent_at.cmp(&a.sent_at));
                Ok(())
            })
            .await?;
    }

    let view = view_for_user(&state, &user.id).await?;
    Ok(Json(BatchSendResponse { state: view, results }))
}

pub(crate) async fn retry_delivery(
    State(state): State<AppState>,
    user: AuthUser,
    Path(delivery_id): Path<String>,
) -> Result<Json<StateSnapshot>, ApiError> {
    let lock = state.send_lock(&user.id);
    let _guard = lock.lock().await;

    let ws = state
        .db
        .load_state(&user.id)
        .await
        .map_err(internal)?
        .ok_or_else(|| ApiError::not_found("用户不存在"))?;
    if ws.douyin.is_none() {
        return Err(ApiError::bad_request("请先连接抖音账号"));
    }
    let delivery = ws
        .history
        .iter()
        .find(|d| d.id == delivery_id)
        .cloned()
        .ok_or_else(|| ApiError::not_found("发送记录不存在"))?;
    if delivery.status != "failed" {
        return Err(ApiError::bad_request("只有失败的记录可以重试"));
    }
    let spark = ws
        .sparks
        .iter()
        .find(|s| s.id == delivery.spark_id)
        .cloned()
        .ok_or_else(|| ApiError::not_found("好友不存在"))?;

    let send_result = state
        .douyin
        .send_message(&user.id, &spark, &delivery.message)
        .await;
    let (status, error): (&str, Option<String>) = match send_result {
        Ok(()) => ("sent", None),
        Err(err) => ("failed", Some(err)),
    };

    state.db.mutate_state(&user.id, |latest| {
        let Some(current) = latest.history.iter_mut().find(|d| d.id == delivery_id) else {
            return Err(ApiError::not_found("发送记录不存在"));
        };
        current.status = status.to_string();
        current.sent_at = now_ms();
        current.error = error.clone();
        latest
            .history
            .sort_by_key(|d| std::cmp::Reverse(d.sent_at));
        Ok(())
    }).await?;
    view_for_user(&state, &user.id).await.map(Json)
}

// ---------------------------------------------------------------------------
// Douyin connect
// ---------------------------------------------------------------------------

pub(crate) async fn douyin_qr_start(
    State(state): State<AppState>,
    user: AuthUser,
) -> Result<impl IntoResponse, ApiError> {
    ensure_login_method(&state, "qr").await?;
    enforce_rate(&state, "qr_start_user", &user.id, 30, 300_000)?;
    let snapshot = state.douyin.start_qr(&user.id).await?;
    // Polling state must never be cached by a browser or reverse proxy: a
    // cached snapshot keeps handing back an old expires_at/qr_serial.
    Ok(([(header::CACHE_CONTROL, "no-store")], Json(snapshot)))
}

pub(crate) async fn douyin_qr_status(
    State(state): State<AppState>,
    user: AuthUser,
) -> Result<impl IntoResponse, ApiError> {
    match state.douyin.poll_qr(&user.id).await? {
        Some(snapshot) => Ok(([(header::CACHE_CONTROL, "no-store")], Json(snapshot))),
        None => Err(ApiError::not_found("请先获取二维码")),
    }
}

pub(crate) async fn douyin_qr_image(
    State(state): State<AppState>,
    user: AuthUser,
) -> Result<impl IntoResponse, ApiError> {
    match state.douyin.qr_image(&user.id) {
        Some(png) => Ok((
            [
                (header::CONTENT_TYPE, "image/png"),
                (header::CACHE_CONTROL, "no-store"),
            ],
            png,
        )),
        None => Err(ApiError::not_found("二维码已不存在，请刷新")),
    }
}

pub(crate) async fn douyin_qr_cancel(
    State(state): State<AppState>,
    user: AuthUser,
) -> impl IntoResponse {
    state.douyin.cancel_qr(&user.id);
    ([(header::CACHE_CONTROL, "no-store")], Json(json!({ "ok": true })))
}

/// Sends the SMS code for a QR login paused at Douyin's 2046 second
/// verification (lite MFA form replayed from the official page).
pub(crate) async fn douyin_qr_send_code(
    State(state): State<AppState>,
    user: AuthUser,
) -> Result<impl IntoResponse, ApiError> {
    enforce_rate(&state, "qr_send_code_user", &user.id, 6, 300_000)?;
    let result = state.douyin.send_qr_verify_code(&user.id).await?;
    Ok(([(header::CACHE_CONTROL, "no-store")], Json(result)))
}

#[derive(Deserialize)]
pub(crate) struct ValidateCodeReq {
    code: String,
}

/// Submits the SMS code for a QR login paused at Douyin's 2046 second
/// verification. The QR poll loop keeps running and finishes the login once
/// Douyin accepts the verification.
pub(crate) async fn douyin_qr_validate_code(
    State(state): State<AppState>,
    user: AuthUser,
    Json(req): Json<ValidateCodeReq>,
) -> Result<impl IntoResponse, ApiError> {
    let code = req.code.trim();
    if code.len() != 6 || !code.chars().all(|c| c.is_ascii_digit()) {
        return Err(ApiError::bad_request("请输入 6 位数字验证码"));
    }
    enforce_rate(&state, "qr_validate_code_user", &user.id, 10, 300_000)?;
    let result = state.douyin.validate_qr_verify_code(&user.id, code).await?;
    Ok(([(header::CACHE_CONTROL, "no-store")], Json(result)))
}

/// Starts the original-device QR way of Douyin's 2046 second verification.
/// The returned snapshot carries `verify.qr`; the normal `/douyin/qr/status`
/// poll advances the verification QR alongside the login QR.
pub(crate) async fn douyin_qr_verify_start(
    State(state): State<AppState>,
    user: AuthUser,
) -> Result<impl IntoResponse, ApiError> {
    enforce_rate(&state, "qr_verify_start_user", &user.id, 12, 300_000)?;
    let snapshot = state.douyin.start_qr_verify(&user.id).await?;
    Ok(([(header::CACHE_CONTROL, "no-store")], Json(snapshot)))
}

pub(crate) async fn douyin_qr_verify_image(
    State(state): State<AppState>,
    user: AuthUser,
) -> Result<impl IntoResponse, ApiError> {
    match state.douyin.qr_verify_image(&user.id).await {
        Some((mime, bytes)) => Ok((
            [
                (header::CONTENT_TYPE, mime),
                (header::CACHE_CONTROL, "no-store"),
            ],
            bytes,
        )),
        None => Err(ApiError::not_found("验证二维码已不存在，请重新获取")),
    }
}

#[derive(Deserialize)]
pub(crate) struct PasswordReq {
    account: String,
    password: String,
}

pub(crate) async fn douyin_password(
    State(state): State<AppState>,
    user: AuthUser,
    Json(req): Json<PasswordReq>,
) -> Result<Json<StateSnapshot>, ApiError> {
    ensure_login_method(&state, "password").await?;
    let account = req.account.trim();
    if account.is_empty() {
        return Err(ApiError::bad_request("请输入抖音账号"));
    }
    if account.chars().count() > 128 {
        return Err(ApiError::bad_request("账号太长"));
    }
    if req.password.is_empty() {
        return Err(ApiError::bad_request("请输入密码"));
    }
    if req.password.chars().count() > 128 {
        return Err(ApiError::bad_request("密码太长"));
    }
    enforce_rate(&state, "douyin_password_user", &user.id, 10, 300_000)?;
    state
        .douyin
        .password_login(&user.id, account, &req.password)
        .await?;
    view_for_user(&state, &user.id).await.map(Json)
}

/// Strips whitespace and validates a mainland-China mobile number.
fn normalize_mainland_mobile(raw: &str) -> Result<String, ApiError> {
    let mobile: String = raw.chars().filter(|c| !c.is_whitespace()).collect();
    if mobile.len() != 11
        || !mobile.starts_with('1')
        || !mobile.bytes().all(|b| b.is_ascii_digit())
    {
        return Err(ApiError::bad_request("请输入 11 位手机号"));
    }
    Ok(mobile)
}

// ---------------------------------------------------------------------------
// Douyin login methods (admin-tunable) and Playwright browser login
// ---------------------------------------------------------------------------

/// Loads the admin-tunable runtime settings and rejects `method` when an
/// administrator switched it off in the console.
async fn ensure_login_method(state: &AppState, method: &str) -> Result<(), ApiError> {
    let current = settings::load_or_default(state).await;
    if current.login_methods.allows(method) {
        return Ok(());
    }
    let label = match method {
        "qr" => "扫码登录",
        "password" => "密码登录",
        "sms" => "短信验证码登录",
        "playwright" => "浏览器登录",
        _ => method,
    };
    Err(ApiError::forbidden(format!(
        "{label}已在管理后台关闭，请改用其他登录方式"
    )))
}

/// Opens a Playwright-driven browser window on the backend host for the
/// logged-in user to complete Douyin sign-in. The returned snapshot is polled
/// through `/douyin/playwright/status` until `done` (session imported) or a
/// terminal state. IM sending keeps using the protocol path after import.
pub(crate) async fn douyin_playwright_start(
    State(state): State<AppState>,
    user: AuthUser,
) -> Result<impl IntoResponse, ApiError> {
    ensure_login_method(&state, "playwright").await?;
    enforce_rate(&state, "playwright_start_user", &user.id, 20, 300_000)?;
    let snapshot = state.douyin.start_playwright_login(&user.id).await?;
    Ok(([(header::CACHE_CONTROL, "no-store")], Json(snapshot)))
}

pub(crate) async fn douyin_playwright_status(
    State(state): State<AppState>,
    user: AuthUser,
) -> Result<Response, ApiError> {
    match state.douyin.poll_playwright_login(&user.id).await? {
        Some(snapshot) => Ok((
            [(header::CACHE_CONTROL, "no-store")],
            Json(snapshot),
        ).into_response()),
        None => Err(ApiError::not_found("请先开始浏览器登录")),
    }
}

pub(crate) async fn douyin_playwright_cancel(
    State(state): State<AppState>,
    user: AuthUser,
) -> impl IntoResponse {
    state.douyin.cancel_playwright_login(&user.id).await;
    ([(header::CACHE_CONTROL, "no-store")], Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub(crate) struct SmsSendCodeReq {
    mobile: String,
}

/// Sends the SMS code for a primary Douyin login (phone + code, `type=24`).
pub(crate) async fn douyin_sms_send_code(
    State(state): State<AppState>,
    user: AuthUser,
    Json(req): Json<SmsSendCodeReq>,
) -> Result<impl IntoResponse, ApiError> {
    ensure_login_method(&state, "sms").await?;
    let mobile = normalize_mainland_mobile(&req.mobile)?;
    enforce_rate(&state, "douyin_sms_send_user", &user.id, 6, 300_000)?;
    let result = state.douyin.send_login_sms_code(&user.id, &mobile).await?;
    Ok(([(header::CACHE_CONTROL, "no-store")], Json(result)))
}

#[derive(Deserialize)]
pub(crate) struct SmsLoginReq {
    mobile: String,
    code: String,
}

/// Submits a primary Douyin login code. A 2046 answer keeps the flow alive
/// and returns `status: "verify"` with the second-verification options.
pub(crate) async fn douyin_sms_login(
    State(state): State<AppState>,
    user: AuthUser,
    Json(req): Json<SmsLoginReq>,
) -> Result<impl IntoResponse, ApiError> {
    ensure_login_method(&state, "sms").await?;
    let mobile = normalize_mainland_mobile(&req.mobile)?;
    let code = req.code.trim();
    if code.len() != 6 || !code.bytes().all(|b| b.is_ascii_digit()) {
        return Err(ApiError::bad_request("请输入 6 位数字验证码"));
    }
    enforce_rate(&state, "douyin_sms_login_user", &user.id, 10, 300_000)?;
    let snapshot = state.douyin.sms_login(&user.id, &mobile, code).await?;
    Ok(([(header::CACHE_CONTROL, "no-store")], Json(snapshot)))
}

/// Polls the active primary SMS login. Drives the post-2046 replay once
/// second verification succeeded and returns the final account on success.
pub(crate) async fn douyin_sms_login_status(
    State(state): State<AppState>,
    user: AuthUser,
) -> Result<impl IntoResponse, ApiError> {
    match state.douyin.poll_sms_login(&user.id).await? {
        Some(snapshot) => Ok(([(header::CACHE_CONTROL, "no-store")], Json(snapshot))),
        None => Err(ApiError::not_found("请先获取短信验证码")),
    }
}

/// Sends the secondary SMS code for a primary SMS login paused at a 2046
/// second-verification decision.
pub(crate) async fn douyin_sms_verify_send_code(
    State(state): State<AppState>,
    user: AuthUser,
) -> Result<impl IntoResponse, ApiError> {
    enforce_rate(&state, "sms_verify_send_user", &user.id, 6, 300_000)?;
    let result = state.douyin.send_sms_verify_code(&user.id).await?;
    Ok(([(header::CACHE_CONTROL, "no-store")], Json(result)))
}

/// Submits the secondary SMS code for a primary SMS login paused at a 2046
/// second-verification decision.
pub(crate) async fn douyin_sms_verify_validate_code(
    State(state): State<AppState>,
    user: AuthUser,
    Json(req): Json<ValidateCodeReq>,
) -> Result<impl IntoResponse, ApiError> {
    let code = req.code.trim();
    if code.len() != 6 || !code.chars().all(|c| c.is_ascii_digit()) {
        return Err(ApiError::bad_request("请输入 6 位数字验证码"));
    }
    enforce_rate(&state, "sms_verify_validate_user", &user.id, 10, 300_000)?;
    let result = state
        .douyin
        .validate_sms_verify_code(&user.id, code)
        .await?;
    Ok(([(header::CACHE_CONTROL, "no-store")], Json(result)))
}

/// Starts the original-device QR way of the 2046 second verification for a
/// primary SMS login. The normal SMS login status poll advances it.
pub(crate) async fn douyin_sms_verify_qr_start(
    State(state): State<AppState>,
    user: AuthUser,
) -> Result<impl IntoResponse, ApiError> {
    enforce_rate(&state, "sms_verify_qr_start_user", &user.id, 12, 300_000)?;
    let snapshot = state.douyin.start_sms_verify_qr(&user.id).await?;
    Ok(([(header::CACHE_CONTROL, "no-store")], Json(snapshot)))
}

pub(crate) async fn douyin_sms_verify_qr_image(
    State(state): State<AppState>,
    user: AuthUser,
) -> Result<impl IntoResponse, ApiError> {
    match state.douyin.sms_verify_qr_image(&user.id).await {
        Some((mime, bytes)) => Ok((
            [
                (header::CONTENT_TYPE, mime),
                (header::CACHE_CONTROL, "no-store"),
            ],
            bytes,
        )),
        None => Err(ApiError::not_found("验证二维码已不存在，请重新获取")),
    }
}

// ---------------------------------------------------------------------------
// Douyin chat list
// ---------------------------------------------------------------------------

async fn load_connected_account(
    state: &AppState,
    user_id: &str,
) -> Result<DouyinAccount, ApiError> {
    let ws = state
        .db
        .load_state(user_id)
        .await
        .map_err(internal)?
        .ok_or_else(|| ApiError::not_found("用户不存在"))?;
    ws.douyin
        .ok_or_else(|| ApiError::bad_request("请先连接抖音账号"))
}

#[derive(Deserialize)]
pub(crate) struct ChatsQuery {
    #[serde(default)]
    limit: Option<usize>,
}

pub(crate) async fn douyin_chats(
    State(state): State<AppState>,
    user: AuthUser,
    Query(query): Query<ChatsQuery>,
) -> Result<Json<Value>, ApiError> {
    enforce_rate(&state, "douyin_chats_user", &user.id, 60, 300_000)?;
    load_connected_account(&state, &user.id).await?;
    let limit = query.limit.unwrap_or(100).clamp(1, 300);
    let chats = state
        .douyin
        .list_chats(&user.id, limit)
        .await?;
    Ok(Json(json!({ "chats": chats })))
}

pub(crate) async fn douyin_stickers(
    State(state): State<AppState>,
    user: AuthUser,
) -> Result<Json<Value>, ApiError> {
    enforce_rate(&state, "douyin_stickers_user", &user.id, 60, 300_000)?;
    load_connected_account(&state, &user.id).await?;
    // Small emojis are public and always available; the sticker panel needs
    // the connected account's cookies and may be rate-limited upstream, so
    // degrade to an empty panel with a reason instead of failing the request.
    let emojis = state.douyin.list_emojis().await.unwrap_or_default();
    match state.douyin.list_interactive_stickers(&user.id).await {
        Ok(stickers) => Ok(Json(json!({
            "stickers": stickers,
            "emojis": emojis,
        }))),
        Err(err) => {
            if emojis.is_empty() {
                return Err(err.into());
            }
            Ok(Json(json!({
                "stickers": [],
                "emojis": emojis,
                "stickersError": err.to_string(),
            })))
        }
    }
}

pub(crate) async fn douyin_disconnect(
    State(state): State<AppState>,
    user: AuthUser,
) -> Result<Json<StateSnapshot>, ApiError> {
    state.douyin.cancel_playwright_login(&user.id).await;
    state
        .db
        .delete_douyin_session(&user.id)
        .await
        .map_err(internal)?;
    state.douyin.cancel_qr(&user.id);
    state.db.mutate_state(&user.id, |ws| {
        ws.douyin = None;
        Ok(())
    }).await?;
    view_for_user(&state, &user.id).await.map(Json)
}

// ---------------------------------------------------------------------------
// Router
// ---------------------------------------------------------------------------

/// Rejects state-changing requests whose `Origin` header is neither this
/// server's own host nor an explicitly allowed CORS origin. Requests without
/// an `Origin` header (curl, server-to-server, tests) are allowed.
async fn same_origin_guard(
    State(state): State<AppState>,
    req: Request,
    next: Next,
) -> Response {
    let method = req.method().clone();
    if matches!(
        method,
        Method::GET | Method::HEAD | Method::OPTIONS
    ) {
        return next.run(req).await;
    }
    if let Some(origin) = req
        .headers()
        .get(header::ORIGIN)
        .and_then(|value| value.to_str().ok())
    {
        let origin = origin.trim().trim_end_matches('/');
        let allowlisted = state
            .cfg
            .cors_origins
            .iter()
            .any(|allowed| allowed.trim().trim_end_matches('/') == origin);
        let same_host = req
            .headers()
            .get(header::HOST)
            .and_then(|value| value.to_str().ok())
            .is_some_and(|host| {
                Url::parse(origin).ok().is_some_and(|url| {
                    let Some(origin_host) = url.host_str() else {
                        return false;
                    };
                    let with_port = match url.port() {
                        Some(port) => format!("{origin_host}:{port}"),
                        None => origin_host.to_string(),
                    };
                    with_port.eq_ignore_ascii_case(host)
                })
            });
        if !allowlisted && !same_host {
            let message = crate::common::locale::localize("请求来源不被允许");
            return (
                StatusCode::FORBIDDEN,
                Json(json!({ "error": message })),
            )
                .into_response();
        }
    }
    next.run(req).await
}

/// Logs every HTTP request in Gin's access-log layout (see `logging.rs`):
/// method, path, status code, latency and client IP.
async fn http_trace(req: Request, next: Next) -> Response {
    let method = req.method().clone();
    let path = req.uri().path().to_owned();
    let ip = req
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|ConnectInfo(addr)| addr.ip().to_string());
    let start = Instant::now();
    let res = next.run(req).await;
    let latency_us = start.elapsed().as_micros() as u64;
    let status = res.status().as_u16();
    tracing::info!(
        target: "http",
        method = %method,
        path = %path,
        status,
        latency_us,
        ip = ip.as_deref().unwrap_or("-"),
        "request"
    );
    res
}

pub fn app(state: AppState) -> Router {
    let cfg = state.cfg.clone();
    // Every route is registered in `app::routes`.
    let api = crate::app::routes::api_routes()
        .layer(DefaultBodyLimit::max(256 * 1024))
        .layer(middleware::from_fn_with_state(
            state.clone(),
            same_origin_guard,
        ));

    let origins: Vec<HeaderValue> = cfg
        .cors_origins
        .iter()
        .filter_map(|origin| HeaderValue::from_str(origin).ok())
        .collect();
    let cors = CorsLayer::new()
        .allow_origin(AllowOrigin::list(origins))
        .allow_credentials(true)
        .allow_methods([
            Method::GET,
            Method::POST,
            Method::PUT,
            Method::PATCH,
            Method::DELETE,
            Method::OPTIONS,
        ])
        .allow_headers([header::CONTENT_TYPE, header::AUTHORIZATION]);

    Router::new()
        .nest("/api", api)
        // API-only service: the frontend is served separately (Vite dev server
        // or a static web server / reverse proxy that forwards /api here).
        .fallback(api_not_found)
        .layer(cors)
        .layer(middleware::from_fn(http_trace))
        .layer(middleware::from_fn(crate::common::locale::locale_scope))
        .with_state(state)
}

async fn api_not_found() -> (StatusCode, Json<Value>) {
    let message = crate::common::locale::localize("接口不存在");
    (StatusCode::NOT_FOUND, Json(json!({ "error": message })))
}
