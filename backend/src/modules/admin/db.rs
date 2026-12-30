//! Queries behind the admin console: admin sessions, audit log, settings,
//! email verification codes, and aggregate statistics.

use crate::infrastructure::db::{Db, NoticeKind};
use serde::Serialize;

/// Send-attempt counts for a time window.
#[derive(Debug, Clone, Copy, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SendCounts {
    pub total: i64,
    pub sent: i64,
    pub failed: i64,
}

/// Whole-platform totals over all accounts.
#[derive(Debug, Clone, Copy, Default)]
pub struct Totals {
    pub users: i64,
    pub douyin_connected: i64,
    pub disabled: i64,
    pub sparks: i64,
    pub schedules: i64,
    pub schedules_enabled: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodeCheck {
    Ok,
    Missing,
    Expired,
    TooManyAttempts,
    Mismatch,
}

pub const MAX_CODE_ATTEMPTS: i32 = 5;

#[derive(Debug, sqlx::FromRow)]
pub struct UserListRow {
    pub id: String,
    pub name: String,
    pub email: String,
    pub disabled: bool,
    pub created_at: i64,
    pub last_login_at: Option<i64>,
    pub state_json: String,
    pub has_cookies: bool,
    pub today_total: i64,
    pub today_sent: i64,
    pub today_failed: i64,
    pub all_total: i64,
    pub all_sent: i64,
    pub all_failed: i64,
    pub last_delivery_at: Option<i64>,
    pub active_sessions: i64,
    pub douyin_session_updated_at: Option<i64>,
}

/// One schedule across all users, flattened for the admin console.
#[derive(Debug, sqlx::FromRow)]
pub struct AdminScheduleRow {
    pub user_id: String,
    pub user_name: String,
    pub user_email: String,
    pub user_disabled: bool,
    pub douyin_nickname: Option<String>,
    pub douyin_id: Option<String>,
    pub schedule_id: String,
    pub spark_id: String,
    pub spark_name: Option<String>,
    pub time: String,
    pub message_json: Option<String>,
    pub enabled: bool,
    pub created_at: i64,
    pub enabled_at: i64,
    pub delivery_total: i64,
    pub delivery_sent: i64,
    pub delivery_failed: i64,
    pub last_sent_at: Option<i64>,
    pub last_status: Option<String>,
    pub total_count: i64,
}

/// One delivery record across all users.
#[derive(Debug, sqlx::FromRow)]
pub struct AdminDeliveryRow {
    pub id: String,
    pub user_id: String,
    pub user_name: Option<String>,
    pub user_email: Option<String>,
    pub schedule_id: String,
    pub spark_id: String,
    pub spark_name: Option<String>,
    pub message: String,
    pub status: String,
    pub error: Option<String>,
    pub scheduled_for: i64,
    pub sent_at: i64,
    pub total_count: i64,
}

/// `(id, created_at, actor, action, target, detail)`
pub type AuditRow = (i64, i64, String, String, String, String);

/// `(id, created_at, purpose, recipient, provider, status, error, ip)`
pub type EmailLogRow = (i64, i64, String, String, String, String, Option<String>, String);

/// Escapes LIKE wildcards so user input is matched literally.
pub fn like_pattern(raw: &str) -> String {
    let escaped = raw
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    format!("%{escaped}%")
}

impl Db {
    pub async fn create_admin_session(&self, token_hash: &str, now: i64, expires_at: i64) -> sqlx::Result<()> {
        sqlx::query("INSERT INTO admin_sessions (token_hash, created_at, expires_at) VALUES ($1, $2, $3)")
            .bind(token_hash)
            .bind(now)
            .bind(expires_at)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn admin_session_valid(&self, token_hash: &str, now: i64) -> sqlx::Result<bool> {
        let expires: Option<i64> =
            sqlx::query_scalar("SELECT expires_at FROM admin_sessions WHERE token_hash = $1")
                .bind(token_hash)
                .fetch_optional(&self.pool)
                .await?;
        Ok(matches!(expires, Some(exp) if exp > now))
    }

    pub async fn delete_admin_session(&self, token_hash: &str) -> sqlx::Result<()> {
        sqlx::query("DELETE FROM admin_sessions WHERE token_hash = $1")
            .bind(token_hash)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn set_last_login(&self, user_id: &str, now: i64) -> sqlx::Result<()> {
        sqlx::query("UPDATE users SET last_login_at = $2 WHERE id = $1")
            .bind(user_id)
            .bind(now)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Sets the disabled flag. Disabling also revokes every session.
    pub async fn set_user_disabled(&self, user_id: &str, disabled: bool) -> sqlx::Result<u64> {
        let result = sqlx::query("UPDATE users SET disabled = $2 WHERE id = $1")
            .bind(user_id)
            .bind(disabled)
            .execute(&self.pool)
            .await?;
        if disabled {
            self.revoke_user_sessions(user_id).await?;
        }
        Ok(result.rows_affected())
    }

    pub async fn revoke_user_sessions(&self, user_id: &str) -> sqlx::Result<u64> {
        let result = sqlx::query("DELETE FROM sessions WHERE user_id = $1")
            .bind(user_id)
            .execute(&self.pool)
            .await?;
        self.notify(user_id, NoticeKind::Session);
        Ok(result.rows_affected())
    }

    pub async fn append_audit(
        &self,
        now: i64,
        actor: &str,
        action: &str,
        target: &str,
        detail: &str,
    ) -> sqlx::Result<()> {
        sqlx::query(
            "INSERT INTO admin_audit_log (created_at, actor, action, target, detail)
             VALUES ($1, $2, $3, $4, $5)",
        )
        .bind(now)
        .bind(actor)
        .bind(action)
        .bind(target)
        .bind(detail)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn list_audit(&self, limit: i64, offset: i64) -> sqlx::Result<(Vec<AuditRow>, i64)> {
        let rows: Vec<AuditRow> = sqlx::query_as(
            "SELECT id, created_at, actor, action, target, detail FROM admin_audit_log
             ORDER BY id DESC LIMIT $1 OFFSET $2",
        )
        .bind(limit)
        .bind(offset)
        .fetch_all(&self.pool)
        .await?;
        let total: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM admin_audit_log")
            .fetch_one(&self.pool)
            .await?;
        Ok((rows, total))
    }

    /// Records one verification-code send attempt.
    pub async fn append_email_log(
        &self,
        now: i64,
        purpose: &str,
        recipient: &str,
        provider: &str,
        status: &str,
        error: Option<&str>,
        ip: &str,
    ) -> sqlx::Result<()> {
        sqlx::query(
            "INSERT INTO email_send_log (created_at, purpose, recipient, provider, status, error, ip)
             VALUES ($1, $2, $3, $4, $5, $6, $7)",
        )
        .bind(now)
        .bind(purpose)
        .bind(recipient)
        .bind(provider)
        .bind(status)
        .bind(error)
        .bind(ip)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Newest-first page of send attempts. `status` of `None` returns every row.
    pub async fn list_email_logs(
        &self,
        status: Option<&str>,
        limit: i64,
        offset: i64,
    ) -> sqlx::Result<(Vec<EmailLogRow>, i64)> {
        let rows: Vec<EmailLogRow> = sqlx::query_as(
            "SELECT id, created_at, purpose, recipient, provider, status, error, ip
             FROM email_send_log
             WHERE ($1::text IS NULL OR status = $1)
             ORDER BY id DESC LIMIT $2 OFFSET $3",
        )
        .bind(status)
        .bind(limit)
        .bind(offset)
        .fetch_all(&self.pool)
        .await?;
        let total: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM email_send_log WHERE ($1::text IS NULL OR status = $1)",
        )
        .bind(status)
        .fetch_one(&self.pool)
        .await?;
        Ok((rows, total))
    }

    pub async fn get_setting(&self, key: &str) -> sqlx::Result<Option<String>> {
        sqlx::query_scalar("SELECT value_json FROM app_settings WHERE key = $1")
            .bind(key)
            .fetch_optional(&self.pool)
            .await
    }

    pub async fn put_setting(&self, key: &str, value_json: &str) -> sqlx::Result<()> {
        sqlx::query(
            "INSERT INTO app_settings (key, value_json) VALUES ($1, $2)
             ON CONFLICT (key) DO UPDATE SET value_json = EXCLUDED.value_json",
        )
        .bind(key)
        .bind(value_json)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Stores a fresh code for `(email, purpose)`, replacing any previous one.
    pub async fn save_email_code(
        &self,
        email_lower: &str,
        purpose: &str,
        code_hash: &str,
        now: i64,
        expires_at: i64,
    ) -> sqlx::Result<()> {
        sqlx::query(
            "INSERT INTO email_codes (email_lower, purpose, code_hash, expires_at, attempts, created_at)
             VALUES ($1, $2, $3, $4, 0, $5)
             ON CONFLICT (email_lower, purpose) DO UPDATE SET
               code_hash = EXCLUDED.code_hash,
               expires_at = EXCLUDED.expires_at,
               attempts = 0,
               created_at = EXCLUDED.created_at",
        )
        .bind(email_lower)
        .bind(purpose)
        .bind(code_hash)
        .bind(expires_at)
        .bind(now)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Checks a submitted code. A success consumes it; a wrong guess counts
    /// as an attempt, and too many wrong guesses burn the code.
    pub async fn check_email_code(
        &self,
        email_lower: &str,
        purpose: &str,
        code_hash: &str,
        now: i64,
    ) -> sqlx::Result<CodeCheck> {
        let row: Option<(String, i64, i32)> = sqlx::query_as(
            "SELECT code_hash, expires_at, attempts FROM email_codes
             WHERE email_lower = $1 AND purpose = $2",
        )
        .bind(email_lower)
        .bind(purpose)
        .fetch_optional(&self.pool)
        .await?;
        let Some((stored, expires_at, attempts)) = row else {
            return Ok(CodeCheck::Missing);
        };
        if now > expires_at {
            self.delete_email_code(email_lower, purpose).await?;
            return Ok(CodeCheck::Expired);
        }
        if attempts >= MAX_CODE_ATTEMPTS {
            self.delete_email_code(email_lower, purpose).await?;
            return Ok(CodeCheck::TooManyAttempts);
        }
        if stored != code_hash {
            sqlx::query(
                "UPDATE email_codes SET attempts = attempts + 1 WHERE email_lower = $1 AND purpose = $2",
            )
            .bind(email_lower)
            .bind(purpose)
            .execute(&self.pool)
            .await?;
            return Ok(CodeCheck::Mismatch);
        }
        self.delete_email_code(email_lower, purpose).await?;
        Ok(CodeCheck::Ok)
    }

    async fn delete_email_code(&self, email_lower: &str, purpose: &str) -> sqlx::Result<()> {
        sqlx::query("DELETE FROM email_codes WHERE email_lower = $1 AND purpose = $2")
            .bind(email_lower)
            .bind(purpose)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Send-attempt counts in `[from, to)`.
    pub async fn send_counts(
        &self,
        user_id: Option<&str>,
        from: i64,
        to: i64,
    ) -> sqlx::Result<SendCounts> {
        let (total, sent, failed): (i64, i64, i64) = sqlx::query_as(
            "SELECT COUNT(*),
                    COUNT(*) FILTER (WHERE d.status = 'sent'),
                    COUNT(*) FILTER (WHERE d.status = 'failed')
             FROM deliveries d LEFT JOIN users u ON u.id = d.user_id
             WHERE d.sent_at >= $1 AND d.sent_at < $2
               AND ($3::text IS NULL OR d.user_id = $3)",
        )
        .bind(from)
        .bind(to)
        .bind(user_id)
        .fetch_one(&self.pool)
        .await?;
        Ok(SendCounts { total, sent, failed })
    }

    pub async fn overview_totals(&self) -> sqlx::Result<Totals> {
        let (users, douyin, disabled, sparks, schedules, enabled): (i64, i64, i64, i64, i64, i64) =
            sqlx::query_as(
                "SELECT COUNT(*),
                        COUNT(*) FILTER (WHERE jsonb_typeof(state_json->'douyin') = 'object'),
                        COUNT(*) FILTER (WHERE disabled),
                        COALESCE(SUM(jsonb_array_length(state_json->'sparks')), 0)::bigint,
                        COALESCE(SUM(jsonb_array_length(state_json->'schedules')), 0)::bigint,
                        COALESCE(SUM((SELECT COUNT(*) FROM jsonb_array_elements(state_json->'schedules') s
                                      WHERE (s->>'enabled')::boolean)), 0)::bigint
                 FROM users",
            )
            .fetch_one(&self.pool)
            .await?;
        Ok(Totals {
            users,
            douyin_connected: douyin,
            disabled,
            sparks,
            schedules,
            schedules_enabled: enabled,
        })
    }

    pub async fn registrations_between(&self, from: i64, to: i64) -> sqlx::Result<i64> {
        sqlx::query_scalar(
            "SELECT COUNT(*) FROM registration_log WHERE created_at >= $1 AND created_at < $2",
        )
        .bind(from)
        .bind(to)
        .fetch_one(&self.pool)
        .await
    }

    pub async fn registrations_total(&self) -> sqlx::Result<i64> {
        sqlx::query_scalar("SELECT COUNT(*) FROM registration_log")
            .fetch_one(&self.pool)
            .await
    }

    /// `(local_day_index, sent, failed)` for every day with activity since `since`.
    /// `offset_ms` is the local UTC offset so days follow server local time.
    pub async fn daily_send_buckets(&self, offset_ms: i64, since: i64) -> sqlx::Result<Vec<(i64, i64, i64)>> {
        sqlx::query_as(
            "SELECT (d.sent_at + $1) / 86400000 AS day,
                    COUNT(*) FILTER (WHERE d.status = 'sent'),
                    COUNT(*) FILTER (WHERE d.status = 'failed')
             FROM deliveries d LEFT JOIN users u ON u.id = d.user_id
             WHERE d.sent_at >= $2
             GROUP BY 1 ORDER BY 1",
        )
        .bind(offset_ms)
        .bind(since)
        .fetch_all(&self.pool)
        .await
    }

    pub async fn daily_registration_buckets(&self, offset_ms: i64, since: i64) -> sqlx::Result<Vec<(i64, i64)>> {
        sqlx::query_as(
            "SELECT (created_at + $1) / 86400000 AS day, COUNT(*)
             FROM registration_log WHERE created_at >= $2
             GROUP BY 1 ORDER BY 1",
        )
        .bind(offset_ms)
        .bind(since)
        .fetch_all(&self.pool)
        .await
    }

    /// Paged user list with today's and all-time send counts, newest first.
    /// `douyin_only` keeps only users with a Douyin account connected.
    /// `disabled_only` of `Some(true)` keeps only disabled users, `Some(false)`
    /// keeps only active users.
    pub async fn list_users_admin(
        &self,
        q: Option<&str>,
        douyin_only: bool,
        disabled_only: Option<bool>,
        today_from: i64,
        today_to: i64,
        now: i64,
        limit: i64,
        offset: i64,
    ) -> sqlx::Result<(Vec<UserListRow>, i64)> {
        let pattern = q.map(like_pattern);
        let rows: Vec<UserListRow> = sqlx::query_as(
            "SELECT u.id, u.name, u.email, u.disabled, u.created_at, u.last_login_at,
                    u.state_json::text AS state_json,
                    EXISTS (SELECT 1 FROM douyin_sessions ds WHERE ds.user_id = u.id) AS has_cookies,
                    COALESCE(t.total, 0) AS today_total,
                    COALESCE(t.sent, 0) AS today_sent,
                    COALESCE(t.failed, 0) AS today_failed,
                    COALESCE(a.total, 0) AS all_total,
                    COALESCE(a.sent, 0) AS all_sent,
                    COALESCE(a.failed, 0) AS all_failed,
                    a.last_at AS last_delivery_at,
                    (SELECT COUNT(*) FROM sessions s
                     WHERE s.user_id = u.id AND s.expires_at > $7) AS active_sessions,
                    (SELECT ds.updated_at FROM douyin_sessions ds
                     WHERE ds.user_id = u.id) AS douyin_session_updated_at
             FROM users u
             LEFT JOIN (
               SELECT user_id, COUNT(*) AS total,
                      COUNT(*) FILTER (WHERE status = 'sent') AS sent,
                      COUNT(*) FILTER (WHERE status = 'failed') AS failed
               FROM deliveries WHERE sent_at >= $1 AND sent_at < $2 GROUP BY user_id
             ) t ON t.user_id = u.id
             LEFT JOIN (
               SELECT user_id, COUNT(*) AS total,
                      COUNT(*) FILTER (WHERE status = 'sent') AS sent,
                      COUNT(*) FILTER (WHERE status = 'failed') AS failed,
                      MAX(sent_at) AS last_at
               FROM deliveries GROUP BY user_id
             ) a ON a.user_id = u.id
             WHERE ($3::text IS NULL OR u.name ILIKE $3 ESCAPE '\\' OR u.email ILIKE $3 ESCAPE '\\'
                    OR (u.state_json->'douyin'->>'nickname') ILIKE $3 ESCAPE '\\'
                    OR (u.state_json->'douyin'->>'douyinId') ILIKE $3 ESCAPE '\\'
                    OR u.id ILIKE $3 ESCAPE '\\')
               AND (NOT $6::bool OR jsonb_typeof(u.state_json->'douyin') = 'object')
               AND ($8::boolean IS NULL OR u.disabled = $8)
             ORDER BY u.created_at DESC
             LIMIT $4 OFFSET $5",
        )
        .bind(today_from)
        .bind(today_to)
        .bind(pattern.as_deref())
        .bind(limit)
        .bind(offset)
        .bind(douyin_only)
        .bind(now)
        .bind(disabled_only)
        .fetch_all(&self.pool)
        .await?;
        let total: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM users u
             WHERE ($1::text IS NULL OR u.name ILIKE $1 ESCAPE '\\' OR u.email ILIKE $1 ESCAPE '\\'
                    OR (u.state_json->'douyin'->>'nickname') ILIKE $1 ESCAPE '\\'
                    OR (u.state_json->'douyin'->>'douyinId') ILIKE $1 ESCAPE '\\'
                    OR u.id ILIKE $1 ESCAPE '\\')
               AND (NOT $2::bool OR jsonb_typeof(u.state_json->'douyin') = 'object')
               AND ($3::boolean IS NULL OR u.disabled = $3)",
        )
        .bind(pattern.as_deref())
        .bind(douyin_only)
        .bind(disabled_only)
        .fetch_one(&self.pool)
        .await?;
        Ok((rows, total))
    }

    /// Every schedule across all users, with owner, friend name and delivery
    /// aggregates. `enabled` filters to enabled (`Some(true)`) or paused
    /// (`Some(false)`) schedules. Ordered by owner join date, then time.
    pub async fn list_schedules_admin(
        &self,
        q: Option<&str>,
        enabled: Option<bool>,
        limit: i64,
        offset: i64,
    ) -> sqlx::Result<(Vec<AdminScheduleRow>, i64)> {
        let pattern = q.map(like_pattern);
        let rows: Vec<AdminScheduleRow> = sqlx::query_as(
            "SELECT u.id AS user_id, u.name AS user_name, u.email AS user_email,
                    u.disabled AS user_disabled,
                    u.state_json->'douyin'->>'nickname' AS douyin_nickname,
                    u.state_json->'douyin'->>'douyinId' AS douyin_id,
                    s->>'id' AS schedule_id, COALESCE(s->>'sparkId', '') AS spark_id,
                    sp.name AS spark_name,
                    COALESCE(s->>'time', '') AS time,
                    (s->'message')::text AS message_json,
                    COALESCE((s->>'enabled')::boolean, false) AS enabled,
                    COALESCE((s->>'createdAt')::bigint, 0) AS created_at,
                    COALESCE((s->>'enabledAt')::bigint, 0) AS enabled_at,
                    COALESCE(agg.total, 0) AS delivery_total,
                    COALESCE(agg.sent, 0) AS delivery_sent,
                    COALESCE(agg.failed, 0) AS delivery_failed,
                    agg.last_sent_at, agg.last_status,
                    COUNT(*) OVER() AS total_count
             FROM users u
             CROSS JOIN LATERAL jsonb_array_elements(
               CASE WHEN jsonb_typeof(u.state_json->'schedules') = 'array'
                    THEN u.state_json->'schedules' ELSE '[]'::jsonb END
             ) AS s
             LEFT JOIN LATERAL (
               SELECT sp->>'name' AS name
               FROM jsonb_array_elements(
                 CASE WHEN jsonb_typeof(u.state_json->'sparks') = 'array'
                      THEN u.state_json->'sparks' ELSE '[]'::jsonb END
               ) AS sp
               WHERE sp->>'id' = s->>'sparkId'
               LIMIT 1
             ) sp ON TRUE
             LEFT JOIN LATERAL (
               SELECT COUNT(*) AS total,
                      COUNT(*) FILTER (WHERE d.status = 'sent') AS sent,
                      COUNT(*) FILTER (WHERE d.status = 'failed') AS failed,
                      MAX(d.sent_at) AS last_sent_at,
                      (ARRAY_AGG(d.status ORDER BY d.sent_at DESC))[1] AS last_status
               FROM deliveries d
               WHERE d.user_id = u.id AND d.schedule_id = s->>'id'
             ) agg ON TRUE
             WHERE ($1::text IS NULL
                    OR u.name ILIKE $1 ESCAPE '\\'
                    OR u.email ILIKE $1 ESCAPE '\\'
                    OR u.id ILIKE $1 ESCAPE '\\'
                    OR COALESCE(s->>'id', '') ILIKE $1 ESCAPE '\\'
                    OR COALESCE(s->>'sparkId', '') ILIKE $1 ESCAPE '\\'
                    OR COALESCE(sp.name, '') ILIKE $1 ESCAPE '\\'
                    OR COALESCE(s->>'time', '') ILIKE $1 ESCAPE '\\'
                    OR COALESCE(s->>'message', '') ILIKE $1 ESCAPE '\\'
                    OR COALESCE(s->'message'->>'name', '') ILIKE $1 ESCAPE '\\')
               AND ($2::boolean IS NULL OR COALESCE((s->>'enabled')::boolean, false) = $2)
             ORDER BY u.created_at DESC, COALESCE(s->>'time', ''), s->>'id'
             LIMIT $3 OFFSET $4",
        )
        .bind(pattern.as_deref())
        .bind(enabled)
        .bind(limit)
        .bind(offset)
        .fetch_all(&self.pool)
        .await?;
        let total = rows.first().map(|row| row.total_count).unwrap_or(0);
        Ok((rows, total))
    }

    /// Every delivery record across all users, newest first, with owner and
    /// friend names. `status` is `Some("sent")`, `Some("failed")` or `None`.
    #[allow(clippy::too_many_arguments)]
    pub async fn list_deliveries_admin(
        &self,
        q: Option<&str>,
        status: Option<&str>,
        user_id: Option<&str>,
        from: Option<i64>,
        to: Option<i64>,
        limit: i64,
        offset: i64,
    ) -> sqlx::Result<(Vec<AdminDeliveryRow>, i64)> {
        let pattern = q.map(like_pattern);
        let rows: Vec<AdminDeliveryRow> = sqlx::query_as(
            "SELECT d.id, d.user_id, u.name AS user_name, u.email AS user_email,
                    d.schedule_id, d.spark_id,
                    (SELECT sp->>'name'
                     FROM jsonb_array_elements(
                       CASE WHEN jsonb_typeof(u.state_json->'sparks') = 'array'
                            THEN u.state_json->'sparks' ELSE '[]'::jsonb END
                     ) AS sp
                     WHERE sp->>'id' = d.spark_id
                     LIMIT 1) AS spark_name,
                    d.message, d.status, d.error, d.scheduled_for, d.sent_at,
                    COUNT(*) OVER() AS total_count
             FROM deliveries d
             LEFT JOIN users u ON u.id = d.user_id
             WHERE ($1::text IS NULL
                    OR d.message ILIKE $1 ESCAPE '\\'
                    OR COALESCE(d.error, '') ILIKE $1 ESCAPE '\\'
                    OR d.id ILIKE $1 ESCAPE '\\'
                    OR d.schedule_id ILIKE $1 ESCAPE '\\'
                    OR d.spark_id ILIKE $1 ESCAPE '\\'
                    OR COALESCE(u.name, '') ILIKE $1 ESCAPE '\\'
                    OR COALESCE(u.email, '') ILIKE $1 ESCAPE '\\'
                    OR EXISTS (
                      SELECT 1 FROM jsonb_array_elements(
                        CASE WHEN jsonb_typeof(u.state_json->'sparks') = 'array'
                             THEN u.state_json->'sparks' ELSE '[]'::jsonb END
                      ) AS sp
                      WHERE sp->>'id' = d.spark_id AND (sp->>'name') ILIKE $1 ESCAPE '\\'
                    ))
               AND ($2::text IS NULL OR d.status = $2)
               AND ($3::text IS NULL OR d.user_id = $3)
               AND ($4::bigint IS NULL OR d.sent_at >= $4)
               AND ($5::bigint IS NULL OR d.sent_at < $5)
             ORDER BY d.sent_at DESC, d.id DESC
             LIMIT $6 OFFSET $7",
        )
        .bind(pattern.as_deref())
        .bind(status)
        .bind(user_id)
        .bind(from)
        .bind(to)
        .bind(limit)
        .bind(offset)
        .fetch_all(&self.pool)
        .await?;
        let total = rows.first().map(|row| row.total_count).unwrap_or(0);
        Ok((rows, total))
    }

    /// `(created_at, expires_at)` of every login session of a user.
    pub async fn user_sessions_admin(&self, user_id: &str) -> sqlx::Result<Vec<(i64, i64)>> {
        sqlx::query_as(
            "SELECT created_at, expires_at FROM sessions WHERE user_id = $1 ORDER BY expires_at DESC",
        )
        .bind(user_id)
        .fetch_all(&self.pool)
        .await
    }

    pub async fn user_disabled(&self, user_id: &str) -> sqlx::Result<bool> {
        let flag: Option<bool> = sqlx::query_scalar("SELECT disabled FROM users WHERE id = $1")
            .bind(user_id)
            .fetch_optional(&self.pool)
            .await?;
        Ok(flag.unwrap_or(false))
    }

    pub async fn douyin_session_updated_at(&self, user_id: &str) -> sqlx::Result<Option<i64>> {
        sqlx::query_scalar("SELECT updated_at FROM douyin_sessions WHERE user_id = $1")
            .bind(user_id)
            .fetch_optional(&self.pool)
            .await
    }

    /// `(id, name, email, disabled, created_at, last_login_at, state_json, has_cookies)`
    pub async fn user_admin_row(
        &self,
        user_id: &str,
    ) -> sqlx::Result<Option<(String, String, String, bool, i64, Option<i64>, String, bool)>> {
        sqlx::query_as(
            "SELECT id, name, email, disabled, created_at, last_login_at, state_json::text,
                    EXISTS (SELECT 1 FROM douyin_sessions ds WHERE ds.user_id = users.id)
             FROM users WHERE id = $1",
        )
        .bind(user_id)
        .fetch_optional(&self.pool)
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::like_pattern;

    #[test]
    fn like_pattern_escapes_wildcards() {
        assert_eq!(like_pattern("a_b%c\\d"), "%a\\_b\\%c\\\\d%");
    }
}
