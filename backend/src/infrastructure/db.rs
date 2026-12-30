use crate::common::error::ApiError;
use crate::domain::models::{Delivery, DouyinAccount, UserState};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::postgres::{PgPool, PgPoolOptions};
use sqlx::{Connection, PgConnection, Postgres, Transaction};
use std::collections::{BTreeMap, HashMap};
use tokio::sync::broadcast;

/// What happened to a user's data, pushed to open `/api/events` streams.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoticeKind {
    /// The user's state (or profile) changed; clients should refetch.
    State,
    /// One or more of the user's sessions were revoked; clients should
    /// re-check their session and sign out if it is gone.
    Session,
}

#[derive(Clone, Debug)]
pub struct UserNotice {
    pub user_id: String,
    pub kind: NoticeKind,
}

/// Capacity of the per-process notice fan-out. A slow subscriber that falls
/// this far behind receives a single lagged notification instead of blocking.
const NOTICE_CAPACITY: usize = 256;

/// Persisted Douyin cookie state for a connected account.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct StoredDouyinSession {
    #[serde(default)]
    pub cookies: BTreeMap<String, String>,
    /// Cookie name -> domain metadata. Host-only cookies store their host
    /// (e.g. `www.douyin.com`); domain cookies store `douyin.com` or `.douyin.com`.
    #[serde(default)]
    pub cookie_domains: BTreeMap<String, String>,
}

#[derive(Clone, Debug)]
pub struct DouyinSessionRow {
    pub user_id: String,
    pub session: StoredDouyinSession,
    pub device_json: String,
    pub profile: Option<Value>,
    pub updated_at: i64,
}

#[derive(Clone, Debug)]
pub struct UserRow {
    pub id: String,
    pub name: String,
    pub email: String,
    pub password_hash: String,
    pub created_at: i64,
    pub data: UserState,
}

#[derive(Debug)]
pub enum CreateUserError {
    EmailTaken,
    Db(sqlx::Error),
}

impl From<sqlx::Error> for CreateUserError {
    fn from(value: sqlx::Error) -> Self {
        Self::Db(value)
    }
}

impl From<CreateUserError> for ApiError {
    fn from(value: CreateUserError) -> Self {
        match value {
            CreateUserError::EmailTaken => ApiError::conflict("该邮箱已注册"),
            CreateUserError::Db(e) => ApiError::Internal(e.into()),
        }
    }
}

#[derive(Clone)]
pub struct Db {
    pub(crate) pool: PgPool,
    /// In-process fan-out for live updates. Shared by every clone of `Db`.
    notices: broadcast::Sender<UserNotice>,
}

const SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS users (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    email TEXT NOT NULL,
    email_lower TEXT NOT NULL UNIQUE,
    password_hash TEXT NOT NULL,
    is_demo BOOLEAN NOT NULL DEFAULT FALSE,
    created_at BIGINT NOT NULL,
    state_json JSONB NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_users_demo_created ON users(is_demo, created_at);
CREATE TABLE IF NOT EXISTS sessions (
    token_hash TEXT PRIMARY KEY,
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    created_at BIGINT NOT NULL,
    expires_at BIGINT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_sessions_user ON sessions(user_id);
CREATE INDEX IF NOT EXISTS idx_sessions_expires ON sessions(expires_at);
CREATE TABLE IF NOT EXISTS douyin_sessions (
    user_id TEXT PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    cookies_json TEXT NOT NULL,
    device_json TEXT NOT NULL,
    profile_json TEXT,
    updated_at BIGINT NOT NULL
);
ALTER TABLE users ADD COLUMN IF NOT EXISTS disabled BOOLEAN NOT NULL DEFAULT FALSE;
ALTER TABLE users ADD COLUMN IF NOT EXISTS last_login_at BIGINT;
-- One row per send attempt, mirrored from each user's state history. No foreign
-- key: send records outlive a deleted account so statistics stay complete.
CREATE TABLE IF NOT EXISTS deliveries (
    id TEXT PRIMARY KEY,
    user_id TEXT NOT NULL,
    schedule_id TEXT NOT NULL,
    spark_id TEXT NOT NULL,
    message TEXT NOT NULL,
    status TEXT NOT NULL,
    error TEXT,
    scheduled_for BIGINT NOT NULL,
    sent_at BIGINT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_deliveries_user_sent ON deliveries(user_id, sent_at);
CREATE INDEX IF NOT EXISTS idx_deliveries_sent ON deliveries(sent_at);
CREATE TABLE IF NOT EXISTS registration_log (
    user_id TEXT PRIMARY KEY,
    created_at BIGINT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_registration_created ON registration_log(created_at);
CREATE TABLE IF NOT EXISTS admin_sessions (
    token_hash TEXT PRIMARY KEY,
    created_at BIGINT NOT NULL,
    expires_at BIGINT NOT NULL
);
CREATE TABLE IF NOT EXISTS admin_audit_log (
    id BIGSERIAL PRIMARY KEY,
    created_at BIGINT NOT NULL,
    actor TEXT NOT NULL,
    action TEXT NOT NULL,
    target TEXT NOT NULL,
    detail TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS app_settings (
    key TEXT PRIMARY KEY,
    value_json TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS email_codes (
    email_lower TEXT NOT NULL,
    purpose TEXT NOT NULL,
    code_hash TEXT NOT NULL,
    expires_at BIGINT NOT NULL,
    attempts INTEGER NOT NULL DEFAULT 0,
    created_at BIGINT NOT NULL,
    PRIMARY KEY (email_lower, purpose)
);
-- One row per verification-code send attempt, successful or not. The code
-- itself is never stored; `ip` is empty for admin-initiated test sends.
CREATE TABLE IF NOT EXISTS email_send_log (
    id BIGSERIAL PRIMARY KEY,
    created_at BIGINT NOT NULL,
    purpose TEXT NOT NULL,
    recipient TEXT NOT NULL,
    provider TEXT NOT NULL,
    status TEXT NOT NULL,
    error TEXT,
    ip TEXT NOT NULL DEFAULT ''
);
"#;

/// One-time data backfills, each recorded in `app_settings` so they run once.
const BACKFILLS: &[(&str, &str)] = &[
    (
        "backfill_deliveries_v1",
        "INSERT INTO deliveries (id, user_id, schedule_id, spark_id, message, status, error, scheduled_for, sent_at)
         SELECT h->>'id', u.id, COALESCE(h->>'scheduleId', ''), COALESCE(h->>'sparkId', ''),
                COALESCE(h->>'message', ''), COALESCE(h->>'status', 'failed'), h->>'error',
                COALESCE((h->>'scheduledFor')::bigint, 0), COALESCE((h->>'sentAt')::bigint, 0)
         FROM users u, jsonb_array_elements(u.state_json->'history') AS h
         WHERE h->>'id' IS NOT NULL
         ON CONFLICT (id) DO NOTHING",
    ),
    (
        "backfill_registrations_v1",
        "INSERT INTO registration_log (user_id, created_at)
         SELECT id, created_at FROM users
         ON CONFLICT (user_id) DO NOTHING",
    ),
];

fn is_unique_violation(err: &sqlx::Error) -> bool {
    err.as_database_error()
        .is_some_and(|db_err| db_err.is_unique_violation())
}

fn decode_error(err: impl std::error::Error + Send + Sync + 'static) -> sqlx::Error {
    sqlx::Error::Decode(Box::new(err))
}

impl Db {
    /// Connects to PostgreSQL and ensures the schema exists.
    pub async fn connect(url: &str) -> anyhow::Result<Self> {
        Self::from_pool(Self::open_pool(url).await?).await
    }

    /// Opens a connection pool without touching the schema.
    pub async fn open_pool(url: &str) -> anyhow::Result<PgPool> {
        let pool = PgPoolOptions::new()
            .max_connections(16)
            .acquire_timeout(std::time::Duration::from_secs(5))
            .connect(url)
            .await?;
        Ok(pool)
    }

    /// Creates a fresh schema on the server behind `admin_url` and returns a
    /// handle whose connections use it as `search_path`. Intended for tests so
    /// each test gets an isolated database.
    pub async fn connect_isolated(admin_url: &str) -> anyhow::Result<Self> {
        let mut admin = PgConnection::connect(admin_url).await?;
        let schema = format!("test_{}", uuid::Uuid::new_v4().simple());
        sqlx::query(&format!("CREATE SCHEMA \"{schema}\""))
            .execute(&mut admin)
            .await?;
        let _ = admin.close().await;

        let schema_for_hook = schema.clone();
        let pool = PgPoolOptions::new()
            .max_connections(8)
            .acquire_timeout(std::time::Duration::from_secs(5))
            .after_connect(move |conn, _meta| {
                let schema = schema_for_hook.clone();
                Box::pin(async move {
                    sqlx::query(&format!("SET search_path TO \"{schema}\""))
                        .execute(&mut *conn)
                        .await?;
                    Ok(())
                })
            })
            .connect(admin_url)
            .await?;
        Self::from_pool(pool).await
    }

    /// Creates or migrates the schema on an open pool.
    pub async fn from_pool(pool: PgPool) -> anyhow::Result<Self> {
        sqlx::raw_sql(SCHEMA_SQL).execute(&pool).await?;
        for (key, sql) in BACKFILLS {
            let done: Option<String> =
                sqlx::query_scalar("SELECT value_json FROM app_settings WHERE key = $1")
                    .bind(*key)
                    .fetch_optional(&pool)
                    .await?;
            if done.is_none() {
                sqlx::raw_sql(sql).execute(&pool).await?;
                sqlx::query("INSERT INTO app_settings (key, value_json) VALUES ($1, 'done')")
                    .bind(*key)
                    .execute(&pool)
                    .await?;
            }
        }
        Ok(Self {
            pool,
            notices: broadcast::channel(NOTICE_CAPACITY).0,
        })
    }

    /// Subscribes to state and session notices for every user; callers
    /// filter by `user_id`.
    pub fn subscribe_notices(&self) -> broadcast::Receiver<UserNotice> {
        self.notices.subscribe()
    }

    /// Fans a notice out to open streams. Having no subscribers is normal.
    pub(crate) fn notify(&self, user_id: &str, kind: NoticeKind) {
        let _ = self.notices.send(UserNotice {
            user_id: user_id.to_string(),
            kind,
        });
    }

    pub async fn create_user(
        &self,
        id: &str,
        name: &str,
        email: &str,
        password_hash: &str,
        created_at: i64,
        data: &UserState,
    ) -> Result<(), CreateUserError> {
        let state = serde_json::to_value(data).map_err(|e| CreateUserError::Db(decode_error(e)))?;
        let result = sqlx::query(
            "INSERT INTO users (id, name, email, email_lower, password_hash, created_at, state_json)
             VALUES ($1, $2, $3, $4, $5, $6, $7)",
        )
        .bind(id)
        .bind(name)
        .bind(email)
        .bind(email.to_lowercase())
        .bind(password_hash)
        .bind(created_at)
        .bind(state)
        .execute(&self.pool)
        .await;
        match result {
            Ok(_) => {
                sqlx::query(
                    "INSERT INTO registration_log (user_id, created_at) VALUES ($1, $2)
                     ON CONFLICT (user_id) DO NOTHING",
                )
                .bind(id)
                .bind(created_at)
                .execute(&self.pool)
                .await?;
                Ok(())
            }
            Err(e) if is_unique_violation(&e) => Err(CreateUserError::EmailTaken),
            Err(e) => Err(CreateUserError::Db(e)),
        }
    }

    fn parse_user(
        id: String,
        name: String,
        email: String,
        password_hash: String,
        created_at: i64,
        state_json: String,
    ) -> sqlx::Result<UserRow> {
        let data: UserState = serde_json::from_str(&state_json).map_err(decode_error)?;
        Ok(UserRow {
            id,
            name,
            email,
            password_hash,
            created_at,
            data,
        })
    }

    async fn find_user(&self, column: &str, key: &str) -> sqlx::Result<Option<UserRow>> {
        // `column` is only ever one of the two hard-coded identifiers below.
        let sql = format!(
            "SELECT id, name, email, password_hash, created_at, state_json::text
             FROM users WHERE {column} = $1"
        );
        let raw: Option<(String, String, String, String, i64, String)> =
            sqlx::query_as(&sql)
                .bind(key)
                .fetch_optional(&self.pool)
                .await?;
        raw.map(
            |(id, name, email, password_hash, created_at, state)| {
                Self::parse_user(
                    id,
                    name,
                    email,
                    password_hash,
                    created_at,
                    state,
                )
            },
        )
        .transpose()
    }

    pub async fn find_user_by_email(&self, email_lower: &str) -> sqlx::Result<Option<UserRow>> {
        self.find_user("email_lower", email_lower).await
    }

    pub async fn find_user_by_id(&self, user_id: &str) -> sqlx::Result<Option<UserRow>> {
        self.find_user("id", user_id).await
    }

    pub async fn update_profile(
        &self,
        user_id: &str,
        name: &str,
        email: &str,
    ) -> Result<(), CreateUserError> {
        let result = sqlx::query(
            "UPDATE users SET name = $1, email = $2, email_lower = $3 WHERE id = $4",
        )
        .bind(name)
        .bind(email)
        .bind(email.to_lowercase())
        .bind(user_id)
        .execute(&self.pool)
        .await;
        match result {
            Ok(_) => {
                self.notify(user_id, NoticeKind::State);
                Ok(())
            }
            Err(e) if is_unique_violation(&e) => Err(CreateUserError::EmailTaken),
            Err(e) => Err(CreateUserError::Db(e)),
        }
    }

    pub async fn update_password(&self, user_id: &str, password_hash: &str) -> sqlx::Result<()> {
        sqlx::query("UPDATE users SET password_hash = $1 WHERE id = $2")
            .bind(password_hash)
            .bind(user_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Revokes every session of `user_id` except the one whose token hash is
    /// `keep_token_hash`, so a password change logs out other devices only.
    pub async fn delete_other_sessions(&self, user_id: &str, keep_token_hash: &str) -> sqlx::Result<u64> {
        let result = sqlx::query("DELETE FROM sessions WHERE user_id = $1 AND token_hash <> $2")
            .bind(user_id)
            .bind(keep_token_hash)
            .execute(&self.pool)
            .await?;
        self.notify(user_id, NoticeKind::Session);
        Ok(result.rows_affected())
    }

    /// Deletes the user; sessions and Douyin credentials cascade.
    pub async fn delete_user(&self, user_id: &str) -> sqlx::Result<()> {
        sqlx::query("DELETE FROM users WHERE id = $1")
            .bind(user_id)
            .execute(&self.pool)
            .await?;
        self.notify(user_id, NoticeKind::Session);
        Ok(())
    }

    pub async fn create_session(
        &self,
        token_hash: &str,
        user_id: &str,
        created_at: i64,
        expires_at: i64,
    ) -> sqlx::Result<()> {
        sqlx::query(
            "INSERT INTO sessions (token_hash, user_id, created_at, expires_at)
             VALUES ($1, $2, $3, $4)",
        )
        .bind(token_hash)
        .bind(user_id)
        .bind(created_at)
        .bind(expires_at)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn user_id_for_session(&self, token_hash: &str, now: i64) -> sqlx::Result<Option<String>> {
        let found: Option<(String, i64)> = sqlx::query_as(
            "SELECT user_id, expires_at FROM sessions WHERE token_hash = $1",
        )
        .bind(token_hash)
        .fetch_optional(&self.pool)
        .await?;
        match found {
            Some((user_id, expires_at)) if expires_at > now => Ok(Some(user_id)),
            Some(_) => {
                sqlx::query("DELETE FROM sessions WHERE token_hash = $1")
                    .bind(token_hash)
                    .execute(&self.pool)
                    .await?;
                Ok(None)
            }
            None => Ok(None),
        }
    }

    pub async fn delete_session(&self, token_hash: &str) -> sqlx::Result<()> {
        let user_id: Option<String> =
            sqlx::query_scalar("DELETE FROM sessions WHERE token_hash = $1 RETURNING user_id")
                .bind(token_hash)
                .fetch_optional(&self.pool)
                .await?;
        if let Some(user_id) = user_id {
            self.notify(&user_id, NoticeKind::Session);
        }
        Ok(())
    }

    pub async fn purge_expired_sessions(&self, now: i64) -> sqlx::Result<u64> {
        let result = sqlx::query("DELETE FROM sessions WHERE expires_at <= $1")
            .bind(now)
            .execute(&self.pool)
            .await?;
        Ok(result.rows_affected())
    }

    pub async fn load_state(&self, user_id: &str) -> sqlx::Result<Option<UserState>> {
        let raw: Option<String> =
            sqlx::query_scalar("SELECT state_json::text FROM users WHERE id = $1")
                .bind(user_id)
                .fetch_optional(&self.pool)
                .await?;
        match raw {
            Some(text) => {
                let data = serde_json::from_str(&text).map_err(decode_error)?;
                Ok(Some(data))
            }
            None => Ok(None),
        }
    }

    /// Atomically load, modify and save a user's state. The row is locked
    /// with `SELECT ... FOR UPDATE` for the duration of the transaction; if the
    /// closure returns an error nothing is written.
    pub async fn mutate_state<T>(
        &self,
        user_id: &str,
        f: impl FnOnce(&mut UserState) -> Result<T, ApiError>,
    ) -> Result<T, ApiError> {
        self.mutate_state_impl(user_id, f).await
    }

    /// Binds a real Douyin account to the user's state in one transaction.
    /// Contacts that are not bound to a real conversation are removed, with
    /// their plans and history.
    pub async fn attach_real_account(
        &self,
        user_id: &str,
        account: DouyinAccount,
    ) -> Result<(), ApiError> {
        self.mutate_state_impl(user_id, |ws| {
            ws.prune_unbound_sparks();
            ws.douyin = Some(account);
            Ok(())
        })
        .await
    }

    async fn mutate_state_impl<T>(
        &self,
        user_id: &str,
        f: impl FnOnce(&mut UserState) -> Result<T, ApiError>,
    ) -> Result<T, ApiError> {
        let mut tx: Transaction<'_, Postgres> = self.pool.begin().await?;
        let raw: Option<String> = sqlx::query_scalar(
            "SELECT state_json::text FROM users WHERE id = $1 FOR UPDATE",
        )
        .bind(user_id)
        .fetch_optional(&mut *tx)
        .await?;
        let raw = raw.ok_or_else(|| ApiError::not_found("用户不存在"))?;
        let mut data: UserState = serde_json::from_str(&raw)
            .map_err(|e| ApiError::Internal(anyhow::anyhow!("corrupt state JSON: {e}")))?;
        let before: HashMap<String, Delivery> = data
            .history
            .iter()
            .map(|d| (d.id.clone(), d.clone()))
            .collect();
        let out = f(&mut data)?;
        // Mirror new or changed send records into `deliveries` in the same
        // transaction, so the statistics table can never drift from history.
        for d in &data.history {
            let changed = match before.get(&d.id) {
                None => true,
                Some(prev) => {
                    prev.status != d.status
                        || prev.error != d.error
                        || prev.sent_at != d.sent_at
                        || prev.message != d.message
                }
            };
            if changed {
                sqlx::query(
                    "INSERT INTO deliveries (id, user_id, schedule_id, spark_id, message, status, error, scheduled_for, sent_at)
                     VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
                     ON CONFLICT (id) DO UPDATE SET
                       status = EXCLUDED.status,
                       error = EXCLUDED.error,
                       sent_at = EXCLUDED.sent_at,
                       message = EXCLUDED.message",
                )
                .bind(&d.id)
                .bind(user_id)
                .bind(&d.schedule_id)
                .bind(&d.spark_id)
                .bind(d.message.preview())
                .bind(&d.status)
                .bind(&d.error)
                .bind(d.scheduled_for)
                .bind(d.sent_at)
                .execute(&mut *tx)
                .await?;
            }
        }
        let encoded = serde_json::to_value(&data)
            .map_err(|e| ApiError::Internal(anyhow::anyhow!("encode state: {e}")))?;
        sqlx::query("UPDATE users SET state_json = $1 WHERE id = $2")
            .bind(encoded)
            .bind(user_id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        self.notify(user_id, NoticeKind::State);
        Ok(out)
    }

    /// Snapshot of users that have a Douyin account connected (for the scheduler).
    /// Disabled accounts are skipped so their plans never fire.
    pub async fn connected_states(&self) -> sqlx::Result<Vec<(String, UserState)>> {
        let rows: Vec<(String, String)> =
            sqlx::query_as("SELECT id, state_json::text FROM users WHERE NOT disabled")
                .fetch_all(&self.pool)
                .await?;
        let mut out = Vec::new();
        for (id, text) in rows {
            if let Ok(data) = serde_json::from_str::<UserState>(&text) {
                if data.douyin.is_some() {
                    out.push((id, data));
                }
            }
        }
        Ok(out)
    }

    pub async fn save_douyin_session(
        &self,
        user_id: &str,
        session: &StoredDouyinSession,
        device_json: &str,
        profile: Option<&Value>,
        updated_at: i64,
    ) -> sqlx::Result<()> {
        let cookies_json = serde_json::to_string(session).map_err(decode_error)?;
        let profile_json = profile.map(|p| p.to_string());
        sqlx::query(
            "INSERT INTO douyin_sessions (user_id, cookies_json, device_json, profile_json, updated_at)
             VALUES ($1, $2, $3, $4, $5)
             ON CONFLICT (user_id) DO UPDATE SET
               cookies_json = EXCLUDED.cookies_json,
               device_json = EXCLUDED.device_json,
               profile_json = EXCLUDED.profile_json,
               updated_at = EXCLUDED.updated_at",
        )
        .bind(user_id)
        .bind(cookies_json)
        .bind(device_json)
        .bind(profile_json)
        .bind(updated_at)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn load_douyin_session(&self, user_id: &str) -> sqlx::Result<Option<DouyinSessionRow>> {
        let row: Option<(String, String, String, Option<String>, i64)> = sqlx::query_as(
            "SELECT user_id, cookies_json, device_json, profile_json, updated_at
             FROM douyin_sessions WHERE user_id = $1",
        )
        .bind(user_id)
        .fetch_optional(&self.pool)
        .await?;
        let Some((user_id, cookies_json, device_json, profile_json, updated_at)) = row else {
            return Ok(None);
        };
        let session: StoredDouyinSession =
            serde_json::from_str(&cookies_json).map_err(decode_error)?;
        let profile = profile_json.and_then(|p| serde_json::from_str::<Value>(&p).ok());
        Ok(Some(DouyinSessionRow {
            user_id,
            session,
            device_json,
            profile,
            updated_at,
        }))
    }

    pub async fn delete_douyin_session(&self, user_id: &str) -> sqlx::Result<()> {
        sqlx::query("DELETE FROM douyin_sessions WHERE user_id = $1")
            .bind(user_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }
}
