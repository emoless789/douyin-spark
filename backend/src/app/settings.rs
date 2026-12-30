//! Runtime-tunable parameters edited from the admin console.
//!
//! Stored in `app_settings` (key `runtime_settings`) so changes take effect
//! without restarting the backend. When nothing is stored yet, the scheduler
//! values fall back to `config.yml` and the rest to built-in defaults.

use crate::app::state::AppState;
use crate::common::error::ApiError;
use crate::config::Config;
use serde::{Deserialize, Serialize};

pub const SETTINGS_KEY: &str = "runtime_settings";

/// How often each connected account's friend list (streak, spark status,
/// avatar) is refreshed from Douyin. The chat list is heavy, so keep it slow.
pub const DEFAULT_CHAT_SYNC_INTERVAL_SECS: u64 = 600;
/// Number of chats requested per friend-list sync.
pub const DEFAULT_CHAT_SYNC_LIMIT: u32 = 300;
/// Comment-frame interval on `/api/events` streams (keeps proxies from
/// closing an idle connection).
pub const DEFAULT_SSE_HEARTBEAT_SECS: u64 = 15;
/// How often an open `/api/events` stream re-checks its session.
pub const DEFAULT_SSE_SESSION_CHECK_SECS: u64 = 30;
/// Client-side safety-net poll interval when SSE is unavailable.
pub const DEFAULT_FALLBACK_POLL_SECS: u64 = 60;

/// Inclusive bounds enforced on save; the admin UI mirrors them as input limits.
pub const SCHEDULER_INTERVAL_RANGE: (u64, u64) = (1, 3600);
pub const CHAT_SYNC_INTERVAL_RANGE: (u64, u64) = (10, 86_400);
pub const CHAT_SYNC_LIMIT_RANGE: (u32, u32) = (1, 1000);
pub const SSE_HEARTBEAT_RANGE: (u64, u64) = (5, 300);
pub const SSE_SESSION_CHECK_RANGE: (u64, u64) = (5, 600);
pub const FALLBACK_POLL_RANGE: (u64, u64) = (5, 3600);

/// Playwright browser sign-in timeout bounds (minutes).
pub const PLAYWRIGHT_TIMEOUT_RANGE: (u64, u64) = (1, 60);

/// Every Douyin sign-in method the user-facing connect panel can offer.
/// Protocol methods run entirely in the backend + signer sidecar; `playwright`
/// drives a real local browser and only imports the resulting session cookies
/// (IM sending always uses the protocol path).
pub const LOGIN_METHODS: [&str; 4] = ["qr", "password", "sms", "playwright"];

/// The login methods exposed on the connect panel. The four flags are always
/// serialized so the admin form and the public health payload have one shape.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct LoginMethods {
    pub qr: bool,
    pub password: bool,
    pub sms: bool,
    pub playwright: bool,
}

impl Default for LoginMethods {
    fn default() -> Self {
        Self {
            qr: true,
            password: true,
            sms: true,
            playwright: true,
        }
    }
}

impl LoginMethods {
    pub fn allows(&self, method: &str) -> bool {
        match method {
            "qr" => self.qr,
            "password" => self.password,
            "sms" => self.sms,
            "playwright" => self.playwright,
            _ => false,
        }
    }

    /// Names of the enabled methods, in connect-panel order.
    pub fn enabled_names(&self) -> Vec<&'static str> {
        LOGIN_METHODS
            .iter()
            .copied()
            .filter(|method| self.allows(method))
            .collect()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct RuntimeSettings {
    /// Master switch of the background scheduled-send loop.
    pub scheduler_enabled: bool,
    /// How often the scheduler scans for due schedules.
    pub scheduler_interval_secs: u64,
    /// How often friend streaks / spark status are synced from Douyin.
    pub chat_sync_interval_secs: u64,
    /// How many chats each friend sync requests from Douyin.
    pub chat_sync_limit: u32,
    /// SSE keep-alive comment interval.
    pub sse_heartbeat_secs: u64,
    /// SSE session revalidation interval.
    pub sse_session_check_secs: u64,
    /// Fallback poll interval handed to the browser.
    pub fallback_poll_secs: u64,
    /// Which sign-in methods the connect panel offers. Every method is still
    /// enforced server-side; disabling one rejects its login endpoints.
    pub login_methods: LoginMethods,
    /// Playwright browser sign-in defaults, editable from the admin console
    /// and handed to the worker process on every start.
    pub playwright_executable: String,
    pub playwright_headless: bool,
    pub playwright_timeout_minutes: u64,
}

impl Default for RuntimeSettings {
    fn default() -> Self {
        Self {
            scheduler_enabled: true,
            scheduler_interval_secs: 15,
            chat_sync_interval_secs: DEFAULT_CHAT_SYNC_INTERVAL_SECS,
            chat_sync_limit: DEFAULT_CHAT_SYNC_LIMIT,
            sse_heartbeat_secs: DEFAULT_SSE_HEARTBEAT_SECS,
            sse_session_check_secs: DEFAULT_SSE_SESSION_CHECK_SECS,
            fallback_poll_secs: DEFAULT_FALLBACK_POLL_SECS,
            login_methods: LoginMethods::default(),
            playwright_executable: String::new(),
            playwright_headless: false,
            playwright_timeout_minutes: 10,
        }
    }
}

impl RuntimeSettings {
    /// Initial values before anything is saved from the admin console: the
    /// scheduler switch and interval come from `config.yml`, the rest default.
    pub fn from_config(cfg: &Config) -> Self {
        Self {
            scheduler_enabled: cfg.scheduler_enabled,
            scheduler_interval_secs: cfg.scheduler_interval_secs.max(1),
            playwright_executable: cfg.playwright_executable.clone(),
            playwright_headless: cfg.playwright_headless,
            playwright_timeout_minutes: cfg.playwright_timeout_minutes,
            ..Self::default()
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        check_range("调度器轮询间隔", self.scheduler_interval_secs, SCHEDULER_INTERVAL_RANGE)?;
        check_range("好友同步间隔", self.chat_sync_interval_secs, CHAT_SYNC_INTERVAL_RANGE)?;
        check_range(
            "好友同步数量",
            u64::from(self.chat_sync_limit),
            (
                u64::from(CHAT_SYNC_LIMIT_RANGE.0),
                u64::from(CHAT_SYNC_LIMIT_RANGE.1),
            ),
        )?;
        check_range("SSE 心跳间隔", self.sse_heartbeat_secs, SSE_HEARTBEAT_RANGE)?;
        check_range("SSE 会话检查间隔", self.sse_session_check_secs, SSE_SESSION_CHECK_RANGE)?;
        check_range("兜底轮询间隔", self.fallback_poll_secs, FALLBACK_POLL_RANGE)?;
        check_range(
            "浏览器登录超时",
            self.playwright_timeout_minutes,
            PLAYWRIGHT_TIMEOUT_RANGE,
        )?;
        if self.login_methods.enabled_names().is_empty() {
            return Err("至少保留一种登录方式".to_string());
        }
        if self.playwright_executable.chars().count() > 512 {
            return Err("浏览器路径太长".to_string());
        }
        Ok(())
    }
}

fn check_range(label: &str, value: u64, (min, max): (u64, u64)) -> Result<(), String> {
    if value < min || value > max {
        return Err(format!("{label}需在 {min}–{max} 之间"));
    }
    Ok(())
}

/// Loads the stored settings, surfacing database or decode errors.
pub async fn load(state: &AppState) -> Result<RuntimeSettings, ApiError> {
    load_with(&state.db, &state.cfg).await
}

/// Same as [`load`], for callers that only have the database and config.
pub async fn load_with(db: &crate::infrastructure::db::Db, cfg: &Config) -> Result<RuntimeSettings, ApiError> {
    match db.get_setting(SETTINGS_KEY).await? {
        Some(raw) => serde_json::from_str(&raw)
            .map_err(|e| ApiError::Internal(anyhow::anyhow!("corrupt runtime settings: {e}"))),
        None => Ok(RuntimeSettings::from_config(cfg)),
    }
}

/// Like [`load`], but falls back to the startup defaults on any error so the
/// scheduler and SSE streams keep working if the settings row is unreadable.
pub async fn load_or_default(state: &AppState) -> RuntimeSettings {
    load_or_default_with(&state.db, &state.cfg).await
}

pub async fn load_or_default_with(
    db: &crate::infrastructure::db::Db,
    cfg: &Config,
) -> RuntimeSettings {
    match load_with(db, cfg).await {
        Ok(settings) => settings,
        Err(err) => {
            tracing::warn!(error = %err, "failed to load runtime settings; using defaults");
            RuntimeSettings::from_config(cfg)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_pass_validation_and_bounds_are_enforced() {
        assert!(RuntimeSettings::default().validate().is_ok());

        let mut below = RuntimeSettings::default();
        below.scheduler_interval_secs = SCHEDULER_INTERVAL_RANGE.0 - 1;
        assert!(below.validate().is_err());

        let mut above = RuntimeSettings::default();
        above.chat_sync_limit = CHAT_SYNC_LIMIT_RANGE.1 + 1;
        assert!(above.validate().is_err());

        let mut heartbeat = RuntimeSettings::default();
        heartbeat.sse_heartbeat_secs = SSE_HEARTBEAT_RANGE.0 - 1;
        assert!(heartbeat.validate().is_err());

        let mut poll = RuntimeSettings::default();
        poll.fallback_poll_secs = FALLBACK_POLL_RANGE.1 + 1;
        assert!(poll.validate().is_err());

        let mut no_methods = RuntimeSettings::default();
        no_methods.login_methods = LoginMethods {
            qr: false,
            password: false,
            sms: false,
            playwright: false,
        };
        assert!(no_methods.validate().is_err());

        let mut slow = RuntimeSettings::default();
        slow.playwright_timeout_minutes = PLAYWRIGHT_TIMEOUT_RANGE.1 + 1;
        assert!(slow.validate().is_err());
    }

    #[test]
    fn login_method_flags_gate_each_method_and_keep_panel_order() {
        let defaults = LoginMethods::default();
        assert_eq!(defaults.enabled_names(), vec!["qr", "password", "sms", "playwright"]);

        let only_browser = LoginMethods {
            qr: false,
            password: false,
            sms: false,
            playwright: true,
        };
        assert!(only_browser.allows("playwright"));
        assert!(!only_browser.allows("qr"));
        assert!(!only_browser.allows("unknown"));
        assert_eq!(only_browser.enabled_names(), vec!["playwright"]);
    }

    #[test]
    fn older_stored_settings_gain_new_defaults() {
        let legacy = r#"{"schedulerEnabled":false,"schedulerIntervalSecs":20,"chatSyncIntervalSecs":300,"chatSyncLimit":100,"sseHeartbeatSecs":10,"sseSessionCheckSecs":20,"fallbackPollSecs":30}"#;
        let parsed: RuntimeSettings = serde_json::from_str(legacy).unwrap();
        assert_eq!(parsed.scheduler_interval_secs, 20);
        assert_eq!(parsed.login_methods, LoginMethods::default());
        assert!(parsed.playwright_executable.is_empty());
        assert!(!parsed.playwright_headless);
        assert_eq!(parsed.playwright_timeout_minutes, 10);
    }
}
