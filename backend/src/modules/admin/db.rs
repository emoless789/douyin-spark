//! Queries behind the admin console: admin sessions, audit log, settings,
//! email verification codes, and aggregate statistics.

use crate::infrastructure::db::Db;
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

/// `(id, name, email, disabled, created_at, last_login_at, state_json,
/// has_cookies, today_total, today_sent, today_failed)`
pub type UserListRow = (
    String,
    String,
    String,
    bool,
    i64,
    Option<i64>,
    String,
    bool,
    i64,
    i64,
    i64,
);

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

    /// Paged user list with today's send counts, newest first. `douyin_only` keeps
    /// only users with a Douyin account connected.
    pub async fn list_users_admin(
        &self,
        q: Option<&str>,
        douyin_only: bool,
        today_from: i64,
        today_to: i64,
        limit: i64,
        offset: i64,
    ) -> sqlx::Result<(Vec<UserListRow>, i64)> {
        let pattern = q.map(like_pattern);
        let rows: Vec<UserListRow> = sqlx::query_as(
            "SELECT u.id, u.name, u.email, u.disabled, u.created_at, u.last_login_at,
                    u.state_json::text,
                    EXISTS (SELECT 1 FROM douyin_sessions ds WHERE ds.user_id = u.id),
                    COALESCE(t.total, 0), COALESCE(t.sent, 0), COALESCE(t.failed, 0)
             FROM users u
             LEFT JOIN (
               SELECT user_id, COUNT(*) AS total,
                      COUNT(*) FILTER (WHERE status = 'sent') AS sent,
                      COUNT(*) FILTER (WHERE status = 'failed') AS failed
               FROM deliveries WHERE sent_at >= $1 AND sent_at < $2 GROUP BY user_id
             ) t ON t.user_id = u.id
             WHERE ($3::text IS NULL OR u.name ILIKE $3 ESCAPE '\\' OR u.email ILIKE $3 ESCAPE '\\'
                    OR (u.state_json->'douyin'->>'nickname') ILIKE $3 ESCAPE '\\'
                    OR (u.state_json->'douyin'->>'douyinId') ILIKE $3 ESCAPE '\\')
               AND (NOT $6::bool OR jsonb_typeof(u.state_json->'douyin') = 'object')
             ORDER BY u.created_at DESC
             LIMIT $4 OFFSET $5",
        )
        .bind(today_from)
        .bind(today_to)
        .bind(pattern.as_deref())
        .bind(limit)
        .bind(offset)
        .bind(douyin_only)
        .fetch_all(&self.pool)
        .await?;
        let total: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM users u
             WHERE ($1::text IS NULL OR u.name ILIKE $1 ESCAPE '\\' OR u.email ILIKE $1 ESCAPE '\\'
                    OR (u.state_json->'douyin'->>'nickname') ILIKE $1 ESCAPE '\\'
                    OR (u.state_json->'douyin'->>'douyinId') ILIKE $1 ESCAPE '\\')
               AND (NOT $2::bool OR jsonb_typeof(u.state_json->'douyin') = 'object')",
        )
        .bind(pattern.as_deref())
        .bind(douyin_only)
        .fetch_one(&self.pool)
        .await?;
        Ok((rows, total))
    }

    pub async fn user_disabled(&self, user_id: &str) -> sqlx::Result<bool> {
        let flag: Option<bool> = sqlx::query_scalar("SELECT disabled FROM users WHERE id = $1")
            .bind(user_id)
            .fetch_optional(&self.pool)
            .await?;
        Ok(flag.unwrap_or(false))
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
