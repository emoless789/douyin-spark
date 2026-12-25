use crate::middleware::auth::{
    AuthUser, clear_session_cookie_value, dummy_password_hash, hash_password, issue_session,
    read_session_token, session_cookie_value, token_hash, verify_password,
};
use crate::common::error::ApiError;
use crate::domain::models::{
    Delivery, DouyinAccount, Schedule, Spark, SparkMessage, SparkStatus, StickerMessage, TONES,
    User, WorkspaceData, WorkspaceView, message_at,
};
use crate::domain::seed;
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
use axum::routing::{delete, get, patch, post, put};
use axum::Router;
use serde::Deserialize;
use serde_json::{Value, json};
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

fn clean_days(raw: &[u8]) -> Result<Vec<u8>, ApiError> {
    let mut days = raw.to_vec();
    days.sort_unstable();
    days.dedup();
    if days.is_empty() {
        return Err(ApiError::bad_request("至少选择一个发送日"));
    }
    if days.iter().any(|d| *d > 6) {
        return Err(ApiError::bad_request("发送日无效"));
    }
    Ok(days)
}

fn clean_messages(raw: &[SparkMessage]) -> Result<Vec<SparkMessage>, ApiError> {
    if raw.is_empty() {
        return Err(ApiError::bad_request("至少需要一条轮换文案"));
    }
    if raw.len() > 12 {
        return Err(ApiError::bad_request("轮换文案最多 12 条"));
    }
    let mut out = Vec::with_capacity(raw.len());
    for item in raw {
        match item {
            SparkMessage::Text(text) => {
                let trimmed = text.trim();
                if trimmed.is_empty() {
                    return Err(ApiError::bad_request("轮换文案不能为空"));
                }
                if trimmed.chars().count() > 200 {
                    return Err(ApiError::bad_request("单条文案最多 200 个字符"));
                }
                out.push(SparkMessage::Text(trimmed.to_string()));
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
                out.push(SparkMessage::Sticker(StickerMessage {
                    sticker_id: sticker_id.to_string(),
                    name: name.to_string(),
                    url: url.to_string(),
                    width: dim(sticker.width),
                    height: dim(sticker.height),
                }));
            }
        }
    }
    Ok(out)
}

fn clean_time(raw: &str) -> Result<String, ApiError> {
    let time = raw.trim();
    if !is_valid_time(time) {
        return Err(ApiError::bad_request("时间格式应为 HH:mm"));
    }
    Ok(time.to_string())
}

async fn view_for_user(state: &AppState, user_id: &str) -> Result<WorkspaceView, ApiError> {
    let row = state
        .db
        .find_user_by_id(user_id)
        .await
        .map_err(internal)?
        .ok_or_else(|| ApiError::not_found("用户不存在"))?;
    Ok(WorkspaceView {
        user: User {
            name: row.name,
            email: row.email,
        },
        data: row.data,
    })
}

// ---------------------------------------------------------------------------
// Health
// ---------------------------------------------------------------------------

async fn health(State(state): State<AppState>) -> Json<Value> {
    let signer = state.douyin.signer_health().await.ok();
    Json(json!({
        "ok": true,
        "service": "douyin-fire",
        "version": env!("CARGO_PKG_VERSION"),
        "signer": signer.is_some(),
        "signer_bdms": signer.as_ref().map(|h| h.bdms.clone()),
    }))
}

// ---------------------------------------------------------------------------
// Auth
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct RegisterReq {
    name: String,
    email: String,
    password: String,
    #[serde(default)]
    code: Option<String>,
}

#[derive(Deserialize)]
struct EmailCodeReq {
    email: String,
}

/// Sends a registration code to an unregistered address. Rate limited per
/// address (one per minute) and per client IP.
async fn send_email_code(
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


#[derive(Deserialize)]
struct LoginReq {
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

async fn register(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    Json(req): Json<RegisterReq>,
) -> Result<(StatusCode, HeaderMap, Json<WorkspaceView>), ApiError> {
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
    let data = seed::empty_workspace(now);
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
    use crate::modules::admin::db::CodeCheck;
    match check {
        CodeCheck::Ok => {}
        CodeCheck::Missing => return Err(ApiError::bad_request("请先获取邮箱验证码")),
        CodeCheck::Expired => return Err(ApiError::bad_request("验证码已过期，请重新获取")),
        CodeCheck::TooManyAttempts => {
            return Err(ApiError::bad_request("错误次数过多，请重新获取验证码"));
        }
        CodeCheck::Mismatch => return Err(ApiError::bad_request("验证码不正确")),
    }
    state
        .db
        .create_user(&user_id, &name, &email, &hash, now, &data)
        .await?;
    let headers = session_headers(&state, &user_id).await?;
    Ok((
        StatusCode::CREATED,
        headers,
        Json(WorkspaceView {
            user: User { name, email },
            data,
        }),
    ))
}

async fn login(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    Json(req): Json<LoginReq>,
) -> Result<(HeaderMap, Json<WorkspaceView>), ApiError> {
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
    Ok((
        headers,
        Json(WorkspaceView {
            user: User {
                name: row.name,
                email: row.email,
            },
            data: row.data,
        }),
    ))
}

async fn logout(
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
struct ChangePasswordReq {
    current_password: String,
    new_password: String,
}

#[derive(Deserialize)]
struct DeleteAccountReq {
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

async fn change_password(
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

async fn delete_account(
    State(state): State<AppState>,
    user: AuthUser,
    Json(req): Json<DeleteAccountReq>,
) -> Result<(HeaderMap, Json<Value>), ApiError> {
    confirm_current_password(&state, &user.id, req.password).await?;
    state.db.delete_user(&user.id).await.map_err(internal)?;
    let mut out = HeaderMap::new();
    out.insert(
        header::SET_COOKIE,
        clear_session_cookie_value(state.cfg.cookie_secure),
    );
    Ok((out, Json(json!({ "ok": true }))))
}

// ---------------------------------------------------------------------------
// Workspace
// ---------------------------------------------------------------------------

async fn get_workspace(
    State(state): State<AppState>,
    user: AuthUser,
) -> Result<Json<WorkspaceView>, ApiError> {
    view_for_user(&state, &user.id).await.map(Json)
}

#[derive(Deserialize)]
struct ProfileReq {
    name: String,
    email: String,
}

async fn update_profile(
    State(state): State<AppState>,
    user: AuthUser,
    Json(req): Json<ProfileReq>,
) -> Result<Json<WorkspaceView>, ApiError> {
    let name = validate_name(&req.name)?;
    let email = validate_email(&req.email)?;
    state.db.update_profile(&user.id, &name, &email).await?;
    view_for_user(&state, &user.id).await.map(Json)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PrefsReq {
    #[serde(default)]
    notify_failure: Option<bool>,
    #[serde(default)]
    notify_summary: Option<bool>,
}

async fn update_prefs(
    State(state): State<AppState>,
    user: AuthUser,
    Json(req): Json<PrefsReq>,
) -> Result<Json<WorkspaceView>, ApiError> {
    state.db.mutate_workspace(&user.id, |ws| {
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
struct AddSparkReq {
    name: String,
    #[serde(default)]
    douyin_id: String,
    tone: String,
    time: String,
    days: Vec<u8>,
    messages: Vec<SparkMessage>,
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
    days: Vec<u8>,
    messages: Vec<SparkMessage>,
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
    let days = clean_days(&req.days)?;
    let messages = clean_messages(&req.messages)?;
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
        days,
        messages,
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

fn insert_spark(ws: &mut WorkspaceData, spark: PreparedSpark, now: i64) -> Result<(), ApiError> {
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
        days: spark.days,
        messages: spark.messages,
        enabled: spark.enabled,
        next_index: 0,
        created_at: now,
        enabled_at: now,
    });
    Ok(())
}

async fn add_spark(
    State(state): State<AppState>,
    user: AuthUser,
    Json(req): Json<AddSparkReq>,
) -> Result<Json<WorkspaceView>, ApiError> {
    let prepared = prepare_spark(req)?;
    let now = now_ms();
    state.db.mutate_workspace(&user.id, |ws| insert_spark(ws, prepared, now)).await?;
    view_for_user(&state, &user.id).await.map(Json)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AddSparksReq {
    sparks: Vec<AddSparkReq>,
}

async fn add_sparks(
    State(state): State<AppState>,
    user: AuthUser,
    Json(req): Json<AddSparksReq>,
) -> Result<Json<WorkspaceView>, ApiError> {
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
    state.db.mutate_workspace(&user.id, |ws| {
        for spark in prepared {
            insert_spark(ws, spark, now)?;
        }
        Ok(())
    }).await?;
    view_for_user(&state, &user.id).await.map(Json)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SaveScheduleReq {
    time: String,
    days: Vec<u8>,
    messages: Vec<SparkMessage>,
    enabled: bool,
}

async fn save_schedule(
    State(state): State<AppState>,
    user: AuthUser,
    Path(schedule_id): Path<String>,
    Json(req): Json<SaveScheduleReq>,
) -> Result<Json<WorkspaceView>, ApiError> {
    let time = clean_time(&req.time)?;
    let days = clean_days(&req.days)?;
    let messages = clean_messages(&req.messages)?;
    let now = now_ms();

    state.db.mutate_workspace(&user.id, |ws| {
        let Some(schedule) = ws.schedules.iter_mut().find(|s| s.id == schedule_id) else {
            return Err(ApiError::not_found("计划不存在"));
        };
        schedule.time = time;
        schedule.days = days;
        schedule.messages = messages;
        schedule.enabled = req.enabled;
        schedule.next_index = 0;
        if req.enabled {
            schedule.enabled_at = now;
        }
        Ok(())
    }).await?;
    view_for_user(&state, &user.id).await.map(Json)
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct ToggleReq {
    #[serde(default)]
    enabled: Option<bool>,
}

/// Flip a plan, or set it to an explicit desired state. Explicit state makes
/// repeated clicks from a laggy client idempotent instead of double-flipping.
async fn toggle_schedule(
    State(state): State<AppState>,
    user: AuthUser,
    Path(schedule_id): Path<String>,
    body: Option<Json<ToggleReq>>,
) -> Result<Json<WorkspaceView>, ApiError> {
    let desired = body.and_then(|b| b.enabled);
    let now = now_ms();
    state.db.mutate_workspace(&user.id, |ws| {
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

async fn send_now(
    State(state): State<AppState>,
    user: AuthUser,
    Path(schedule_id): Path<String>,
) -> Result<Json<WorkspaceView>, ApiError> {
    let lock = state.send_lock(&user.id);
    let _guard = lock.lock().await;

    let ws = state
        .db
        .load_workspace(&user.id)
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
    let message = message_at(&schedule)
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

    state.db.mutate_workspace(&user.id, |latest| {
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
        if status == "sent" {
            if let Some(current) = latest.schedules.iter_mut().find(|s| s.id == schedule_id) {
                let len = current.messages.len().max(1);
                current.next_index = (current.next_index + 1) % len;
            }
        }
        Ok(())
    }).await?;
    view_for_user(&state, &user.id).await.map(Json)
}

async fn retry_delivery(
    State(state): State<AppState>,
    user: AuthUser,
    Path(delivery_id): Path<String>,
) -> Result<Json<WorkspaceView>, ApiError> {
    let lock = state.send_lock(&user.id);
    let _guard = lock.lock().await;

    let ws = state
        .db
        .load_workspace(&user.id)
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

    state.db.mutate_workspace(&user.id, |latest| {
        let Some(current) = latest.history.iter_mut().find(|d| d.id == delivery_id) else {
            return Err(ApiError::not_found("发送记录不存在"));
        };
        current.status = status.to_string();
        current.sent_at = now_ms();
        current.error = error.clone();
        latest
            .history
            .sort_by_key(|d| std::cmp::Reverse(d.sent_at));
        // Completing a retry consumes the rotation slot when the plan still
        // points at the retried message; otherwise leave its position alone.
        if status == "sent" {
            if let Some(schedule) = latest
                .schedules
                .iter_mut()
                .find(|s| s.id == delivery.schedule_id)
            {
                let len = schedule.messages.len().max(1);
                let current_message = schedule.messages.get(schedule.next_index % len);
                if current_message.is_some_and(|m| m == &delivery.message) {
                    schedule.next_index = (schedule.next_index + 1) % len;
                }
            }
        }
        Ok(())
    }).await?;
    view_for_user(&state, &user.id).await.map(Json)
}

// ---------------------------------------------------------------------------
// Douyin connect
// ---------------------------------------------------------------------------

async fn douyin_qr_start(
    State(state): State<AppState>,
    user: AuthUser,
) -> Result<Json<crate::modules::douyin::QrSnapshot>, ApiError> {
    enforce_rate(&state, "qr_start_user", &user.id, 30, 300_000)?;
    let snapshot = state.douyin.start_qr(&user.id).await?;
    Ok(Json(snapshot))
}

async fn douyin_qr_status(
    State(state): State<AppState>,
    user: AuthUser,
) -> Result<Json<crate::modules::douyin::QrSnapshot>, ApiError> {
    match state.douyin.poll_qr(&user.id).await? {
        Some(snapshot) => Ok(Json(snapshot)),
        None => Err(ApiError::not_found("请先获取二维码")),
    }
}

async fn douyin_qr_image(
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

async fn douyin_qr_cancel(
    State(state): State<AppState>,
    user: AuthUser,
) -> Json<Value> {
    state.douyin.cancel_qr(&user.id);
    Json(json!({ "ok": true }))
}

#[derive(Deserialize)]
struct PasswordReq {
    account: String,
    password: String,
}

async fn douyin_password(
    State(state): State<AppState>,
    user: AuthUser,
    Json(req): Json<PasswordReq>,
) -> Result<Json<WorkspaceView>, ApiError> {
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

// ---------------------------------------------------------------------------
// Douyin chat list / history
// ---------------------------------------------------------------------------

struct ConvRef {
    id: String,
    conv_type: u32,
    short_id: u64,
}

fn parse_conv_params(
    conversation_id: &str,
    conversation_type: Option<u32>,
    conversation_short_id: Option<&str>,
) -> Result<ConvRef, ApiError> {
    let id = conversation_id.trim();
    if id.is_empty() {
        return Err(ApiError::bad_request("会话 ID 不能为空"));
    }
    if id.chars().count() > 256 {
        return Err(ApiError::bad_request("会话 ID 太长"));
    }
    if id.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(ApiError::bad_request("会话 ID 无效"));
    }
    let conv_type = match conversation_type {
        Some(t) if t == 1 || t == 2 => t,
        Some(_) => return Err(ApiError::bad_request("会话类型无效")),
        None => if id.contains(':') { 1 } else { 2 },
    };
    let short_raw = conversation_short_id.unwrap_or("").trim();
    if short_raw.is_empty() {
        return Err(ApiError::bad_request(
            "缺少会话短 ID，请刷新聊天列表后重试",
        ));
    }
    let short_id = short_raw
        .parse::<u64>()
        .map_err(|_| ApiError::bad_request("会话短 ID 无效"))?;
    Ok(ConvRef {
        id: id.to_string(),
        conv_type,
        short_id,
    })
}

async fn load_connected_account(
    state: &AppState,
    user_id: &str,
) -> Result<DouyinAccount, ApiError> {
    let ws = state
        .db
        .load_workspace(user_id)
        .await
        .map_err(internal)?
        .ok_or_else(|| ApiError::not_found("用户不存在"))?;
    ws.douyin
        .ok_or_else(|| ApiError::bad_request("请先连接抖音账号"))
}

#[derive(Deserialize)]
struct ChatsQuery {
    #[serde(default)]
    limit: Option<usize>,
}

async fn douyin_chats(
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

async fn douyin_stickers(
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

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MessagesQuery {
    conversation_id: String,
    #[serde(default)]
    conversation_type: Option<u32>,
    #[serde(default)]
    conversation_short_id: Option<String>,
    #[serde(default)]
    cursor: Option<String>,
    #[serde(default)]
    limit: Option<usize>,
}

async fn douyin_chat_messages(
    State(state): State<AppState>,
    user: AuthUser,
    Query(query): Query<MessagesQuery>,
) -> Result<Json<crate::modules::douyin::proto::MessagePage>, ApiError> {
    enforce_rate(&state, "douyin_chat_messages_user", &user.id, 120, 300_000)?;
    let conv = parse_conv_params(
        &query.conversation_id,
        query.conversation_type,
        query.conversation_short_id.as_deref(),
    )?;
    let cursor_raw = query.cursor.as_deref().unwrap_or("").trim();
    let cursor = if cursor_raw.is_empty() {
        0
    } else {
        cursor_raw
            .parse::<u64>()
            .map_err(|_| ApiError::bad_request("翻页游标无效"))?
    };
    let limit = query.limit.unwrap_or(50).clamp(1, 100);
    load_connected_account(&state, &user.id).await?;
    let page = state
        .douyin
        .chat_messages(
            &user.id,
            &conv.id,
            conv.conv_type,
            conv.short_id,
            cursor,
            limit,
        )
        .await?;
    Ok(Json(page))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MarkReadReq {
    conversation_id: String,
    #[serde(default)]
    conversation_type: Option<u32>,
    #[serde(default)]
    conversation_short_id: Option<String>,
    read_index: String,
}

async fn douyin_chat_read(
    State(state): State<AppState>,
    user: AuthUser,
    Json(req): Json<MarkReadReq>,
) -> Result<Json<Value>, ApiError> {
    enforce_rate(&state, "douyin_chat_read_user", &user.id, 60, 300_000)?;
    let conv = parse_conv_params(
        &req.conversation_id,
        req.conversation_type,
        req.conversation_short_id.as_deref(),
    )?;
    let read_index = req
        .read_index
        .trim()
        .parse::<u64>()
        .map_err(|_| ApiError::bad_request("已读位置无效"))?;
    if read_index == 0 {
        return Err(ApiError::bad_request("已读位置无效"));
    }
    load_connected_account(&state, &user.id).await?;
    state
        .douyin
        .mark_chat_read(
            &user.id,
            &conv.id,
            conv.conv_type,
            conv.short_id,
            read_index,
        )
        .await?;
    Ok(Json(json!({ "ok": true })))
}

async fn douyin_disconnect(
    State(state): State<AppState>,
    user: AuthUser,
) -> Result<Json<WorkspaceView>, ApiError> {
    state
        .db
        .delete_douyin_session(&user.id)
        .await
        .map_err(internal)?;
    state.douyin.cancel_qr(&user.id);
    state.db.mutate_workspace(&user.id, |ws| {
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
    let api = Router::new()
        .route("/health", get(health))
        .route("/auth/register", post(register))
        .route("/auth/email-code", post(send_email_code))
        .route("/auth/login", post(login))
        .route("/auth/logout", post(logout))
        .route("/auth/password", post(change_password))
        .route("/auth/account", delete(delete_account))
        .route("/workspace", get(get_workspace))
        .route("/workspace/profile", patch(update_profile))
        .route("/workspace/prefs", patch(update_prefs))
        .route("/sparks", post(add_spark))
        .route("/sparks/batch", post(add_sparks))
        .route("/schedules/{id}", put(save_schedule))
        .route("/schedules/{id}/toggle", post(toggle_schedule))
        .route("/schedules/{id}/send", post(send_now))
        .route("/deliveries/{id}/retry", post(retry_delivery))
        .route("/douyin/qr", post(douyin_qr_start).delete(douyin_qr_cancel))
        .route("/douyin/qr/status", get(douyin_qr_status))
        .route("/douyin/qr/image", get(douyin_qr_image))
        .route("/douyin/password", post(douyin_password))
        .route("/douyin/stickers", get(douyin_stickers))
        .route("/douyin/chats", get(douyin_chats))
        .route("/douyin/chats/messages", get(douyin_chat_messages))
        .route("/douyin/chats/read", post(douyin_chat_read))
        .route("/douyin", delete(douyin_disconnect))
        .nest("/admin", crate::modules::admin::router())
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
