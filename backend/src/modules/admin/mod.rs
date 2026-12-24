//! Admin console API under `/api/admin`.
//!
//! Admin sessions use their own cookie (`hz_admin`) and table, so a user
//! session can never reach these routes. Every mutating action is written to
//! `admin_audit_log`.

pub mod config;
pub mod db;


use crate::modules::admin::db::SendCounts;
use crate::app::api::{ClientIp, enforce_rate, validate_email};
use crate::middleware::auth::{generate_token, hash_password, token_hash, verify_password};
use crate::infrastructure::email::{self, EmailSettings};
use crate::common::error::ApiError;
use crate::domain::models::WorkspaceData;
use crate::app::state::AppState;
use crate::common::util::now_ms;
use axum::Json;
use axum::Router;
use axum::extract::{FromRequestParts, Path, Query, State};
use axum::http::header::{self, COOKIE};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue};
use axum::routing::{get, post};
use chrono::{Local, NaiveDate, TimeDelta};
use rand::Rng;
use serde::Deserialize;
use serde_json::{Value, json};

pub const ADMIN_COOKIE: &str = "hz_admin";
const ADMIN_SESSION_SECS: i64 = 8 * 3600;
const DAY_MS: i64 = 86_400_000;
const TEMP_PASSWORD_CHARS: usize = 12;
const TEMP_PASSWORD_ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZabcdefghjkmnpqrstuvwxyz23456789";

// ---------------------------------------------------------------------------
// Session
// ---------------------------------------------------------------------------

fn read_admin_token(headers: &HeaderMap) -> Option<String> {
    for value in headers.get_all(COOKIE) {
        let Ok(raw) = value.to_str() else { continue };
        for pair in raw.split(';') {
            if let Some((name, value)) = pair.trim().split_once('=') {
                if name == ADMIN_COOKIE && !value.is_empty() {
                    return Some(value.to_string());
                }
            }
        }
    }
    None
}

fn admin_cookie(token: &str, max_age_secs: i64, secure: bool) -> HeaderValue {
    let mut value = format!(
        "{ADMIN_COOKIE}={token}; Path=/; HttpOnly; SameSite=Strict; Max-Age={max_age_secs}"
    );
    if secure {
        value.push_str("; Secure");
    }
    HeaderValue::from_str(&value).expect("admin cookie is valid ASCII")
}

/// Proves an admin session. Rejects when admin credentials are not configured.
pub struct AdminOperator {
    pub username: String,
}

impl FromRequestParts<AppState> for AdminOperator {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Self::Rejection> {
        let admin = state
            .admin
            .as_ref()
            .ok_or_else(|| ApiError::unavailable("管理员账号未配置"))?;
        let token = read_admin_token(&parts.headers)
            .ok_or_else(|| ApiError::unauthorized("请先登录管理后台"))?;
        let valid = state
            .db
            .admin_session_valid(&token_hash(&token), now_ms())
            .await?;
        if !valid {
            return Err(ApiError::unauthorized("管理员登录已过期，请重新登录"));
        }
        Ok(AdminOperator {
            username: admin.username.clone(),
        })
    }
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/login", post(login))
        .route("/logout", post(logout))
        .route("/me", get(me))
        .route("/overview", get(overview))
        .route("/stats/daily", get(daily_stats))
        .route("/users", get(list_users))
        .route("/users/{id}", get(user_detail))
        .route("/users/{id}/disabled", post(set_disabled))
        .route("/users/{id}/reset-password", post(reset_password))
        .route("/users/{id}/revoke-sessions", post(revoke_sessions))
        .route("/users/{id}/schedules/{sid}/toggle", post(toggle_schedule))
        .route("/email-settings", get(get_email_settings).put(put_email_settings))
        .route("/email-settings/test", post(test_email))
        .route("/email-logs", get(email_logs))
        .route("/audit", get(audit_log))
}

#[derive(Deserialize)]
struct LoginReq {
    username: String,
    password: String,
}

async fn login(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    Json(req): Json<LoginReq>,
) -> Result<(HeaderMap, Json<Value>), ApiError> {
    let admin = state
        .admin
        .clone()
        .ok_or_else(|| ApiError::unavailable("管理员账号未配置"))?;
    enforce_rate(&state, "admin_login_ip", &ip, 20, 300_000)?;
    enforce_rate(&state, "admin_login_user", &req.username.to_lowercase(), 8, 300_000)?;
    let verified = {
        let _permit = state
            .hash_permits
            .acquire()
            .await
            .map_err(|e| ApiError::Internal(e.into()))?;
        verify_password(admin.password_hash.clone(), req.password).await
    };
    let now = now_ms();
    if !(verified && req.username == admin.username) {
        let _ = state
            .db
            .append_audit(now, &req.username, "admin.login_failed", "", &ip)
            .await;
        return Err(ApiError::unauthorized("用户名或密码不正确"));
    }
    let token = generate_token();
    state
        .db
        .create_admin_session(&token_hash(&token), now, now + ADMIN_SESSION_SECS * 1000)
        .await?;
    let _ = state
        .db
        .append_audit(now, &admin.username, "admin.login", "", &ip)
        .await;
    let mut headers = HeaderMap::new();
    headers.insert(
        header::SET_COOKIE,
        admin_cookie(&token, ADMIN_SESSION_SECS, state.cfg.cookie_secure),
    );
    Ok((headers, Json(json!({ "username": admin.username }))))
}

async fn logout(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<(HeaderMap, Json<Value>), ApiError> {
    if let Some(token) = read_admin_token(&headers) {
        state.db.delete_admin_session(&token_hash(&token)).await?;
    }
    let mut out = HeaderMap::new();
    out.insert(
        header::SET_COOKIE,
        admin_cookie("", 0, state.cfg.cookie_secure),
    );
    Ok((out, Json(json!({ "ok": true }))))
}

async fn me(op: AdminOperator) -> Json<Value> {
    Json(json!({ "username": op.username }))
}

// ---------------------------------------------------------------------------
// Statistics
// ---------------------------------------------------------------------------

fn rate(c: SendCounts) -> Value {
    if c.total == 0 {
        Value::Null
    } else {
        json!(c.sent as f64 / c.total as f64)
    }
}

fn counts_json(c: SendCounts) -> Value {
    json!({ "sends": c.total, "sent": c.sent, "failed": c.failed, "successRate": rate(c) })
}

/// Local UTC offset in milliseconds. Days are bucketed in server local time,
/// matching `time_util::is_same_local_day`.
fn local_offset_ms() -> i64 {
    Local::now().offset().local_minus_utc() as i64 * 1000
}

/// `[start, end)` of the local calendar day containing `now`, in UTC ms.
fn local_day_bounds(now: i64, offset: i64) -> (i64, i64) {
    let day = (now + offset).div_euclid(DAY_MS);
    let start = day * DAY_MS - offset;
    (start, start + DAY_MS)
}

async fn overview(State(state): State<AppState>, _op: AdminOperator) -> Result<Json<Value>, ApiError> {
    let now = now_ms();
    let offset = local_offset_ms();
    let (today_from, today_to) = local_day_bounds(now, offset);
    let week_from = now - 7 * DAY_MS;
    let month_from = now - 30 * DAY_MS;
    let until = now + DAY_MS;
    let db = &state.db;

    let today = db.send_counts(None, today_from, today_to).await?;
    let week = db.send_counts(None, week_from, until).await?;
    let month = db.send_counts(None, month_from, until).await?;
    let totals = db.overview_totals().await?;
    let reg_today = db.registrations_between(today_from, today_to).await?;
    let reg_week = db.registrations_between(week_from, until).await?;
    let reg_month = db.registrations_between(month_from, until).await?;
    let reg_total = db.registrations_total().await?;

    Ok(Json(json!({
        "generatedAt": now,
        "timezoneOffsetMinutes": offset / 60_000,
        "note": "统计包含全部账号；发送记录从本功能上线（及回填）后开始计入明细。",
        "today": counts_json(today),
        "last7Days": counts_json(week),
        "last30Days": counts_json(month),
        "users": {
            "total": totals.users,
            "douyinConnected": totals.douyin_connected,
            "disabled": totals.disabled,
            "registeredToday": reg_today,
            "registeredLast7Days": reg_week,
            "registeredLast30Days": reg_month,
            "registeredTotal": reg_total
        },
        "sparks": totals.sparks,
        "schedules": {
            "total": totals.schedules,
            "enabled": totals.schedules_enabled
        }
    })))
}

#[derive(Deserialize)]
struct DailyQuery {
    days: Option<i64>,
}

async fn daily_stats(
    State(state): State<AppState>,
    _op: AdminOperator,
    Query(q): Query<DailyQuery>,
) -> Result<Json<Value>, ApiError> {
    let days = q.days.unwrap_or(30).clamp(1, 365);
    let now = now_ms();
    let offset = local_offset_ms();
    let today_idx = (now + offset).div_euclid(DAY_MS);
    let first_idx = today_idx - (days - 1);
    let since = first_idx * DAY_MS - offset;
    let sends = state.db.daily_send_buckets(offset, since).await?;
    let regs = state.db.daily_registration_buckets(offset, since).await?;

    let epoch = NaiveDate::from_ymd_opt(1970, 1, 1).expect("valid epoch");
    let series: Vec<Value> = (first_idx..=today_idx)
        .map(|idx| {
            let (sent, failed) = sends
                .iter()
                .find(|(d, _, _)| *d == idx)
                .map(|(_, s, f)| (*s, *f))
                .unwrap_or((0, 0));
            let registrations = regs
                .iter()
                .find(|(d, _)| *d == idx)
                .map(|(_, c)| *c)
                .unwrap_or(0);
            let date = epoch
                .checked_add_signed(TimeDelta::days(idx))
                .map(|d| d.to_string())
                .unwrap_or_default();
            let counts = SendCounts {
                total: sent + failed,
                sent,
                failed,
            };
            json!({
                "date": date,
                "sends": counts.total,
                "sent": sent,
                "failed": failed,
                "successRate": rate(counts),
                "registrations": registrations
            })
        })
        .collect();
    Ok(Json(json!({
        "days": days,
        "timezoneOffsetMinutes": offset / 60_000,
        "series": series
    })))
}

// ---------------------------------------------------------------------------
// Users
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct UsersQuery {
    q: Option<String>,
    /// `1` keeps only users with a Douyin account connected.
    douyin: Option<String>,
    page: Option<i64>,
    page_size: Option<i64>,
}

async fn list_users(
    State(state): State<AppState>,
    _op: AdminOperator,
    Query(q): Query<UsersQuery>,
) -> Result<Json<Value>, ApiError> {
    let page = q.page.unwrap_or(1).max(1);
    let size = q.page_size.unwrap_or(20).clamp(1, 100);
    let douyin_only = matches!(q.douyin.as_deref(), Some("1" | "true"));
    let search = q.q.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let now = now_ms();
    let (from, to) = local_day_bounds(now, local_offset_ms());
    let (rows, total) = state
        .db
        .list_users_admin(search, douyin_only, from, to, size, (page - 1) * size)
        .await?;

    let items: Vec<Value> = rows
        .into_iter()
        .map(|(id, name, email, disabled, created_at, last_login, text, has_cookies, t, s, f)| {
            let ws: WorkspaceData = serde_json::from_str(&text).unwrap_or_default();
            json!({
                "id": id,
                "name": name,
                "email": email,
                "disabled": disabled,
                "createdAt": created_at,
                "lastLoginAt": last_login,
                "hasCookies": has_cookies,
                "douyin": ws.douyin,
                "sparkCount": ws.sparks.len(),
                "scheduleCount": ws.schedules.len(),
                "scheduleEnabled": ws.schedules.iter().filter(|s| s.enabled).count(),
                "today": counts_json(SendCounts { total: t, sent: s, failed: f })
            })
        })
        .collect();
    Ok(Json(json!({
        "items": items,
        "total": total,
        "page": page,
        "pageSize": size
    })))
}

async fn user_detail(
    State(state): State<AppState>,
    _op: AdminOperator,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let (uid, name, email, disabled, created_at, last_login, text, has_cookies) = state
        .db
        .user_admin_row(&id)
        .await?
        .ok_or_else(|| ApiError::not_found("用户不存在"))?;
    let ws: WorkspaceData = serde_json::from_str(&text)
        .map_err(|e| ApiError::Internal(anyhow::anyhow!("corrupt workspace JSON: {e}")))?;

    let now = now_ms();
    let (from, to) = local_day_bounds(now, local_offset_ms());
    let db = &state.db;
    let today = db.send_counts(Some(&uid), from, to).await?;
    let week = db.send_counts(Some(&uid), now - 7 * DAY_MS, now + DAY_MS).await?;
    let month = db.send_counts(Some(&uid), now - 30 * DAY_MS, now + DAY_MS).await?;

    let mut deliveries = ws.history.clone();
    deliveries.truncate(200);
    Ok(Json(json!({
        "user": {
            "id": uid,
            "name": name,
            "email": email,
            "disabled": disabled,
            "createdAt": created_at,
            "lastLoginAt": last_login,
            "hasCookies": has_cookies
        },
        "douyin": ws.douyin,
        "stats": {
            "today": counts_json(today),
            "last7Days": counts_json(week),
            "last30Days": counts_json(month)
        },
        "sparks": ws.sparks,
        "schedules": ws.schedules,
        "deliveries": deliveries
    })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DisabledReq {
    disabled: bool,
}

async fn set_disabled(
    State(state): State<AppState>,
    op: AdminOperator,
    Path(id): Path<String>,
    Json(req): Json<DisabledReq>,
) -> Result<Json<Value>, ApiError> {
    let (_, _, email, ..) = state
        .db
        .user_admin_row(&id)
        .await?
        .ok_or_else(|| ApiError::not_found("用户不存在"))?;
    state.db.set_user_disabled(&id, req.disabled).await?;
    let action = if req.disabled { "user.disable" } else { "user.enable" };
    state
        .db
        .append_audit(now_ms(), &op.username, action, &id, &email)
        .await?;
    Ok(Json(json!({ "ok": true, "disabled": req.disabled })))
}

async fn reset_password(
    State(state): State<AppState>,
    op: AdminOperator,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let (_, _, email, ..) = state
        .db
        .user_admin_row(&id)
        .await?
        .ok_or_else(|| ApiError::not_found("用户不存在"))?;
    let temp = random_password();
    let hash = {
        let _permit = state
            .hash_permits
            .acquire()
            .await
            .map_err(|e| ApiError::Internal(e.into()))?;
        hash_password(temp.clone()).await?
    };
    state.db.update_password(&id, &hash).await?;
    let revoked = state.db.revoke_user_sessions(&id).await?;
    state
        .db
        .append_audit(now_ms(), &op.username, "user.reset_password", &id, &email)
        .await?;
    Ok(Json(json!({
        "ok": true,
        "tempPassword": temp,
        "revokedSessions": revoked
    })))
}

async fn revoke_sessions(
    State(state): State<AppState>,
    op: AdminOperator,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let (_, _, email, ..) = state
        .db
        .user_admin_row(&id)
        .await?
        .ok_or_else(|| ApiError::not_found("用户不存在"))?;
    let revoked = state.db.revoke_user_sessions(&id).await?;
    state
        .db
        .append_audit(now_ms(), &op.username, "user.revoke_sessions", &id, &email)
        .await?;
    Ok(Json(json!({ "ok": true, "revokedSessions": revoked })))
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct ToggleReq {
    #[serde(default)]
    enabled: Option<bool>,
}

async fn toggle_schedule(
    State(state): State<AppState>,
    op: AdminOperator,
    Path((id, sid)): Path<(String, String)>,
    body: Option<Json<ToggleReq>>,
) -> Result<Json<Value>, ApiError> {
    let desired = body.and_then(|b| b.0.enabled);
    let now = now_ms();
    let enabled = state
        .db
        .mutate_workspace(&id, |ws| {
            let Some(schedule) = ws.schedules.iter_mut().find(|s| s.id == sid) else {
                return Err(ApiError::not_found("计划不存在"));
            };
            let was_enabled = schedule.enabled;
            let next = desired.unwrap_or(!was_enabled);
            schedule.enabled = next;
            if next && !was_enabled {
                schedule.enabled_at = now;
            }
            Ok(next)
        })
        .await?;
    state
        .db
        .append_audit(now, &op.username, "schedule.toggle", &format!("{id}/{sid}"), &format!("enabled={enabled}"))
        .await?;
    Ok(Json(json!({ "ok": true, "enabled": enabled })))
}

fn random_password() -> String {
    let mut rng = rand::rng();
    (0..TEMP_PASSWORD_CHARS)
        .map(|_| TEMP_PASSWORD_ALPHABET[rng.random_range(0..TEMP_PASSWORD_ALPHABET.len())] as char)
        .collect()
}

// ---------------------------------------------------------------------------
// Email settings
// ---------------------------------------------------------------------------

async fn get_email_settings(
    State(state): State<AppState>,
    _op: AdminOperator,
) -> Result<Json<EmailSettings>, ApiError> {
    let settings = email::load_settings(&state).await?;
    Ok(Json(email::mask_secrets(settings)))
}

async fn put_email_settings(
    State(state): State<AppState>,
    op: AdminOperator,
    Json(mut incoming): Json<EmailSettings>,
) -> Result<Json<EmailSettings>, ApiError> {
    let stored = email::load_settings(&state).await?;
    email::restore_masked_secrets(&mut incoming, &stored);
    incoming.validate().map_err(ApiError::bad_request)?;
    let raw = serde_json::to_string(&incoming)
        .map_err(|e| ApiError::Internal(anyhow::anyhow!("encode email settings: {e}")))?;
    state.db.put_setting(email::SETTINGS_KEY, &raw).await?;
    let detail = format!("provider={} enabled={}", incoming.provider, incoming.enabled);
    state
        .db
        .append_audit(now_ms(), &op.username, "email.update", email::SETTINGS_KEY, &detail)
        .await?;
    Ok(Json(email::mask_secrets(incoming)))
}

#[derive(Deserialize)]
struct TestEmailReq {
    to: String,
}

async fn test_email(
    State(state): State<AppState>,
    op: AdminOperator,
    ClientIp(ip): ClientIp,
    Json(req): Json<TestEmailReq>,
) -> Result<Json<Value>, ApiError> {
    let to = validate_email(&req.to)?;
    if to.contains(['"', '\\']) {
        return Err(ApiError::bad_request("邮箱地址包含不支持的字符"));
    }
    let settings = email::load_settings(&state).await?;
    let code = email::generate_code();
    let outcome = email::send_code(&settings, &to, &code).await;
    email::record_attempt(&state, email::PURPOSE_TEST, &to, &settings.provider, &ip, &outcome).await;
    outcome.map_err(ApiError::BadGateway)?;
    state
        .db
        .append_audit(now_ms(), &op.username, "email.test", &to, &settings.provider)
        .await?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EmailLogQuery {
    /// `sent`, `failed`, or anything else for all attempts.
    status: Option<String>,
    page: Option<i64>,
    page_size: Option<i64>,
}

async fn email_logs(
    State(state): State<AppState>,
    _op: AdminOperator,
    Query(q): Query<EmailLogQuery>,
) -> Result<Json<Value>, ApiError> {
    let page = q.page.unwrap_or(1).max(1);
    let size = q.page_size.unwrap_or(50).clamp(1, 200);
    let status = match q.status.as_deref() {
        Some(s @ ("sent" | "failed")) => Some(s),
        _ => None,
    };
    let (rows, total) = state
        .db
        .list_email_logs(status, size, (page - 1) * size)
        .await?;
    let items: Vec<Value> = rows
        .into_iter()
        .map(|(id, at, purpose, recipient, provider, status, error, ip)| {
            json!({
                "id": id,
                "at": at,
                "purpose": purpose,
                "recipient": recipient,
                "provider": provider,
                "status": status,
                "error": error,
                "ip": ip
            })
        })
        .collect();
    Ok(Json(json!({ "items": items, "total": total, "page": page, "pageSize": size })))
}

// ---------------------------------------------------------------------------
// Audit log
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AuditQuery {
    page: Option<i64>,
    page_size: Option<i64>,
}

async fn audit_log(
    State(state): State<AppState>,
    _op: AdminOperator,
    Query(q): Query<AuditQuery>,
) -> Result<Json<Value>, ApiError> {
    let page = q.page.unwrap_or(1).max(1);
    let size = q.page_size.unwrap_or(50).clamp(1, 200);
    let (rows, total) = state.db.list_audit(size, (page - 1) * size).await?;
    let items: Vec<Value> = rows
        .into_iter()
        .map(|(id, at, actor, action, target, detail)| {
            json!({ "id": id, "at": at, "actor": actor, "action": action, "target": target, "detail": detail })
        })
        .collect();
    Ok(Json(json!({ "items": items, "total": total, "page": page, "pageSize": size })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_day_bounds_cover_exactly_one_day() {
        let offset = 8 * 3_600_000; // UTC+8
        let now = 1_800_000_000_000;
        let (start, end) = local_day_bounds(now, offset);
        assert_eq!(end - start, DAY_MS);
        assert!(start <= now && now < end);
        assert_eq!((start + offset).rem_euclid(DAY_MS), 0, "starts at local midnight");
    }

    #[test]
    fn temp_password_uses_unambiguous_alphabet() {
        let p = random_password();
        assert_eq!(p.len(), TEMP_PASSWORD_CHARS);
        assert!(p.bytes().all(|b| TEMP_PASSWORD_ALPHABET.contains(&b)));
        assert!(!p.contains(['0', 'O', 'l', 'I', '1']));
    }

    #[test]
    fn admin_token_is_read_from_its_own_cookie_only() {
        let mut headers = HeaderMap::new();
        headers.insert(COOKIE, HeaderValue::from_static("hz_session=userTok; hz_admin=adminTok"));
        assert_eq!(read_admin_token(&headers).as_deref(), Some("adminTok"));
        let mut only_user = HeaderMap::new();
        only_user.insert(COOKIE, HeaderValue::from_static("hz_session=userTok"));
        assert!(read_admin_token(&only_user).is_none());
    }
}
