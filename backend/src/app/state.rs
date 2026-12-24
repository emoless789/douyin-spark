use crate::modules::admin::config::AdminCreds;
use crate::config::Config;
use crate::infrastructure::db::Db;
use crate::modules::douyin::DouyinCtx;
use crate::middleware::ratelimit::RateLimiter;
use std::collections::HashMap;
use std::sync::{Arc, Mutex as StdMutex};
use tokio::sync::{Mutex as AsyncMutex, Semaphore};

#[derive(Clone)]
pub struct AppState {
    pub cfg: Arc<Config>,
    pub db: Db,
    pub douyin: DouyinCtx,
    pub rate: Arc<RateLimiter>,
    /// Bounds concurrent Argon2 hashing so unauthenticated requests cannot
    /// exhaust memory (each hash allocates ~19 MiB).
    pub hash_permits: Arc<Semaphore>,
    /// Admin console login; `None` disables the admin API (503).
    pub admin: Option<Arc<AdminCreds>>,
    send_locks: Arc<StdMutex<HashMap<String, Arc<AsyncMutex<()>>>>>,
    /// Last time each account's friend list was refreshed from Douyin.
    chat_synced_at: Arc<StdMutex<HashMap<String, i64>>>,
}

impl AppState {
    pub fn new(cfg: Config, db: Db) -> Self {
        let cfg = Arc::new(cfg);
        let douyin = DouyinCtx::new(cfg.clone(), db.clone());
        Self {
            cfg,
            db,
            douyin,
            rate: Arc::new(RateLimiter::new()),
            hash_permits: Arc::new(Semaphore::new(4)),
            admin: None,
            send_locks: Arc::new(StdMutex::new(HashMap::new())),
            chat_synced_at: Arc::new(StdMutex::new(HashMap::new())),
        }
    }

    pub fn with_admin(mut self, creds: AdminCreds) -> Self {
        self.admin = Some(Arc::new(creds));
        self
    }

    /// Returns true, and records `now`, when the user's friend list is due for
    /// a refresh that happens at most once per `interval_ms`.
    pub fn claim_chat_sync(&self, user_id: &str, now: i64, interval_ms: i64) -> bool {
        let mut map = self.chat_synced_at.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(last) = map.get(user_id) {
            if now - last < interval_ms {
                return false;
            }
        }
        map.insert(user_id.to_string(), now);
        true
    }

    /// Serializes sends (manual, retry and scheduler) per user so the same
    /// plan can never be delivered twice concurrently.
    pub fn send_lock(&self, user_id: &str) -> Arc<AsyncMutex<()>> {
        let mut map = self.send_locks.lock().unwrap_or_else(|p| p.into_inner());
        if map.len() > 1024 {
            map.retain(|_, lock| Arc::strong_count(lock) > 1);
        }
        map.entry(user_id.to_string())
            .or_insert_with(|| Arc::new(AsyncMutex::new(())))
            .clone()
    }
}
