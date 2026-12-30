//! Admin console API under `/api/admin`.
//!
//! Routes are registered in [`crate::app::routes`]. Admin sessions use their
//! own cookie (`hz_admin`) and table, so a user
//! session can never reach these routes. Every mutating action is written to
//! `admin_audit_log`.

pub mod config;
pub mod db;


use crate::modules::admin::db::SendCounts;
use crate::app::api::{ClientIp, enforce_rate, validate_email};
use crate::middleware::auth::{generate_token, hash_password, token_hash, verify_password};
use crate::infrastructure::email::{self, EmailSettings};
use crate::app::settings::{self, RuntimeSettings};
use crate::common::error::ApiError;
use crate::domain::models::{SparkMessage, UserState};
use crate::app::state::AppState;
use crate::common::util::now_ms;
use axum::Json;
use axum::extract::{FromRequestParts, Path, Query, State};
use axum::http::header::{self, COOKIE};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue};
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

#[derive(Deserialize)]
pub(crate) struct LoginReq {
    username: String,
    password: String,
}

pub(crate) async fn login(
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

pub(crate) async fn logout(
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

pub(crate) async fn me(op: AdminOperator) -> Json<Value> {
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

pub(crate) async fn overview(State(state): State<AppState>, _op: AdminOperator) -> Result<Json<Value>, ApiError> {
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
pub(crate) struct DailyQuery {
    days: Option<i64>,
}

pub(crate) async fn daily_stats(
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
pub(crate) struct UsersQuery {
    q: Option<String>,
    /// `1` keeps only users with a Douyin account connected.
    douyin: Option<String>,
    /// `active` or `disabled`; anything else returns every user.
    status: Option<String>,
    page: Option<i64>,
    page_size: Option<i64>,
}

fn parse_bool_flag(raw: Option<&str>) -> Option<bool> {
    match raw.map(str::trim) {
        Some("1" | "true" | "True" | "TRUE") => Some(true),
        Some("0" | "false" | "False" | "FALSE") => Some(false),
        _ => None,
    }
}

/// Turns a stored `SparkMessage` JSON value into the preview text shown in
/// tables plus the structured message itself.
fn message_parts(raw: Option<&str>) -> (Value, String) {
    let Some(raw) = raw else {
        return (Value::Null, String::new());
    };
    if raw == "null" || raw.is_empty() {
        return (Value::Null, String::new());
    }
    match serde_json::from_str::<SparkMessage>(raw) {
        Ok(message) => {
            let value = serde_json::to_value(&message).unwrap_or(Value::Null);
            (value, message.preview())
        }
        Err(_) => (Value::String(raw.to_string()), raw.to_string()),
    }
}

pub(crate) async fn list_users(
    State(state): State<AppState>,
    _op: AdminOperator,
    Query(q): Query<UsersQuery>,
) -> Result<Json<Value>, ApiError> {
    let page = q.page.unwrap_or(1).max(1);
    let size = q.page_size.unwrap_or(20).clamp(1, 100);
    let douyin_only = matches!(q.douyin.as_deref(), Some("1" | "true"));
    let disabled_filter = match q.status.as_deref() {
        Some("disabled" | "1" | "true") => Some(true),
        Some("active" | "0" | "false") => Some(false),
        _ => None,
    };
    let search = q.q.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let now = now_ms();
    let (from, to) = local_day_bounds(now, local_offset_ms());
    let (rows, total) = state
        .db
        .list_users_admin(search, douyin_only, disabled_filter, from, to, now, size, (page - 1) * size)
        .await?;

    let items: Vec<Value> = rows
        .into_iter()
        .map(|row| {
            let ws: UserState = serde_json::from_str(&row.state_json).unwrap_or_default();
            json!({
                "id": row.id,
                "name": row.name,
                "email": row.email,
                "disabled": row.disabled,
                "createdAt": row.created_at,
                "lastLoginAt": row.last_login_at,
                "startedAt": ws.started_at,
                "prefs": ws.prefs,
                "hasCookies": row.has_cookies,
                "douyinSessionUpdatedAt": row.douyin_session_updated_at,
                "douyin": ws.douyin,
                "sparkCount": ws.sparks.len(),
                "scheduleCount": ws.schedules.len(),
                "scheduleEnabled": ws.schedules.iter().filter(|s| s.enabled).count(),
                "activeSessions": row.active_sessions,
                "today": counts_json(SendCounts {
                    total: row.today_total,
                    sent: row.today_sent,
                    failed: row.today_failed
                }),
                "allTime": counts_json(SendCounts {
                    total: row.all_total,
                    sent: row.all_sent,
                    failed: row.all_failed
                }),
                "lastDeliveryAt": row.last_delivery_at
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

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SchedulesQuery {
    q: Option<String>,
    /// `enabled`, `paused`, `1`, `0`, or anything else for all.
    enabled: Option<String>,
    page: Option<i64>,
    page_size: Option<i64>,
}

pub(crate) async fn list_schedules(
    State(state): State<AppState>,
    _op: AdminOperator,
    Query(q): Query<SchedulesQuery>,
) -> Result<Json<Value>, ApiError> {
    let page = q.page.unwrap_or(1).max(1);
    let size = q.page_size.unwrap_or(50).clamp(1, 200);
    let enabled_filter = match q.enabled.as_deref() {
        Some("enabled") => Some(true),
        Some("paused") => Some(false),
        other => parse_bool_flag(other),
    };
    let search = q.q.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let (rows, total) = state
        .db
        .list_schedules_admin(search, enabled_filter, size, (page - 1) * size)
        .await?;
    let items: Vec<Value> = rows
        .into_iter()
        .map(|row| {
            let (message, preview) = message_parts(row.message_json.as_deref());
            json!({
                "id": row.schedule_id,
                "userId": row.user_id,
                "userName": row.user_name,
                "userEmail": row.user_email,
                "userDisabled": row.user_disabled,
                "douyinNickname": row.douyin_nickname,
                "douyinId": row.douyin_id,
                "sparkId": row.spark_id,
                "sparkName": row.spark_name,
                "time": row.time,
                "message": message,
                "messagePreview": preview,
                "enabled": row.enabled,
                "createdAt": row.created_at,
                "enabledAt": row.enabled_at,
                "delivery": {
                    "total": row.delivery_total,
                    "sent": row.delivery_sent,
                    "failed": row.delivery_failed,
                    "lastSentAt": row.last_sent_at,
                    "lastStatus": row.last_status
                }
            })
        })
        .collect();
    Ok(Json(json!({ "items": items, "total": total, "page": page, "pageSize": size })))
}

fn delivery_json(row: crate::modules::admin::db::AdminDeliveryRow) -> Value {
    json!({
        "id": row.id,
        "userId": row.user_id,
        "userName": row.user_name.unwrap_or_default(),
        "userEmail": row.user_email.unwrap_or_default(),
        "scheduleId": row.schedule_id,
        "sparkId": row.spark_id,
        "sparkName": row.spark_name,
        "message": row.message,
        "status": row.status,
        "error": row.error,
        "scheduledFor": row.scheduled_for,
        "sentAt": row.sent_at
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DeliveriesQuery {
    q: Option<String>,
    /// `sent`, `failed`, or anything else for all.
    status: Option<String>,
    user_id: Option<String>,
    from: Option<i64>,
    to: Option<i64>,
    page: Option<i64>,
    page_size: Option<i64>,
}

pub(crate) async fn list_deliveries(
    State(state): State<AppState>,
    _op: AdminOperator,
    Query(q): Query<DeliveriesQuery>,
) -> Result<Json<Value>, ApiError> {
    let page = q.page.unwrap_or(1).max(1);
    let size = q.page_size.unwrap_or(50).clamp(1, 200);
    let status = match q.status.as_deref() {
        Some(s @ ("sent" | "failed")) => Some(s),
        _ => None,
    };
    let search = q.q.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let user_id = q.user_id.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let (rows, total) = state
        .db
        .list_deliveries_admin(search, status, user_id, q.from, q.to, size, (page - 1) * size)
        .await?;
    let items: Vec<Value> = rows.into_iter().map(delivery_json).collect();
    Ok(Json(json!({ "items": items, "total": total, "page": page, "pageSize": size })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct UserDetailQuery {
    page: Option<i64>,
    page_size: Option<i64>,
}

pub(crate) async fn user_detail(
    State(state): State<AppState>,
    _op: AdminOperator,
    Path(id): Path<String>,
    Query(q): Query<UserDetailQuery>,
) -> Result<Json<Value>, ApiError> {
    let (uid, name, email, disabled, created_at, last_login, text, has_cookies) = state
        .db
        .user_admin_row(&id)
        .await?
        .ok_or_else(|| ApiError::not_found("用户不存在"))?;
    let ws: UserState = serde_json::from_str(&text)
        .map_err(|e| ApiError::Internal(anyhow::anyhow!("corrupt state JSON: {e}")))?;

    let page = q.page.unwrap_or(1).max(1);
    let size = q.page_size.unwrap_or(50).clamp(1, 200);
    let now = now_ms();
    let (from, to) = local_day_bounds(now, local_offset_ms());
    let db = &state.db;
    let today = db.send_counts(Some(&uid), from, to).await?;
    let week = db.send_counts(Some(&uid), now - 7 * DAY_MS, now + DAY_MS).await?;
    let month = db.send_counts(Some(&uid), now - 30 * DAY_MS, now + DAY_MS).await?;
    let all_time = db.send_counts(Some(&uid), 0, i64::MAX).await?;
    let (delivery_rows, deliveries_total) = db
        .list_deliveries_admin(None, None, Some(&uid), None, None, size, (page - 1) * size)
        .await?;
    let deliveries: Vec<Value> = delivery_rows.into_iter().map(delivery_json).collect();
    let sessions: Vec<Value> = db
        .user_sessions_admin(&uid)
        .await?
        .into_iter()
        .map(|(created_at, expires_at)| {
            json!({
                "createdAt": created_at,
                "expiresAt": expires_at,
                "active": expires_at > now
            })
        })
        .collect();
    let douyin_updated_at = db.douyin_session_updated_at(&uid).await?;

    Ok(Json(json!({
        "user": {
            "id": uid,
            "name": name,
            "email": email,
            "disabled": disabled,
            "createdAt": created_at,
            "lastLoginAt": last_login,
            "startedAt": ws.started_at,
            "prefs": ws.prefs,
            "hasCookies": has_cookies
        },
        "douyin": ws.douyin,
        "douyinSessionUpdatedAt": douyin_updated_at,
        "sessions": sessions,
        "stats": {
            "today": counts_json(today),
            "last7Days": counts_json(week),
            "last30Days": counts_json(month),
            "allTime": counts_json(all_time)
        },
        "sparks": ws.sparks,
        "schedules": ws.schedules,
        "deliveries": deliveries,
        "deliveriesTotal": deliveries_total,
        "deliveriesPage": page,
        "deliveriesPageSize": size
    })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DisabledReq {
    disabled: bool,
}

pub(crate) async fn set_disabled(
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

pub(crate) async fn reset_password(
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

pub(crate) async fn revoke_sessions(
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
pub(crate) struct ToggleReq {
    #[serde(default)]
    enabled: Option<bool>,
}

pub(crate) async fn toggle_schedule(
    State(state): State<AppState>,
    op: AdminOperator,
    Path((id, sid)): Path<(String, String)>,
    body: Option<Json<ToggleReq>>,
) -> Result<Json<Value>, ApiError> {
    let desired = body.and_then(|b| b.0.enabled);
    let now = now_ms();
    let enabled = state
        .db
        .mutate_state(&id, |ws| {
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
// Runtime settings
// ---------------------------------------------------------------------------

pub(crate) async fn get_runtime_settings(
    State(state): State<AppState>,
    _op: AdminOperator,
) -> Result<Json<RuntimeSettings>, ApiError> {
    settings::load(&state).await.map(Json)
}

pub(crate) async fn put_runtime_settings(
    State(state): State<AppState>,
    op: AdminOperator,
    Json(incoming): Json<RuntimeSettings>,
) -> Result<Json<RuntimeSettings>, ApiError> {
    incoming.validate().map_err(ApiError::bad_request)?;
    let raw = serde_json::to_string(&incoming)
        .map_err(|e| ApiError::Internal(anyhow::anyhow!("encode runtime settings: {e}")))?;
    state.db.put_setting(settings::SETTINGS_KEY, &raw).await?;
    let detail = format!(
        "scheduler={} interval={}s chatSync={}s/{} sse={}s/{}s fallbackPoll={}s loginMethods={:?} playwright(headless={}, timeout={}m)",
        incoming.scheduler_enabled,
        incoming.scheduler_interval_secs,
        incoming.chat_sync_interval_secs,
        incoming.chat_sync_limit,
        incoming.sse_heartbeat_secs,
        incoming.sse_session_check_secs,
        incoming.fallback_poll_secs,
        incoming.login_methods.enabled_names(),
        incoming.playwright_headless,
        incoming.playwright_timeout_minutes,
    );
    state
        .db
        .append_audit(now_ms(), &op.username, "settings.update", settings::SETTINGS_KEY, &detail)
        .await?;
    Ok(Json(incoming))
}

// ---------------------------------------------------------------------------
// Email settings
// ---------------------------------------------------------------------------

pub(crate) async fn get_email_settings(
    State(state): State<AppState>,
    _op: AdminOperator,
) -> Result<Json<EmailSettings>, ApiError> {
    let settings = email::load_settings(&state).await?;
    Ok(Json(email::mask_secrets(settings)))
}

pub(crate) async fn put_email_settings(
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
pub(crate) struct TestEmailReq {
    to: String,
}

pub(crate) async fn test_email(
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
pub(crate) struct EmailLogQuery {
    /// `sent`, `failed`, or anything else for all attempts.
    status: Option<String>,
    page: Option<i64>,
    page_size: Option<i64>,
}

pub(crate) async fn email_logs(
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
pub(crate) struct AuditQuery {
    page: Option<i64>,
    page_size: Option<i64>,
}

pub(crate) async fn audit_log(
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
