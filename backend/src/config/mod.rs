use anyhow::{Context, Result, bail};
use serde::Deserialize;
use std::path::{Path, PathBuf};

/// The one configuration file, looked up relative to the working directory
/// (`backend/` when running from there). Configuration is never read from
/// environment variables; every setting lives in this file.
pub const DEFAULT_CONFIG_FILE: &str = "config.yml";

/// Shape of `config.yml`. Every key is optional and falls back to a built-in
/// default. Unknown keys are ignored, so the file also carries the `admin`
/// block (written by the backend) and the settings of the signer and frontend.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct FileConfig {
    pub server: ServerSection,
    pub database: DatabaseSection,
    pub douyin: DouyinSection,
    pub signer: SignerSection,
    pub scheduler: SchedulerSection,
    pub storage: StorageSection,
    pub log: LogSection,
    pub probe: ProbeSection,
    pub playwright: PlaywrightSection,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct ServerSection {
    /// Listen address, e.g. `127.0.0.1:8787`.
    pub bind: Option<String>,
    /// Origins allowed to send credentials (CORS).
    pub cors_origins: Option<Vec<String>>,
    /// Adds the `Secure` flag to the session cookie (for HTTPS deployments).
    pub cookie_secure: Option<bool>,
    /// Login session lifetime in days.
    pub session_ttl_days: Option<i64>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct DatabaseSection {
    /// PostgreSQL connection string, e.g. `postgres://user:pass@host:5432/dbname`. Required.
    pub url: Option<String>,
    /// Server used by the integration tests; each test gets its own schema there.
    pub test_url: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct DouyinSection {
    /// Douyin web origin for JSON / signed requests (profile lookup etc.).
    pub web_base: Option<String>,
    /// Douyin IM API origin (`imapi.douyin.com`); point it at a mock for tests.
    pub imapi_base: Option<String>,
    /// Page access key for the pre-send consistency action report. Empty uses
    /// the built-in key captured from the chat page (rotates with frontend releases).
    pub im_report_access_key: Option<String>,
}

/// Settings of the signing sidecar. `url` is what the backend calls; the other
/// keys are read by the signer process itself (`signature/`, same file).
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct SignerSection {
    /// Base URL the backend uses to reach the signer.
    pub url: Option<String>,
    /// Address the signer listens on.
    pub host: Option<String>,
    /// Port the signer listens on.
    pub port: Option<u16>,
    /// Bearer token. Empty disables auth. The backend sends the same value.
    pub token: Option<String>,
    /// Browser ticket-guard material (JSON). Empty disables it.
    pub guard_key_file: Option<PathBuf>,
    /// User-Agent used for signatures. Empty uses the built-in Chrome UA.
    pub ua: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct SchedulerSection {
    /// Whether the background scheduled-send loop runs.
    pub enabled: Option<bool>,
    /// Polling interval in seconds (minimum 1).
    pub interval_secs: Option<u64>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct StorageSection {
    /// Where the Douyin device identity (`s_v_web_id` / `ttwid`) is persisted.
    pub device_path: Option<PathBuf>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct LogSection {
    /// `tracing` filter directives, e.g. `info,tower_http=warn`.
    pub filter: Option<String>,
    /// `auto` (colors on a terminal), `always` or `never`.
    pub color: Option<String>,
}

/// Debugging switches of the `probe` tool (`src/bin/probe.rs`).
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct ProbeSection {
    /// Path of a saved identity-token JSON to load instead of fetching a new one.
    pub identity_token_file: Option<String>,
    /// Write the prepared identity request and exit.
    pub prepare_identity_only: bool,
    /// Write the prepared send request and exit.
    pub prepare_only: bool,
    /// Dump the send request body and URL to `.probe/`.
    pub dump: bool,
    /// Print what would be sent without sending it.
    pub dry_run: bool,
}

/// Settings of the Playwright login worker (`playwright-worker/`). Every key
/// is optional. `url`, `auto_start`, `command` and `worker_dir` are read by
/// the backend; `host`, `port`, `token`, `profile_dir`, `executable`,
/// `headless` and `timeout_minutes` are read by the worker process itself.
/// The browser options (`executable`, `headless`, `timeout_minutes`) are only
/// initial defaults: an administrator can override them at runtime in the
/// admin console.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct PlaywrightSection {
    /// Base URL the backend uses to reach the login worker.
    pub url: Option<String>,
    /// Address the worker listens on.
    pub host: Option<String>,
    /// Port the worker listens on.
    pub port: Option<u16>,
    /// Bearer token shared between backend and worker. Empty disables auth.
    pub token: Option<String>,
    /// Chromium profile directory used by the worker's persistent context.
    pub profile_dir: Option<PathBuf>,
    /// Start the worker automatically when it is not reachable.
    pub auto_start: Option<bool>,
    /// Executable used to launch the worker (default `node`).
    pub command: Option<String>,
    /// Directory of the worker (`package.json` / `src/main.js`).
    pub worker_dir: Option<PathBuf>,
    /// Default browser executable. Empty auto-detects Chrome / Edge.
    pub executable: Option<String>,
    /// Run the browser headless. Default false: the user signs in by hand.
    pub headless: Option<bool>,
    /// How long one browser sign-in may take, in minutes.
    pub timeout_minutes: Option<u64>,
}

/// Runtime configuration, read once at startup from `config.yml`.
#[derive(Clone, Debug)]
pub struct Config {
    pub bind_addr: String,
    pub database_url: String,
    pub signer_url: String,
    pub signer_token: Option<String>,
    /// Douyin web origin used for JSON/signed requests (profile lookup etc.).
    pub douyin_web_base: String,
    /// Douyin IM API origin (`imapi.douyin.com`); overridable for tests.
    pub douyin_imapi_base: String,
    /// Override for the action-report page access key; `None` uses the sidecar default.
    pub douyin_im_report_access_key: Option<String>,
    pub cors_origins: Vec<String>,
    pub cookie_secure: bool,
    pub device_path: PathBuf,
    pub scheduler_enabled: bool,
    pub scheduler_interval_secs: u64,
    pub session_ttl_secs: i64,
    pub playwright_url: String,
    pub playwright_token: Option<String>,
    pub playwright_auto_start: bool,
    pub playwright_command: String,
    pub playwright_worker_dir: PathBuf,
    pub playwright_executable: String,
    pub playwright_headless: bool,
    pub playwright_timeout_minutes: u64,
}

/// Reads `config.yml` from the working directory. A missing or empty file is
/// not an error (every key has a default), but a file that fails to parse is.
pub fn load_file() -> Result<FileConfig> {
    load_file_at(Path::new(DEFAULT_CONFIG_FILE))
}

pub fn load_file_at(path: &Path) -> Result<FileConfig> {
    if !path.exists() {
        return Ok(FileConfig::default());
    }
    let raw = std::fs::read_to_string(path)
        .with_context(|| format!("failed to read config file {}", path.display()))?;
    if raw.trim().is_empty() {
        return Ok(FileConfig::default());
    }
    serde_yaml_ng::from_str(&raw)
        .with_context(|| format!("failed to parse config file {}", path.display()))
}

/// Database for the integration tests: `database.test_url`, or the local default.
pub fn test_database_url() -> String {
    load_file()
        .expect("read config.yml")
        .database
        .test_url
        .and_then(|url| trimmed(Some(&url)))
        .unwrap_or_else(|| "postgres://postgres:postgres@127.0.0.1:5432/postgres".to_string())
}

fn default_data_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("data")
}

/// Trimmed value, or `None` when missing or blank.
fn trimmed(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_string)
}

fn base_url(value: Option<&str>, default: &str) -> String {
    trimmed(value)
        .unwrap_or_else(|| default.to_string())
        .trim_end_matches('/')
        .to_string()
}

impl Config {
    /// Builds the runtime configuration from a parsed `config.yml`.
    pub fn from_file(file: &FileConfig) -> Result<Self> {
        let Some(database_url) = trimmed(file.database.url.as_deref()) else {
            bail!(
                "database URL is not configured: set `database.url` in {DEFAULT_CONFIG_FILE}"
            )
        };

        let cors_origins = match &file.server.cors_origins {
            Some(list) => list
                .iter()
                .map(|origin| origin.trim().to_string())
                .filter(|origin| !origin.is_empty())
                .collect(),
            None => vec![
                "http://localhost:5173".to_string(),
                "http://127.0.0.1:5173".to_string(),
            ],
        };

        let session_ttl_days = file.server.session_ttl_days.filter(|v| *v > 0).unwrap_or(30);

        Ok(Self {
            bind_addr: trimmed(file.server.bind.as_deref())
                .unwrap_or_else(|| "127.0.0.1:8787".to_string()),
            database_url,
            signer_url: base_url(file.signer.url.as_deref(), "http://127.0.0.1:8790"),
            signer_token: trimmed(file.signer.token.as_deref()),
            douyin_web_base: base_url(file.douyin.web_base.as_deref(), "https://www.douyin.com"),
            douyin_imapi_base: base_url(file.douyin.imapi_base.as_deref(), "https://imapi.douyin.com"),
            douyin_im_report_access_key: trimmed(file.douyin.im_report_access_key.as_deref()),
            cors_origins,
            cookie_secure: file.server.cookie_secure.unwrap_or(false),
            device_path: file
                .storage
                .device_path
                .clone()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or_else(|| default_data_dir().join("device.json")),
            scheduler_enabled: file.scheduler.enabled.unwrap_or(true),
            scheduler_interval_secs: file.scheduler.interval_secs.filter(|v| *v >= 1).unwrap_or(15),
            session_ttl_secs: session_ttl_days * 86_400,
            playwright_url: base_url(file.playwright.url.as_deref(), "http://127.0.0.1:8791"),
            playwright_token: trimmed(file.playwright.token.as_deref()),
            playwright_auto_start: file.playwright.auto_start.unwrap_or(true),
            playwright_command: trimmed(file.playwright.command.as_deref())
                .unwrap_or_else(|| "node".to_string()),
            playwright_worker_dir: file
                .playwright
                .worker_dir
                .clone()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or_else(|| {
                    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                        .join("..")
                        .join("playwright-worker")
                }),
            playwright_executable: trimmed(file.playwright.executable.as_deref())
                .unwrap_or_default(),
            playwright_headless: file.playwright.headless.unwrap_or(false),
            playwright_timeout_minutes: file
                .playwright
                .timeout_minutes
                .filter(|v| (1..=60).contains(v))
                .unwrap_or(10),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(yaml: &str) -> FileConfig {
        serde_yaml_ng::from_str(yaml).unwrap()
    }

    #[test]
    fn parses_database_url_from_yaml() {
        let file = parse("database:\n  url: \"postgres://u:p@db:5432/x\"\nunrelated:\n  key: 1\n");
        assert_eq!(file.database.url.as_deref(), Some("postgres://u:p@db:5432/x"));
    }

    #[test]
    fn empty_file_has_no_database_url() {
        let file = parse("server:\n  bind: \"0.0.0.0:80\"\n");
        assert!(file.database.url.is_none());
    }

    #[test]
    fn missing_file_loads_as_empty() {
        let path = std::env::temp_dir().join("douyin-fire-no-such-config.yml");
        let _ = std::fs::remove_file(&path);
        assert!(load_file_at(&path).unwrap().database.url.is_none());
    }

    #[test]
    fn missing_url_is_an_error() {
        let err = Config::from_file(&FileConfig::default()).unwrap_err();
        assert!(err.to_string().contains("database.url"));
    }

    #[test]
    fn url_is_trimmed_and_defaults_apply() {
        let file = parse("database:\n  url: \"  postgres://from-file  \"\n");
        let cfg = Config::from_file(&file).unwrap();
        assert_eq!(cfg.database_url, "postgres://from-file");
        assert_eq!(cfg.bind_addr, "127.0.0.1:8787");
        assert_eq!(cfg.signer_url, "http://127.0.0.1:8790");
        assert!(cfg.signer_token.is_none());
        assert_eq!(cfg.douyin_web_base, "https://www.douyin.com");
        assert_eq!(cfg.douyin_imapi_base, "https://imapi.douyin.com");
        assert!(cfg.douyin_im_report_access_key.is_none());
        assert!(!cfg.cookie_secure);
        assert_eq!(cfg.scheduler_interval_secs, 15);
        assert_eq!(cfg.session_ttl_secs, 30 * 86_400);
        assert_eq!(cfg.playwright_url, "http://127.0.0.1:8791");
        assert!(cfg.playwright_token.is_none());
        assert!(cfg.playwright_auto_start);
        assert_eq!(cfg.playwright_command, "node");
        assert!(cfg.playwright_worker_dir.ends_with("playwright-worker"));
        assert!(cfg.playwright_executable.is_empty());
        assert!(!cfg.playwright_headless);
        assert_eq!(cfg.playwright_timeout_minutes, 10);
    }

    #[test]
    fn every_section_is_read_from_the_file() {
        let file = parse(
            "server:\n  bind: \"0.0.0.0:9000\"\n  cors_origins: [\"https://a.example\"]\n  cookie_secure: true\n  session_ttl_days: 7\n\
             database:\n  url: \"postgres://x\"\n\
             douyin:\n  web_base: \"https://web.example/\"\n  imapi_base: \"https://im.example\"\n  im_report_access_key: \" page-key \"\n\
             signer:\n  url: \"http://sig:9999/\"\n  token: \" secret \"\n\
             scheduler:\n  enabled: false\n  interval_secs: 30\n\
             storage:\n  device_path: \"/var/spark/device.json\"\n\
             playwright:\n  url: \"http://pw:9001/\"\n  token: \" pw-secret \"\n  auto_start: false\n  command: \"/usr/bin/node\"\n  worker_dir: \"/opt/pw\"\n  executable: \"/usr/bin/chromium\"\n  headless: true\n  timeout_minutes: 5\n",
        );
        let cfg = Config::from_file(&file).unwrap();
        assert_eq!(cfg.bind_addr, "0.0.0.0:9000");
        assert_eq!(cfg.cors_origins, vec!["https://a.example".to_string()]);
        assert!(cfg.cookie_secure);
        assert_eq!(cfg.session_ttl_secs, 7 * 86_400);
        assert_eq!(cfg.douyin_web_base, "https://web.example");
        assert_eq!(cfg.douyin_imapi_base, "https://im.example");
        assert_eq!(cfg.douyin_im_report_access_key.as_deref(), Some("page-key"));
        assert_eq!(cfg.signer_url, "http://sig:9999");
        assert_eq!(cfg.signer_token.as_deref(), Some("secret"));
        assert!(!cfg.scheduler_enabled);
        assert_eq!(cfg.scheduler_interval_secs, 30);
        assert_eq!(cfg.device_path, PathBuf::from("/var/spark/device.json"));
        assert_eq!(cfg.playwright_url, "http://pw:9001");
        assert_eq!(cfg.playwright_token.as_deref(), Some("pw-secret"));
        assert!(!cfg.playwright_auto_start);
        assert_eq!(cfg.playwright_command, "/usr/bin/node");
        assert_eq!(cfg.playwright_worker_dir, PathBuf::from("/opt/pw"));
        assert_eq!(cfg.playwright_executable, "/usr/bin/chromium");
        assert!(cfg.playwright_headless);
        assert_eq!(cfg.playwright_timeout_minutes, 5);
    }
}
