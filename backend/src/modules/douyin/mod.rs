//! Douyin web protocol integration: QR / password login, session persistence
//! and real message sending through the local signature sidecar.
//!
//! Ported from the verified probe in `src/bin/probe.rs`.

pub mod proto;
pub mod playwright_login;
pub mod signer;

use crate::app::settings::{self, RuntimeSettings};
use crate::config::Config;
use crate::infrastructure::db::{Db, DouyinSessionRow, StoredDouyinSession};
use crate::common::error::ApiError;
use crate::domain::models::{DouyinAccount, Spark, SparkMessage};
use crate::common::util::now_ms;
use anyhow::{Context, Result, anyhow, bail};
use base64::Engine;
use reqwest::cookie::{CookieStore, Jar};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use playwright_login::{
    PlaywrightLoginSnapshot, stored_session_from_worker,
};
use signer::{Health, PlaywrightClient, PlaywrightHealth, Signer, WorkerSnapshot};
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;
use tokio::sync::Mutex as AsyncMutex;
use url::Url;

const NEXT: &str = "https://www.douyin.com";
const QR_URL: &str = "https://www.douyin.com/passport/web/get_qrcode/";
const REFERER: &str = "https://www.douyin.com/login_page";
const QR_POLL_INTERVAL_MS: i64 = 2200;
const QR_FLOW_TIMEOUT_MS: i64 = 600_000;
/// Extra time to wait after local expiry before replacing a login QR that
/// upstream still reports as `new`. Covers a scan landing in the last moment.
const QR_ROTATE_GRACE_MS: i64 = 2500;
/// `verify_way` that completes Douyin's 2046 second verification by scanning
/// a fresh QR with the already logged-in (original) device.
const QR_CODE_VERIFY_WAY: &str = "qr_code_verify";
/// The official second-verification page polls `validate_by_qrcode` every 3s.
const VERIFY_QR_POLL_INTERVAL_MS: i64 = 3000;
/// Slower retry cadence while waiting for Douyin to release a verified login.
/// A successful verification is kept until the login is released or the flow
/// ends; it is never discarded on a timer to ask for a fresh challenge.
const VERIFY_RELEASE_POLL_INTERVAL_MS: i64 = 5000;
/// Grace window of the primary SMS-login replay path before it asks for a
/// fresh verification. The QR flow never drops an accepted verification on a
/// timer; its verified state is kept until release or flow end.
const VERIFY_RELEASE_GRACE_MS: i64 = 60_000;
/// Cap of the extra delay added per consecutive `error_code=7` throttle.
const QR_RATE_LIMIT_MAX_DELAY_MS: i64 = 60_000;
/// How long the rate-limit notice stays up after Douyin answers
/// `check_qrconnect` with `error_code=7` ("访问太频繁"). A single healthy poll
/// in between must not make the notice flicker while the limit cools down.
const QR_RATE_LIMIT_HOLD_MS: i64 = 30_000;
/// Extra delay before the next upstream QR poll while rate-limited, added to
/// the normal poll interval. Follows the official page's ~9s retry cadence
/// instead of hammering the throttled endpoint every ~2s.
const QR_RATE_LIMIT_POLL_DELAY_MS: i64 = 8_000;
/// User-facing `description` while `rate_limited` is true. The frontend shows
/// its own localized copy from the `rate_limited` flag; this keeps raw API
/// consumers informed as well.
const QR_RATE_LIMIT_NOTICE: &str =
    "当前登录请求已被限流。请稍后再试！";
/// How long a requested primary-login SMS code may be submitted locally.
/// Douyin's own expiry still decides; this only bounds the in-memory flow.
const SMS_LOGIN_TTL_MS: i64 = 10 * 60_000;
/// Default resend cooldown (seconds) handed to the login form.
const SMS_SEND_RETRY_AFTER_SECS: u64 = 60;
/// How long to wait for a freshly spawned Playwright login worker to answer.
const PLAYWRIGHT_BOOT_TIMEOUT: Duration = Duration::from_secs(15);

pub const DEFAULT_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/138.0.0.0 Safari/537.36";

/// One sticker from Douyin's official interactive sticker panel (the "贴纸"
/// tab in the chat emoji picker, from `im/strategy/config`).
#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct StickerItem {
    /// Stable identifier derived from the sticker's CDN resource path.
    pub id: String,
    pub name: String,
    /// CDN URL of the sticker (the animated asset when available) for display.
    pub url: String,
    pub width: u32,
    pub height: u32,
    pub animated: bool,
    /// Variants to pick from at send time (dice / rock-paper-scissors outcomes).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub variants: Vec<String>,
}

/// One small emoji from Douyin's emoji panel. Small emojis are not rich
/// sticker messages: clients send and render them as text tokens like `[微笑]`.
#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SmallEmoji {
    pub id: String,
    pub name: String,
    pub url: String,
}

const STRATEGY_CONFIG_PATH: &str = "/aweme/v1/web/im/strategy/config";
const EMOJI_LIST_PATH: &str = "/aweme/v1/web/emoji/list/";
const STICKER_CACHE_TTL_MS: i64 = 5 * 60_000;
const EMOJI_CACHE_TTL_MS: i64 = 60 * 60_000;

/// Whether `raw` is a Douyin CDN resource link (image/sticker hosts only).
pub fn is_allowed_sticker_url(raw: &str) -> bool {
    if raw.chars().count() > 2048 {
        return false;
    }
    let Ok(url) = Url::parse(raw) else {
        return false;
    };
    if !matches!(url.scheme(), "https" | "http") {
        return false;
    }
    let Some(host) = url.host_str() else {
        return false;
    };
    let host = host.to_ascii_lowercase();
    let allowed_host = host == "douyinpic.com"
        || host.ends_with(".douyinpic.com")
        || host == "byteimg.com"
        || host.ends_with(".byteimg.com")
        || host == "douyin.com"
        || host.ends_with(".douyin.com");
    allowed_host && url.path().len() > 1
}

fn sticker_id_from_url(url: &str) -> String {
    Url::parse(url)
        .map(|u| u.path().trim_start_matches('/').to_string())
        .unwrap_or_default()
}

/// Parses one entry of `interactive_resource_config.<name>.interactive_resources`.
fn parse_interactive_sticker(raw: &Value) -> Option<StickerItem> {
    let name = raw["display_name"].as_str().unwrap_or("").trim().to_string();
    if name.is_empty() {
        return None;
    }
    let resource_type = raw["resource_type"].as_u64().unwrap_or(0);
    let animate = raw["animate_url"].as_str().filter(|s| !s.is_empty());
    let still = raw["static_url"].as_str().filter(|s| !s.is_empty());
    let url = animate.or(still)?.to_string();
    if !is_allowed_sticker_url(&url) {
        return None;
    }
    let mut variants = Vec::new();
    if resource_type == 5 {
        if let Some(list) = raw["static_url_list"].as_array() {
            for entry in list {
                let candidate = entry["static_url"]
                    .as_str()
                    .or_else(|| entry.as_str())
                    .unwrap_or("");
                if is_allowed_sticker_url(candidate) {
                    variants.push(candidate.to_string());
                }
            }
        }
    }
    let id = sticker_id_from_url(&url);
    if id.is_empty() || id.chars().count() > 200 {
        return None;
    }
    let width = raw["width"].as_u64().unwrap_or(0) as u32;
    let height = raw["height"].as_u64().unwrap_or(0) as u32;
    let (width, height) = if width == 0 || height == 0 {
        (100, 100)
    } else {
        (width, height)
    };
    Some(StickerItem {
        id,
        name,
        url,
        width,
        height,
        animated: animate.is_some(),
        variants,
    })
}

/// Mirrors the web client's decision-tree walk for `interactive_resources`:
/// follow matching nodes (`default`, or `hit_node` with value `"true"`) down to
/// a leaf `config_name`.
fn walk_interactive_tree(node: &Value, out: &mut Option<String>, depth: usize) {
    if depth > 32 {
        return;
    }
    let attr = node["node_attribute"].as_str().unwrap_or("");
    let node_type = node["node_type"].as_str().unwrap_or("");
    let value_true = match &node["node_value"] {
        Value::Bool(b) => *b,
        Value::String(s) => s == "true",
        _ => false,
    };
    let matched = attr == "default" || (node_type == "hit_node" && value_true);
    if !matched {
        return;
    }
    match node["sub_node"].as_array() {
        Some(subs) if !subs.is_empty() => {
            for sub in subs {
                walk_interactive_tree(sub, out, depth + 1);
            }
        }
        _ => {
            if let Some(name) = node["config_name"].as_str().filter(|s| !s.is_empty()) {
                *out = Some(name.to_string());
            }
        }
    }
}

/// Parses the interactive sticker list from a `im/strategy/config` response.
fn parse_interactive_stickers(v: &Value) -> Vec<StickerItem> {
    let tree = &v["decision_trees"]["interactive_resources"];
    let mut config_name = None;
    walk_interactive_tree(&tree["root"], &mut config_name, 0);
    let config_name = config_name
        .filter(|s| !s.is_empty())
        .or_else(|| {
            tree["default_config_name"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        });
    let resources = config_name
        .and_then(|name| v["interactive_resource_config"][name.as_str()]["interactive_resources"].as_array())
        .or_else(|| {
            v["interactive_resource_config"]
                .as_object()
                .and_then(|map| map.values().next())
                .and_then(|cfg| cfg["interactive_resources"].as_array())
        });
    resources
        .map(|list| list.iter().filter_map(parse_interactive_sticker).collect())
        .unwrap_or_default()
}

fn parse_small_emojis(v: &Value) -> Vec<SmallEmoji> {
    let Some(list) = v["emoji_list"].as_array() else {
        return Vec::new();
    };
    list.iter()
        .filter(|e| e["hide"].as_i64().unwrap_or(0) == 0)
        .filter_map(|e| {
            let name = e["display_name"].as_str().unwrap_or("").trim().to_string();
            if name.is_empty() {
                return None;
            }
            let origin = e["origin_uri"].as_str().unwrap_or("");
            let id = origin.trim_end_matches(".png").to_string();
            let url = e["emoji_url"]["url_list"]
                .as_array()
                .and_then(|urls| urls.iter().find_map(Value::as_str))
                .or_else(|| e["emoji_url"]["uri"].as_str())
                .unwrap_or("")
                .to_string();
            if url.is_empty() {
                return None;
            }
            Some(SmallEmoji { id, name, url })
        })
        .collect()
}

#[derive(Debug)]
pub enum DouyinError {
    Unavailable(String),
    Rejected(String),
    Other(anyhow::Error),
}

impl std::fmt::Display for DouyinError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DouyinError::Unavailable(m) => write!(f, "{m}"),
            DouyinError::Rejected(m) => write!(f, "{m}"),
            DouyinError::Other(e) => write!(f, "{e:#}"),
        }
    }
}

impl std::error::Error for DouyinError {}

impl From<anyhow::Error> for DouyinError {
    fn from(value: anyhow::Error) -> Self {
        Self::Other(value)
    }
}

impl From<reqwest::Error> for DouyinError {
    fn from(value: reqwest::Error) -> Self {
        Self::Other(value.into())
    }
}

impl From<serde_json::Error> for DouyinError {
    fn from(value: serde_json::Error) -> Self {
        Self::Other(value.into())
    }
}

impl From<DouyinError> for ApiError {
    fn from(value: DouyinError) -> Self {
        match value {
            DouyinError::Unavailable(m) => ApiError::ServiceUnavailable(m),
            DouyinError::Rejected(m) => ApiError::BadRequest(m),
            DouyinError::Other(e) => ApiError::BadGateway(format!("{e:#}")),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Device {
    pub s_v_web_id: String,
    #[serde(default)]
    pub ttwid: Option<String>,
}

#[derive(Serialize, Clone, Debug)]
pub struct QrVerifyInfo {
    /// `verify_way` values offered by Douyin's 2046 decision.
    pub ways: Vec<String>,
    /// Masked phone number of the SMS way, when one is offered.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sms_mobile: Option<String>,
    /// True when this decision can be completed in-page with an SMS code.
    pub sms_available: bool,
    /// True when this decision offers `qr_code_verify` (scan with the
    /// original, already logged-in device).
    pub qr_available: bool,
    /// State of the original-device QR verification once it has been started.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub qr: Option<QrVerifyCode>,
}

/// Snapshot of the QR shown by the `qr_code_verify` way. The image bytes are
/// served separately from `/douyin/qr/verify/image?serial=...`.
#[derive(Serialize, Clone, Debug)]
pub struct QrVerifyCode {
    /// `new` | `scanned` | `confirmed` | `refused` | `expired` | `error`
    pub status: String,
    pub description: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image_serial: Option<u64>,
}

#[derive(Serialize, Clone, Debug)]
pub struct QrSendCodeResult {
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mobile: Option<String>,
    pub retry_after: u64,
    pub verify_way: String,
    pub message: String,
}

#[derive(Serialize, Clone, Debug)]
pub struct QrValidateResult {
    pub ok: bool,
    pub wrong_code: bool,
    pub message: String,
}

/// Reply of the primary-login SMS send endpoint (`/douyin/sms/send_code`).
#[derive(Serialize, Clone, Debug)]
pub struct SmsSendResult {
    pub ok: bool,
    /// Seconds the form should wait before allowing another send request.
    pub retry_after: u64,
    pub message: String,
}

/// Snapshot of a primary SMS login flow. `status` is `verify` when Douyin
/// answered 2046 and needs second-step verification, `done` once the login
/// completed, otherwise `error` (or `sent` before the code is submitted).
#[derive(Serialize, Clone, Debug)]
pub struct SmsLoginSnapshot {
    pub status: String,
    pub description: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub verify: Option<QrVerifyInfo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account: Option<DouyinAccount>,
}

#[derive(Serialize, Clone, Debug)]
pub struct QrSnapshot {
    pub status: String,
    pub description: String,
    /// True while Douyin is throttling login polling for this flow
    /// (`error_code=7`, "访问太频繁"). Login cannot complete until it clears.
    pub rate_limited: bool,
    /// Unix seconds (Douyin's clock).
    pub expires_at: u64,
    /// Seconds left on this QR image, measured against the server's monotonic
    /// elapsed time since the image was fetched. Clients should count down
    /// from this instead of comparing `expires_at` with their own clock: the
    /// QR only lives ~60s, so a skewed browser clock would otherwise make
    /// every fresh QR look expired on arrival.
    pub expires_in_secs: u64,
    pub qr_serial: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account: Option<DouyinAccount>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub verify: Option<QrVerifyInfo>,
}

/// How long the QR fetched at `fetched_at_ms` stays valid. Douyin's
/// `expire_time` is an absolute Unix timestamp on Douyin's clock; subtracting
/// the local fetch time cancels any constant clock offset on this server.
fn qr_lifetime_ms(expire_time: u64, fetched_at_ms: i64) -> i64 {
    let raw = expire_time as i64 - fetched_at_ms / 1000;
    // Douyin's QR lives ~60s. A missing/garbled `expire_time` (raw <= 0) or a
    // badly skewed server clock (raw > 10 min) falls back to the 60s default.
    if raw <= 0 || raw > 600 {
        60_000
    } else {
        raw * 1000
    }
}

/// Whole seconds left before `fetched_at_ms + lifetime_ms`, rounded up.
fn qr_remaining_secs(fetched_at_ms: i64, lifetime_ms: i64, now_ms: i64) -> u64 {
    let left_ms = fetched_at_ms
        .saturating_add(lifetime_ms)
        .saturating_sub(now_ms)
        .max(0);
    ((left_ms + 999) / 1000) as u64
}

struct QrFlow {
    jar: Arc<Jar>,
    dy: reqwest::Client,
    device: Device,
    token: String,
    expire_time: u64,
    /// Local time when the current QR image was fetched.
    fetched_at_ms: i64,
    /// Validity window of the current QR image (see `qr_lifetime_ms`).
    lifetime_ms: i64,
    status: String,
    description: String,
    last_checked_ms: i64,
    started_at_ms: i64,
    qr_serial: u64,
    cookie_domains: BTreeMap<String, String>,
    account: Option<DouyinAccount>,
    /// Douyin's 2046 second-verification state for this QR flow.
    verify: VerifyState,
    /// When Douyin last answered `check_qrconnect` with `error_code=7`.
    /// `rate_limit_active` turns this into a short hold window.
    rate_limited_at_ms: Option<i64>,
    /// Consecutive `error_code=7` answers; drives the exponential backoff.
    rate_limit_streak: u32,
}

/// Per-flow state shared between send_code and validate_code, captured from
/// the real web login page on 2026-12-26.
#[derive(Clone, Debug)]
struct SmsState {
    biz_trace_id: String,
    ms_token: String,
    verify_way: String,
    /// The 2046 decision this code was sent against; validate_code must reuse
    /// the same verify material even if later polls return updated raw data.
    raw: Value,
    /// Signed request of the same 2046 decision, replayed once the code is
    /// accepted so Douyin releases the login.
    replay: Option<VerifyReplay>,
}

/// Per-flow state of the `qr_code_verify` method: the verification QR shown
/// on the new device, scanned by the original logged-in device.
#[derive(Clone, Debug)]
struct VerifyQrState {
    /// The 2046 decision this QR was created against; later main polls may
    /// return refreshed raw data, so the verification calls must keep using
    /// the same verify material.
    raw: Value,
    /// Signed request of the same 2046 decision, replayed once the QR is
    /// confirmed so Douyin releases the login.
    replay: Option<VerifyReplay>,
    token: String,
    status: String,
    description: String,
    image_mime: &'static str,
    image: Vec<u8>,
    image_serial: u64,
    last_checked_ms: i64,
}

/// The signed request material for Douyin's post-2046 `isResend` retry.
/// `url`/`body` are the wire request that produced the 2046 decision;
/// `biz_params` is the decision's top-level `biz_params` object.
#[derive(Clone, Debug)]
struct VerifyReplay {
    url: String,
    body: String,
    biz_params: Value,
}

/// Per-flow state of Douyin's 2046 second verification, shared by the QR and
/// primary SMS login flows.
#[derive(Clone, Debug, Default)]
struct VerifyState {
    /// Raw `data` object from Douyin's latest 2046 response for this flow.
    data: Option<Value>,
    /// State of an SMS code already sent for this flow.
    sms: Option<SmsState>,
    /// State of an original-device QR verification started for this flow.
    qr: Option<VerifyQrState>,
    /// When the SMS / original-device verification succeeded, while Douyin is
    /// still accounting the result before the post-verification replay of the
    /// original signed login request succeeds.
    passed_at_ms: Option<i64>,
    /// Exact signed login request that produced the active 2046 decision.
    /// Douyin's official retry replays this request (same passport
    /// `sign`/`qs`/nonces) with `biz_params` + `std_verify_way` appended to
    /// the form body once second verification succeeds.
    replay: Option<VerifyReplay>,
    /// `verify_way` that just completed and still needs its replay to release
    /// the login. Set when SMS / original-device verification succeeds.
    replay_way: Option<String>,
}

impl VerifyState {
    fn info(&self) -> Option<QrVerifyInfo> {
        self.data
            .as_ref()
            .and_then(|raw| qr_verify_info(raw, self.qr.as_ref()))
    }
}

/// The signed `check_qrconnect` request actually sent for one poll, kept so a
/// 2046 result can later replay this exact request.
#[derive(Clone, Debug)]
struct SignedQrCheck {
    url: String,
    body: String,
}

struct CheckResult {
    outcome: CheckOutcome,
    captured: Vec<(String, String)>,
    request: SignedQrCheck,
}

impl QrFlow {
    fn is_live(&self, now_ms: i64) -> bool {
        now_ms < self.fetched_at_ms.saturating_add(self.lifetime_ms)
    }

    fn is_rate_limited(&self, now_ms: i64) -> bool {
        rate_limit_active(self.rate_limited_at_ms, now_ms)
    }

    fn expires_in_secs(&self, now_ms: i64) -> u64 {
        qr_remaining_secs(self.fetched_at_ms, self.lifetime_ms, now_ms)
    }

    fn snapshot(&self) -> QrSnapshot {
        let now = now_ms();
        let rate_limited = self.is_rate_limited(now);
        QrSnapshot {
            status: self.status.clone(),
            description: if rate_limited {
                QR_RATE_LIMIT_NOTICE.to_string()
            } else {
                self.description.clone()
            },
            rate_limited,
            expires_at: self.expire_time,
            expires_in_secs: self.expires_in_secs(now),
            qr_serial: self.qr_serial,
            account: self.account.clone(),
            verify: self.verify.info(),
        }
    }
}

#[derive(Clone)]
struct QrHandle {
    flow: Arc<AsyncMutex<QrFlow>>,
    png: Arc<StdMutex<Vec<u8>>>,
}

/// One in-flight primary SMS login (`send_code` → `sms_login`). Douyin binds
/// the issued code to the session that requested it, so both requests must
/// reuse the same cookie jar and device identity.
struct SmsLoginFlow {
    jar: Arc<Jar>,
    dy: reqwest::Client,
    device: Device,
    mobile: String,
    cookie_domains: BTreeMap<String, String>,
    started_at_ms: i64,
    /// `sent` until the code is submitted, then `verify`, `done` or `error`.
    status: String,
    description: String,
    verify: VerifyState,
    /// When Douyin last received the post-verification replay; throttles
    /// retries so frontend status polls don't hammer the passport endpoint.
    last_replay_ms: Option<i64>,
    /// Final account once `status == "done"` (keeps polls idempotent).
    account: Option<DouyinAccount>,
}

impl SmsLoginFlow {
    fn snapshot(&self) -> SmsLoginSnapshot {
        SmsLoginSnapshot {
            status: self.status.clone(),
            description: self.description.clone(),
            verify: if self.status == "verify" {
                self.verify.info()
            } else {
                None
            },
            account: self.account.clone(),
        }
    }
}

#[derive(Clone)]
pub struct DouyinCtx {
    pub cfg: Arc<Config>,
    pub db: Db,
    pub signer: Signer,
    http: reqwest::Client,
    device: Arc<AsyncMutex<Option<Device>>>,
    flows: Arc<StdMutex<HashMap<String, QrHandle>>>,
    sms_logins: Arc<StdMutex<HashMap<String, Arc<AsyncMutex<SmsLoginFlow>>>>>,
    start_locks: Arc<StdMutex<HashMap<String, Arc<AsyncMutex<()>>>>>,
    sticker_cache: Arc<StdMutex<Option<(i64, Vec<StickerItem>)>>>,
    emoji_cache: Arc<StdMutex<Option<(i64, Vec<SmallEmoji>)>>>,
    /// Optional Playwright browser login worker (only for the `playwright`
    /// login method; IM sending never touches it).
    playwright: PlaywrightClient,
    /// Browser session each user started on the shared worker.
    playwright_flows: Arc<StdMutex<HashMap<String, PlaywrightFlow>>>,
    /// Serializes browser-login starts so two users cannot race the worker.
    playwright_start_lock: Arc<AsyncMutex<()>>,
    /// Worker process spawned by this backend (killed on graceful shutdown).
    playwright_child: Arc<StdMutex<Option<std::process::Child>>>,
    /// Guards spawning the worker.
    playwright_spawn_lock: Arc<StdMutex<()>>,
}

/// One user's browser sign-in on the shared Playwright worker.
#[derive(Clone)]
struct PlaywrightFlow {
    /// Worker timestamp (`startedAt`) identifying the session this user owns.
    started_at: i64,
    /// Cached account once the session has been imported; repeated polls stay
    /// idempotent and never re-import the cookies.
    account: Option<DouyinAccount>,
}

struct QrFetch {
    token: String,
    expire_time: u64,
    png: Vec<u8>,
}

#[derive(Debug)]
struct CheckOutcome {
    error_code: i64,
    status: String,
    description: String,
    redirect_url: Option<String>,
    data: Value,
    raw: Value,
}

struct WhoResult {
    nickname: String,
    douyin_id: String,
    avatar: Option<String>,
    profile: Value,
}

struct UserProfile {
    name: String,
    avatar: Option<String>,
}

/// Query string of the web `im/user/info` request. Browser version must match
/// the UA the signer fingerprints into `a_bogus`.
fn profile_query(ua: &str, fp: &str, ms_token: &str) -> String {
    let chrome_version = ua
        .split("Chrome/")
        .nth(1)
        .and_then(|s| s.split('.').next())
        .unwrap_or("138");
    let browser_version = format!("{chrome_version}.0.0.0");
    let mut q = url::form_urlencoded::Serializer::new(String::new());
    for (k, v) in [
        ("device_platform", "webapp"),
        ("aid", "6383"),
        ("channel", "channel_pc_web"),
        ("pc_client_type", "1"),
        ("version_code", "190500"),
        ("version_name", "19.5.0"),
        ("cookie_enabled", "true"),
        ("screen_width", "1920"),
        ("screen_height", "1080"),
        ("browser_language", "zh-CN"),
        ("browser_platform", "Win32"),
        ("browser_name", "Chrome"),
        ("browser_version", browser_version.as_str()),
        ("browser_online", "true"),
        ("engine_name", "Blink"),
        ("engine_version", browser_version.as_str()),
        ("os_name", "Windows"),
        ("os_version", "10"),
        ("cpu_core_num", "8"),
        ("device_memory", "8"),
        ("platform", "PC"),
        ("verifyFp", fp),
        ("fp", fp),
        ("msToken", ms_token),
    ] {
        q.append_pair(k, v);
    }
    q.finish()
}

/// Query string for the signed web `im/strategy/config` request that returns
/// the interactive sticker panel (`scenes=["interactive_resources"]`).
fn interactive_config_query(ua: &str, fp: &str, ms_token: &str) -> String {
    let chrome_version = ua
        .split("Chrome/")
        .nth(1)
        .and_then(|s| s.split('.').next())
        .unwrap_or("138");
    let browser_version = format!("{chrome_version}.0.0.0");
    let mut q = url::form_urlencoded::Serializer::new(String::new());
    for (k, v) in [
        ("device_platform", "webapp"),
        ("aid", "1128"),
        ("app_id", "1128"),
        ("channel", "channel_pc_web"),
        ("pc_client_type", "1"),
        ("version_code", "190500"),
        ("version_name", "19.5.0"),
        ("cookie_enabled", "true"),
        ("screen_width", "1920"),
        ("screen_height", "1080"),
        ("browser_language", "zh-CN"),
        ("browser_platform", "Win32"),
        ("browser_name", "Chrome"),
        ("browser_version", browser_version.as_str()),
        ("browser_online", "true"),
        ("engine_name", "Blink"),
        ("engine_version", browser_version.as_str()),
        ("os_name", "Windows"),
        ("os_version", "10"),
        ("cpu_core_num", "8"),
        ("device_memory", "8"),
        ("platform", "PC"),
        ("verifyFp", fp),
        ("fp", fp),
        ("msToken", ms_token),
        ("scenes", "[\"interactive_resources\"]"),
    ] {
        q.append_pair(k, v);
    }
    q.finish()
}

impl DouyinCtx {
    pub fn new(cfg: Arc<Config>, db: Db) -> Self {
        let signer = Signer::new(&cfg.signer_url, cfg.signer_token.clone());
        let playwright = PlaywrightClient::new(&cfg.playwright_url, cfg.playwright_token.clone());
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(20))
            .build()
            .expect("build douyin HTTP client");
        Self {
            cfg,
            db,
            signer,
            http,
            device: Arc::new(AsyncMutex::new(None)),
            flows: Arc::new(StdMutex::new(HashMap::new())),
            sms_logins: Arc::new(StdMutex::new(HashMap::new())),
            start_locks: Arc::new(StdMutex::new(HashMap::new())),
            sticker_cache: Arc::new(StdMutex::new(None)),
            emoji_cache: Arc::new(StdMutex::new(None)),
            playwright,
            playwright_flows: Arc::new(StdMutex::new(HashMap::new())),
            playwright_start_lock: Arc::new(AsyncMutex::new(())),
            playwright_child: Arc::new(StdMutex::new(None)),
            playwright_spawn_lock: Arc::new(StdMutex::new(())),
        }
    }

    fn map_im_error(err: proto::ImError) -> DouyinError {
        match err {
            proto::ImError::SessionExpired => {
                DouyinError::Rejected("抖音登录已失效，请重新扫码或密码登录".to_string())
            }
            proto::ImError::Rejected(message) => DouyinError::Rejected(message),
            proto::ImError::Transport(err) => DouyinError::Other(err),
        }
    }

    /// The signer's UA is fingerprinted into `a_bogus`; request headers and
    /// envelopes must use the same one. Falls back to the default Chrome UA
    /// when the sidecar is down so read-only IM calls can still be attempted.
    async fn signer_ua(&self) -> String {
        self.signer
            .health()
            .await
            .map(|health| health.ua)
            .unwrap_or_else(|_| DEFAULT_UA.to_string())
    }

    async fn load_real_session(
        &self,
        user_id: &str,
    ) -> std::result::Result<DouyinSessionRow, DouyinError> {
        self.db
            .load_douyin_session(user_id)
            .await
            .map_err(|e| DouyinError::Other(e.into()))?
            .ok_or_else(|| {
                DouyinError::Rejected("抖音登录会话已失效，请重新扫码或密码登录".to_string())
            })
    }

    /// Rebuilds the cookie jar, device identity and HTTP client stored at login.
    fn stored_client(
        &self,
        row: &DouyinSessionRow,
        ua: &str,
    ) -> Result<(Arc<Jar>, Device, reqwest::Client)> {
        let device: Device = serde_json::from_str(&row.device_json).unwrap_or_else(|_| Device {
            s_v_web_id: row
                .session
                .cookies
                .get("s_v_web_id")
                .cloned()
                .unwrap_or_default(),
            ttwid: None,
        });
        self.stored_client_from_parts(&row.session, &device, ua)
    }

    /// Builds the cookie jar, device identity and HTTP client for a stored
    /// session (used by both protocol logins and the Playwright import).
    fn stored_client_from_parts(
        &self,
        session: &StoredDouyinSession,
        device: &Device,
        ua: &str,
    ) -> Result<(Arc<Jar>, Device, reqwest::Client)> {
        let jar = Arc::new(jar_from_stored(session));
        // Session cookies loaded from the login win; the device identity only
        // fills cookies the session does not already carry.
        if jar_cookie(&jar, "s_v_web_id").is_none() && !device.s_v_web_id.is_empty() {
            let _ = seed_cookie_domain(
                &jar,
                "s_v_web_id",
                &device.s_v_web_id,
                Some("www.douyin.com"),
            );
        }
        if jar_cookie(&jar, "ttwid").is_none() {
            if let Some(ttwid) = &device.ttwid {
                let _ = seed_cookie(&jar, "ttwid", ttwid);
            }
        }
        let dy = dy_client(ua, jar.clone())?;
        Ok((jar, device.clone(), dy))
    }

    /// Real Douyin chat/conversation list for the bound account, most recent
    /// first. Direct chats get their display name from `im/user/info`; group
    /// chats carry their own name and avatar.
    pub async fn list_chats(
        &self,
        user_id: &str,
        limit: usize,
    ) -> std::result::Result<Vec<proto::ChatSummary>, DouyinError> {
        let row = self.load_real_session(user_id).await?;
        let ua = self.signer_ua().await;
        let (jar, device, dy) = self.stored_client(&row, &ua)?;
        let mut chats = proto::im_fetch_chats(&dy, &ua, &self.cfg.douyin_imapi_base, limit)
            .await
            .map_err(Self::map_im_error)?;
        self.enrich_chat_profiles(&dy, &jar, &device, &ua, &mut chats)
            .await;
        Ok(chats)
    }

    /// Fetches Douyin's official interactive sticker panel (the "贴纸" tab:
    /// 续火花 / 比心 / 在干嘛 …) from the signed web `im/strategy/config` API.
    pub async fn list_interactive_stickers(
        &self,
        user_id: &str,
    ) -> std::result::Result<Vec<StickerItem>, DouyinError> {
        let row = self.load_real_session(user_id).await?;
        let ua = self.signer_ua().await;
        let (jar, device, dy) = self.stored_client(&row, &ua)?;
        let ms_token = match jar_cookie(&jar, "msToken").filter(|s| !s.is_empty()) {
            Some(token) => token,
            None => self
                .signer
                .ms_token()
                .await
                .map_err(DouyinError::Other)?,
        };
        let fp = jar_cookie(&jar, "s_v_web_id")
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| device.s_v_web_id.clone());
        let cookie = jar_cookie_header(&jar, "https://www.douyin.com/")
            .map(|raw| proto::ordered_cookie_header(&raw));
        let query = interactive_config_query(&ua, &fp, &ms_token);
        let url = format!(
            "{}{STRATEGY_CONFIG_PATH}?{query}",
            self.cfg.douyin_web_base.trim_end_matches('/')
        );
        let mut headers = HashMap::new();
        headers.insert(
            "accept".to_string(),
            "application/json, text/plain, */*".to_string(),
        );
        headers.insert("accept-language".to_string(), "zh-CN".to_string());
        headers.insert("referer".to_string(), "https://www.douyin.com/".to_string());
        let signed = self
            .signer
            .sign_request(&url, "GET", None, &headers, cookie.as_deref())
            .await
            .map_err(|e| DouyinError::Other(e.context("sign strategy/config request")))?;
        let mut req = dy
            .get(&signed.url)
            .header("accept", "application/json, text/plain, */*")
            .header("accept-language", "zh-CN")
            .header("referer", "https://www.douyin.com/");
        if let Some(c) = cookie.as_deref() {
            req = req.header("cookie", c);
        }
        let resp = req.send().await.map_err(|e| {
            DouyinError::Other(anyhow::Error::new(e).context("request im/strategy/config"))
        })?;
        let status = resp.status();
        let bytes = resp
            .bytes()
            .await
            .map_err(|e| DouyinError::Other(e.into()))?;
        if !status.is_success() {
            return Err(DouyinError::Other(anyhow!(
                "im/strategy/config http {status}"
            )));
        }
        let v: Value = serde_json::from_slice(&bytes).map_err(|_| {
            DouyinError::Rejected(
                "抖音表情列表返回异常（可能触发了安全验证），请稍后重试".to_string(),
            )
        })?;
        let code = v["status_code"].as_i64().unwrap_or(0);
        if code == 8 {
            return Err(DouyinError::Rejected(
                "抖音登录已失效，请重新扫码或密码登录".to_string(),
            ));
        }
        if code != 0 {
            let msg = v["status_msg"].as_str().unwrap_or("").trim().to_string();
            return Err(DouyinError::Rejected(if msg.is_empty() {
                format!("获取抖音表情列表失败（status_code={code}）")
            } else {
                format!("获取抖音表情列表失败：{msg}")
            }));
        }
        let items = parse_interactive_stickers(&v);
        let mut cache = self.sticker_cache.lock().unwrap_or_else(|p| p.into_inner());
        *cache = Some((now_ms(), items.clone()));
        Ok(items)
    }

    /// Sticker panel items, cached briefly. Used when resolving a stored
    /// sticker id to a fresh signed CDN link at send time.
    async fn cached_stickers(
        &self,
        user_id: &str,
    ) -> std::result::Result<Vec<StickerItem>, DouyinError> {
        let cached = self
            .sticker_cache
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone();
        if let Some((at, items)) = cached {
            if now_ms() - at < STICKER_CACHE_TTL_MS {
                return Ok(items);
            }
        }
        self.list_interactive_stickers(user_id).await
    }

    /// Douyin's small emoji panel (`/aweme/v1/web/emoji/list/`). These emojis
    /// are sent as text tokens like `[微笑]`, not as rich sticker messages.
    pub async fn list_emojis(&self) -> std::result::Result<Vec<SmallEmoji>, DouyinError> {
        let cached = self
            .emoji_cache
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone();
        if let Some((at, items)) = cached {
            if now_ms() - at < EMOJI_CACHE_TTL_MS {
                return Ok(items);
            }
        }
        let ua = self.signer_ua().await;
        let url = format!(
            "{}{}",
            self.cfg.douyin_web_base.trim_end_matches('/'),
            EMOJI_LIST_PATH
        );
        let resp = self
            .http
            .get(&url)
            .header("user-agent", ua)
            .header("accept", "application/json, text/plain, */*")
            .header("accept-language", "zh-CN")
            .header("referer", "https://www.douyin.com/")
            .send()
            .await
            .map_err(|e| {
                DouyinError::Other(anyhow::Error::new(e).context("request emoji/list"))
            })?;
        let status = resp.status();
        let bytes = resp
            .bytes()
            .await
            .map_err(|e| DouyinError::Other(e.into()))?;
        if !status.is_success() {
            return Err(DouyinError::Other(anyhow!("emoji/list http {status}")));
        }
        let v: Value = serde_json::from_slice(&bytes)
            .map_err(|_| DouyinError::Rejected("抖音小表情列表返回异常".to_string()))?;
        let code = v["status_code"].as_i64().unwrap_or(0);
        if code != 0 {
            return Err(DouyinError::Rejected(format!(
                "获取抖音小表情失败（status_code={code}）"
            )));
        }
        let items = parse_small_emojis(&v);
        let mut cache = self.emoji_cache.lock().unwrap_or_else(|p| p.into_inner());
        *cache = Some((now_ms(), items.clone()));
        Ok(items)
    }

    /// Best-effort display-name/avatar lookup for direct-chat peers (web
    /// `im/user/info`). Failure only leaves the fallback names in place.
    async fn enrich_chat_profiles(
        &self,
        dy: &reqwest::Client,
        jar: &Arc<Jar>,
        device: &Device,
        ua: &str,
        chats: &mut [proto::ChatSummary],
    ) {
        let mut sec_ids: Vec<String> = Vec::new();
        for chat in chats.iter().filter(|c| !c.is_group) {
            if let Some(sec) = &chat.peer_sec_uid {
                if !sec.is_empty() && !sec_ids.contains(sec) {
                    sec_ids.push(sec.clone());
                }
            }
        }
        if sec_ids.is_empty() {
            return;
        }
        match self
            .fetch_user_profiles(dy, jar, device, ua, &sec_ids)
            .await
        {
            Ok(profiles) if !profiles.is_empty() => {
                for chat in chats.iter_mut().filter(|c| !c.is_group) {
                    let Some(sec) = chat.peer_sec_uid.as_deref() else {
                        continue;
                    };
                    let Some(profile) = profiles.get(sec) else {
                        continue;
                    };
                    if !profile.name.is_empty() {
                        chat.name = profile.name.clone();
                    }
                    if chat.avatar.is_none() {
                        chat.avatar = profile.avatar.clone();
                    }
                }
            }
            Ok(_) => {}
            Err(err) => {
                tracing::warn!(error = %err, "douyin user profile lookup failed; using fallback chat names");
            }
        }
    }

    async fn fetch_user_profiles(
        &self,
        dy: &reqwest::Client,
        jar: &Arc<Jar>,
        device: &Device,
        ua: &str,
        sec_uids: &[String],
    ) -> Result<HashMap<String, UserProfile>> {
        let ms_token = match jar_cookie(jar, "msToken").filter(|s| !s.is_empty()) {
            Some(token) => token,
            None => self
                .signer
                .ms_token()
                .await
                .context("get msToken from signer")?,
        };
        let fp = jar_cookie(jar, "s_v_web_id")
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| device.s_v_web_id.clone());
        let cookie = jar_cookie_header(jar, "https://www.douyin.com/")
            .map(|raw| proto::ordered_cookie_header(&raw));

        let mut out = HashMap::new();
        for batch in sec_uids.chunks(40) {
            let list = serde_json::to_string(batch)?;
            let body = {
                let mut form = url::form_urlencoded::Serializer::new(String::new());
                form.append_pair("sec_user_ids", &list);
                form.finish()
            };
            let query = profile_query(ua, &fp, &ms_token);
            let url = format!(
                "{}/aweme/v1/web/im/user/info/?{query}",
                self.cfg.douyin_web_base.trim_end_matches('/')
            );
            let mut headers = HashMap::new();
            headers.insert(
                "accept".to_string(),
                "application/json, text/plain, */*".to_string(),
            );
            headers.insert("accept-language".to_string(), "zh-CN".to_string());
            headers.insert(
                "content-type".to_string(),
                "application/x-www-form-urlencoded; charset=UTF-8".to_string(),
            );
            headers.insert("origin".to_string(), "https://www.douyin.com".to_string());
            headers.insert(
                "referer".to_string(),
                "https://www.douyin.com/".to_string(),
            );
            let signed = self
                .signer
                .sign_request(&url, "POST", Some(&body), &headers, cookie.as_deref())
                .await
                .context("sign im/user/info request")?;
            let mut req = dy
                .post(&signed.url)
                .header("accept", "application/json, text/plain, */*")
                .header("accept-language", "zh-CN")
                .header(
                    "content-type",
                    "application/x-www-form-urlencoded; charset=UTF-8",
                )
                .header("origin", "https://www.douyin.com")
                .header("referer", "https://www.douyin.com/");
            if let Some(c) = cookie.as_deref() {
                req = req.header("cookie", c);
            }
            let resp = req.body(body).send().await.context("request im/user/info")?;
            let status = resp.status();
            let bytes = resp.bytes().await?;
            if !status.is_success() {
                anyhow::bail!("im/user/info http {status}");
            }
            let text = String::from_utf8_lossy(&bytes);
            let v: Value = serde_json::from_slice(&bytes)
                .with_context(|| format!("im/user/info non-json: {}", utf8_head(&text, 200)))?;
            let code = v["status_code"].as_i64().unwrap_or(0);
            if code != 0 {
                anyhow::bail!("im/user/info status_code={code}");
            }
            let Some(items) = v["data"].as_array() else {
                continue;
            };
            for item in items {
                let sec = item["sec_uid"].as_str().unwrap_or("").trim().to_string();
                if sec.is_empty() {
                    continue;
                }
                let nickname = item["nickname"].as_str().unwrap_or("").trim().to_string();
                let remark = item["remark_name"]
                    .as_str()
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let name = if remark.is_empty() { nickname } else { remark };
                let avatar = item["avatar_thumb"]["url_list"]
                    .as_array()
                    .and_then(|list| list.iter().find_map(|u| u.as_str()))
                    .map(str::to_string);
                out.insert(sec, UserProfile { name, avatar });
            }
        }
        Ok(out)
    }

    pub async fn signer_health(&self) -> Result<Health> {
        self.signer.health().await
    }

    fn start_lock(&self, user_id: &str) -> Arc<AsyncMutex<()>> {
        let mut map = self.start_locks.lock().unwrap_or_else(|p| p.into_inner());
        if map.len() > 1024 {
            map.retain(|_, lock| Arc::strong_count(lock) > 1);
        }
        map.entry(user_id.to_string())
            .or_insert_with(|| Arc::new(AsyncMutex::new(())))
            .clone()
    }

    fn is_current_flow(&self, user_id: &str, expected: &Arc<AsyncMutex<QrFlow>>) -> bool {
        let map = self.flows.lock().unwrap_or_else(|p| p.into_inner());
        map.get(user_id)
            .is_some_and(|handle| Arc::ptr_eq(&handle.flow, expected))
    }

    /// Returns the snapshot of an in-progress QR flow (so repeated starts are
    /// idempotent, e.g. React StrictMode double effects or a second tab).
    async fn active_qr_snapshot(&self, user_id: &str) -> Option<QrSnapshot> {
        let handle = {
            let map = self.flows.lock().unwrap_or_else(|p| p.into_inner());
            map.get(user_id).cloned()
        }?;
        let flow = handle.flow.lock().await;
        let now_ms_value = now_ms();
        let active = qr_flow_is_active(
            &flow.status,
            flow.is_live(now_ms_value),
            now_ms_value - flow.started_at_ms,
        );
        active.then(|| flow.snapshot())
    }

    async fn ensure_device(&self) -> Result<Device> {
        let mut guard = self.device.lock().await;
        if let Some(device) = guard.as_ref() {
            return Ok(device.clone());
        }
        let path = &self.cfg.device_path;
        let mut device = std::fs::read(path)
            .ok()
            .and_then(|raw| serde_json::from_slice::<Device>(&raw).ok())
            .filter(|d| d.s_v_web_id.starts_with("verify_"))
            .unwrap_or(Device {
                s_v_web_id: String::new(),
                ttwid: None,
            });
        if device.s_v_web_id.is_empty() {
            device.s_v_web_id = self.signer.new_s_v_web_id().await?;
        }
        if device.ttwid.is_none() {
            device.ttwid = fetch_ttwid(&self.http).await.ok();
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).ok();
        }
        if let Ok(encoded) = serde_json::to_vec_pretty(&device) {
            let _ = std::fs::write(path, encoded);
        }
        tracing::info!(has_ttwid = device.ttwid.is_some(), "douyin device identity ready");
        *guard = Some(device.clone());
        Ok(device)
    }

    async fn new_login_jar(&self, device: &Device) -> (Arc<Jar>, BTreeMap<String, String>) {
        let jar = Arc::new(Jar::default());
        let mut domains: BTreeMap<String, String> = BTreeMap::new();
        if seed_cookie_domain(&jar, "s_v_web_id", &device.s_v_web_id, Some("www.douyin.com"))
            .is_ok()
        {
            domains.insert("s_v_web_id".into(), "www.douyin.com".into());
        }
        if let Some(ttwid) = &device.ttwid {
            if seed_cookie(&jar, "ttwid", ttwid).is_ok() {
                domains.insert("ttwid".into(), "douyin.com".into());
            }
        }
        if let Ok(tg) = self.signer.ticket_guard_cookies().await {
            for (k, v) in &tg.cookies {
                if k == "bd_ticket_guard_client_data" {
                    continue;
                }
                if seed_cookie(&jar, k, v).is_ok() {
                    domains.insert(k.clone(), "douyin.com".into());
                }
            }
        }
        (jar, domains)
    }

    /// Starts (or replaces) the QR login flow for a user. If an unexpired
    /// flow is already active it is returned unchanged.
    pub async fn start_qr(&self, user_id: &str) -> Result<QrSnapshot, DouyinError> {
        let start_lock = self.start_lock(user_id);
        let _start_guard = start_lock.lock().await;
        if let Some(snapshot) = self.active_qr_snapshot(user_id).await {
            return Ok(snapshot);
        }
        let health = self
            .signer
            .health()
            .await
            .map_err(|e| DouyinError::Unavailable(format!("抖音签名服务不可用：{e}")))?;
        let device = self.ensure_device().await?;
        let (jar, mut domains) = self.new_login_jar(&device).await;
        let dy = dy_client(&health.ua, jar.clone())?;
        let (qr, captured) = fetch_qrcode(&dy).await?;
        merge_cookie_domains(&mut domains, captured);

        let now = now_ms();
        let serial = now as u64;
        let flow = QrFlow {
            jar,
            dy,
            device,
            token: qr.token,
            expire_time: qr.expire_time,
            fetched_at_ms: now,
            lifetime_ms: qr_lifetime_ms(qr.expire_time, now),
            status: "new".to_string(),
            description: String::new(),
            last_checked_ms: now,
            started_at_ms: now,
            qr_serial: serial,
            cookie_domains: domains,
            account: None,
            verify: VerifyState::default(),
            rate_limited_at_ms: None,
            rate_limit_streak: 0,
        };
        let snapshot = flow.snapshot();
        let handle = QrHandle {
            flow: Arc::new(AsyncMutex::new(flow)),
            png: Arc::new(StdMutex::new(qr.png)),
        };
        {
            let mut map = self.flows.lock().unwrap_or_else(|p| p.into_inner());
            map.insert(user_id.to_string(), handle);
        }
        Ok(snapshot)
    }

    /// Polls Douyin for the current QR flow; throttled to one upstream request
    /// per ~2.2s no matter how often the browser polls.
    pub async fn poll_qr(&self, user_id: &str) -> Result<Option<QrSnapshot>, DouyinError> {
        let handle = {
            let map = self.flows.lock().unwrap_or_else(|p| p.into_inner());
            map.get(user_id).cloned()
        };
        let Some(handle) = handle else {
            return Ok(None);
        };
        let flow_arc = handle.flow.clone();
        let png_slot = handle.png.clone();
        let mut flow = flow_arc.lock().await;
        let now = now_ms();
        if matches!(flow.status.as_str(), "done" | "error" | "timeout") {
            return Ok(Some(flow.snapshot()));
        }
        let poll_interval = if flow.verify.passed_at_ms.is_some() {
            // Douyin applies rate control soon after a scan/verification; poll
            // the post-verification release state at the slower cadence used
            // by working browser-level implementations.
            VERIFY_RELEASE_POLL_INTERVAL_MS
        } else {
            QR_POLL_INTERVAL_MS
        };
        if now - flow.last_checked_ms < poll_interval {
            self.advance_verify_qr(&mut flow).await;
            return Ok(Some(flow.snapshot()));
        }
        if now - flow.started_at_ms > QR_FLOW_TIMEOUT_MS {
            flow.status = "timeout".to_string();
            flow.description = "等待扫码超时".to_string();
            return Ok(Some(flow.snapshot()));
        }
        flow.last_checked_ms = now;

        // Always poll the current token first. Douyin's QR lives ~60s; if the
        // user scans in the final seconds we must see `scanned` on this token
        // instead of rotating it away because our local timer ran out. Only
        // rotate after the upstream confirms the token is still unused.
        let dy = flow.dy.clone();
        let jar = flow.jar.clone();
        let device = flow.device.clone();
        let token = flow.token.clone();
        // Once SMS / original-device verification succeeded, Douyin has
        // recorded it for this session. The login is released by a FRESH
        // signed poll that carries the retry fields of the 2046 decision
        // (`biz_params` + completed `std_verify_way`), not by replaying the
        // original request with its stale nonces.
        let verify_poll = flow.verify.replay_way.clone().map(|way| {
            (
                way,
                flow.verify
                    .replay
                    .as_ref()
                    .map(|r| r.biz_params.clone())
                    .unwrap_or(Value::Null),
            )
        });
        let is_verify_poll = verify_poll.is_some();
        let result = match verify_poll {
            Some((way, biz_params)) => {
                check_once_verify(
                    &dy,
                    &self.signer,
                    &jar,
                    &device,
                    &token,
                    &way,
                    &biz_params,
                )
                .await
            }
            None => check_once(&dy, &self.signer, &jar, &device, &token).await,
        };
        match result {
            Ok(CheckResult {
                outcome: out,
                captured,
                request: signed,
            }) => {
                // The flow may have been cancelled or replaced while the
                // upstream request was in flight; never apply stale results.
                if !self.is_current_flow(user_id, &flow_arc) {
                    return Ok(None);
                }
                merge_cookie_domains(&mut flow.cookie_domains, captured);
                if flow.verify.passed_at_ms.is_some() {
                    tracing::info!(
                        error_code = out.error_code,
                        upstream_status = %out.status,
                        via = if is_verify_poll { "verify-poll" } else { "poll" },
                        "post-verification check_qrconnect result"
                    );
                }
                // Consecutive throttles drive an exponential backoff; any
                // other answer means the limit has lifted.
                if out.error_code != 7 && !is_login_throttle_text(&out.description) {
                    flow.rate_limit_streak = 0;
                }
                let grace_elapsed = now
                    >= flow
                        .fetched_at_ms
                        .saturating_add(flow.lifetime_ms)
                        .saturating_add(QR_ROTATE_GRACE_MS);
                if should_rotate_stale_qr(
                    &flow.status,
                    flow.is_live(now),
                    out.error_code,
                    &out.status,
                ) && (out.status != "new" || grace_elapsed)
                {
                    tracing::info!(
                        status = %flow.status,
                        upstream_status = %out.status,
                        error_code = out.error_code,
                        "qr lifetime elapsed and token still unused upstream; rotating"
                    );
                    if let Err(err) = rotate_qr(&mut flow, &png_slot).await {
                        tracing::warn!(error = %err, "qr rotate failed (will retry)");
                        if out.error_code == 0 && out.status == "expired" {
                            flow.status = "expired".to_string();
                            flow.description = if out.description.is_empty() {
                                "二维码已过期".to_string()
                            } else {
                                out.description
                            };
                        }
                    }
                    self.advance_verify_qr(&mut flow).await;
                    return Ok(Some(flow.snapshot()));
                }
                if out.error_code == 0 {
                    match out.status.as_str() {
                        "new" => {
                            if flow.status != "verify" {
                                flow.status = "new".to_string();
                                flow.description = out.description;
                            }
                        }
                        "scanned" => {
                            flow.rate_limited_at_ms = None;
                            // A scanned QR keeps polling the same token: the
                            // phone confirmation session can outlive the
                            // image's 60s display timer. Only upstream may
                            // end it (expired/refused/confirmed).
                            if flow.status != "verify" {
                                if flow.status != "scanned" {
                                    tracing::info!("qr scanned by phone");
                                }
                                flow.status = "scanned".to_string();
                                flow.description = out.description;
                            }
                        }
                        "verify" => {
                            flow.rate_limited_at_ms = None;
                            // Same gate as error_code 2046, expressed through
                            // `status` by some Douyin responses: the login is
                            // waiting for second-step verification, not failed.
                            let passed = flow.verify.passed_at_ms.is_some();
                            if flow.status != "verify" && !passed {
                                tracing::warn!(
                                    description = %out.description,
                                    "qr login requires secondary verification; keep polling same token"
                                );
                            }
                            if passed {
                                // Keep the accepted verification; only refresh
                                // the decision's biz_params for the retry poll.
                                remember_verify_replay(&mut flow.verify, &signed, &out.data, true);
                            } else {
                                remember_verify_replay(&mut flow.verify, &signed, &out.data, is_verify_poll);
                            }
                            flow.status = "verify".to_string();
                            flow.description = if passed {
                                "身份验证已通过，正在等待抖音放行登录…".to_string()
                            } else if out.description.is_empty() {
                                "请在抖音 App 中完成身份验证，然后回到手机确认登录".to_string()
                            } else {
                                out.description
                            };
                            set_verify_data(&mut flow.verify, &out.data);
                        }
                        "confirmed" => {
                            flow.rate_limited_at_ms = None;
                            tracing::info!("qr login confirmed by phone");
                            flow.status = "confirmed".to_string();
                            flow.description = out.description;
                            let dy_c = flow.dy.clone();
                            let jar_c = flow.jar.clone();
                            let device_c = flow.device.clone();
                            let domains_c = flow.cookie_domains.clone();
                            match self
                                .finish_qr_login(
                                    user_id,
                                    &flow_arc,
                                    &dy_c,
                                    &jar_c,
                                    &device_c,
                                    out.redirect_url.as_deref(),
                                    domains_c,
                                )
                                .await
                            {
                                Ok((account, domains)) => {
                                    flow.cookie_domains = domains;
                                    flow.status = "done".to_string();
                                    flow.description = String::new();
                                    flow.account = Some(account);
                                    flow.verify.replay = None;
                                    flow.verify.replay_way = None;
                                }
                                Err(err) => {
                                    tracing::warn!(error = %err, "qr login finish failed");
                                    flow.status = "error".to_string();
                                    flow.description = format!("完成登录失败：{err}");
                                    flow.verify.replay = None;
                                    flow.verify.replay_way = None;
                                }
                            }
                        }
                        "expired" => {
                            tracing::info!(
                                flow_status = %flow.status,
                                description = %out.description,
                                "qr expired upstream"
                            );
                            // A QR the user already scanned must not silently
                            // jump to a new image while their phone is still
                            // confirming: show that it expired/needs a refresh.
                            if flow.status == "scanned" || flow.status == "verify" {
                                flow.status = "expired".to_string();
                                flow.description = if out.description.is_empty() {
                                    "二维码已过期，请刷新".to_string()
                                } else {
                                    out.description
                                };
                                flow.verify.replay_way = None;
                            } else if let Err(err) = rotate_qr(&mut flow, &png_slot).await {
                                tracing::warn!(error = %err, "qr rotate after expiry failed");
                                flow.status = "expired".to_string();
                                flow.description = if out.description.is_empty() {
                                    "二维码已过期".to_string()
                                } else {
                                    out.description
                                };
                                flow.verify.replay_way = None;
                            }
                        }
                        "refused" => {
                            flow.rate_limited_at_ms = None;
                            flow.status = "error".to_string();
                            flow.verify.replay_way = None;
                            flow.description = if out.description.is_empty() {
                                "抖音拒绝了本次扫码登录，请刷新二维码后重试".to_string()
                            } else {
                                out.description
                            };
                        }
                        other => {
                            flow.rate_limited_at_ms = None;
                            flow.status = "error".to_string();
                            flow.verify.replay_way = None;
                            flow.description = format!("未知的扫码状态：{other}");
                        }
                    }
                } else if out.error_code == 2046 {
                    flow.rate_limited_at_ms = None;
                    // Secondary-verification gate. Keep the same QR token and
                    // the 2046 decision: once the user finishes SMS or
                    // original-device QR verification, Douyin records it for
                    // this session and releases the login on a fresh poll
                    // carrying the decision's `biz_params` + `std_verify_way`
                    // (see the verify_poll branch above). Never drop an
                    // accepted verification on a timer - re-asking for a new
                    // challenge in a loop only burns into the rate limit.
                    let passed = flow.verify.passed_at_ms.is_some();
                    if passed {
                        flow.status = "verify".to_string();
                        flow.description = "身份验证已通过，正在等待抖音放行登录…".to_string();
                        remember_verify_replay(&mut flow.verify, &signed, &out.data, is_verify_poll);
                        set_verify_data(&mut flow.verify, &out.data);
                    } else {
                        remember_verify_replay(&mut flow.verify, &signed, &out.data, is_verify_poll);
                        if flow.status != "verify" {
                            tracing::warn!(
                                error_code = out.error_code,
                                flow_status = %flow.status,
                                description = %out.description,
                                decision_keys = %out.data.as_object().map(|o| o.keys().cloned().collect::<Vec<_>>().join(",")).unwrap_or_default(),
                                "qr login requires secondary verification; keep polling same token"
                            );
                            if let Err(err) = dump_verify_raw(&out.raw) {
                                tracing::warn!(error = %err, "dump raw 2046 response failed");
                            }
                        }
                        flow.status = "verify".to_string();
                        flow.description = if out.description.is_empty() {
                            "请在抖音 App 中完成身份验证，然后回到手机确认登录".to_string()
                        } else {
                            out.description
                        };
                        set_verify_data(&mut flow.verify, &out.data);
                    }
                } else if out.error_code == 2156 {
                    flow.rate_limited_at_ms = None;
                    tracing::warn!(
                        error_code = out.error_code,
                        flow_status = %flow.status,
                        description = %out.description,
                        "check_qrconnect rejected qr token"
                    );
                    // If the phone already scanned this QR, upstream rejecting
                    // the token means the confirm itself was refused (usually
                    // Douyin risk control / extra verification for this
                    // account, or the token expired mid-confirm). Rotating
                    // would make the QR jump under the user and discard the
                    // reason, so surface the rejection instead.
                    if flow.status == "scanned" || flow.status == "verify" {
                        flow.status = "error".to_string();
                        flow.verify.replay_way = None;
                        flow.description = if out.description.is_empty() {
                            format!(
                                "抖音拒绝了本次扫码登录（error_code={}），请刷新二维码后重试",
                                out.error_code
                            )
                        } else {
                            format!(
                                "抖音拒绝了本次扫码登录：{}（error_code={}）",
                                out.description, out.error_code
                            )
                        };
                    } else if let Err(err) = rotate_qr(&mut flow, &png_slot).await {
                        tracing::warn!(error = %err, "qr rotate after stale token failed");
                        flow.status = "expired".to_string();
                        flow.description = if out.description.is_empty() {
                            "二维码已过期，请刷新".to_string()
                        } else {
                            out.description
                        };
                    }
                } else if out.error_code == 7 || is_login_throttle_text(&out.description) {
                    // Douyin is throttling this login ("访问太频繁，请稍后再试"),
                    // commonly after too many sign-in attempts. Tell the user
                    // explicitly that login is blocked for now, and back off so
                    // the limit has time to cool down.
                    let now_check = now_ms();
                    flow.rate_limited_at_ms = Some(now_check);
                    flow.rate_limit_streak = flow.rate_limit_streak.saturating_add(1);
                    tracing::warn!(
                        error_code = out.error_code,
                        flow_status = %flow.status,
                        description = %out.description,
                        "check_qrconnect rate-limited by Douyin; showing notice and backing off"
                    );
                    flow.description = if flow.verify.passed_at_ms.is_some() {
                        // Keep the accepted verification across the wait.
                        "抖音提示访问太频繁，验证结果已保留，正在放慢速度重试…".to_string()
                    } else {
                        QR_RATE_LIMIT_NOTICE.to_string()
                    };
                    flow.last_checked_ms =
                        now_check + rate_limit_backoff_ms(flow.rate_limit_streak);
                } else {
                    flow.rate_limited_at_ms = None;
                    flow.status = "error".to_string();
                    flow.verify.replay_way = None;
                    flow.description = format!(
                        "check_qrconnect error_code={} {}",
                        out.error_code, out.description
                    );
                }
            }
            Err(err) => {
                let message = format!("{err:#}");
                if message.contains("signer") {
                    flow.status = "error".to_string();
                    flow.verify.replay_way = None;
                    flow.description = "抖音签名服务异常，请确认 signature sidecar 已启动".to_string();
                } else {
                    tracing::warn!(error = %err, "qr poll failed (will retry)");
                }
            }
        }
        self.advance_verify_qr(&mut flow).await;
        Ok(Some(flow.snapshot()))
    }

    pub fn qr_image(&self, user_id: &str) -> Option<Vec<u8>> {
        let handle = {
            let map = self.flows.lock().unwrap_or_else(|p| p.into_inner());
            map.get(user_id).cloned()
        }?;
        let png = handle.png.lock().unwrap_or_else(|p| p.into_inner());
        Some(png.clone())
    }

    /// Image bytes of the active original-device verification QR.
    pub async fn qr_verify_image(&self, user_id: &str) -> Option<(&'static str, Vec<u8>)> {
        let handle = {
            let map = self.flows.lock().unwrap_or_else(|p| p.into_inner());
            map.get(user_id).cloned()
        }?;
        let flow = handle.flow.lock().await;
        flow.verify.qr
            .as_ref()
            .map(|vq| (vq.image_mime, vq.image.clone()))
    }

    pub fn cancel_qr(&self, user_id: &str) {
        let mut map = self.flows.lock().unwrap_or_else(|p| p.into_inner());
        map.remove(user_id);
    }

    /// Sends a second-verification SMS code for the active 2046 decision using
    /// the lite MFA form (`type=3737`) replayed from the official page.
    async fn send_second_verify_code(
        &self,
        dy: &reqwest::Client,
        jar: &Arc<Jar>,
        verify: &VerifyState,
    ) -> Result<(SmsState, QrSendCodeResult, Vec<(String, String)>), DouyinError> {
        let raw = verify.data.clone().ok_or_else(|| {
            DouyinError::Rejected("当前登录没有待完成的二次验证信息，请重新发起登录".to_string())
        })?;
        let entries = verify_way_entries(&raw);
        let Some((way, mobile)) = preferred_sms_way(&entries) else {
            return Err(DouyinError::Rejected(
                "本次二次验证没有可用的下行短信验证方式，请改用其他验证方式".to_string(),
            ));
        };
        if json_str(&raw, &["encrypt_uid"]).is_empty() {
            return Err(DouyinError::Rejected(
                "二次验证上下文缺少 encrypt_uid，请重新发起登录".to_string(),
            ));
        }
        let raw_cookie = jar_cookie_header(jar, "https://www.douyin.com/");
        let cookie = raw_cookie
            .as_deref()
            .map(proto::ordered_cookie_header)
            .unwrap_or_default();
        let biz = random_hex(4);
        let ms_token = self
            .signer
            .ms_token()
            .await
            .map_err(|e| DouyinError::Unavailable(format!("获取 msToken 失败：{e}")))?;
        let body = build_sms_body(&raw, &way, true, "");
        let (v, captured) = post_sms_request(
            dy,
            &self.signer,
            jar,
            &cookie,
            "/passport/web/send_code/",
            &biz,
            &ms_token,
            &body,
        )
        .await
        .map_err(|e| DouyinError::Rejected(format!("发送短信验证码失败：{e:#}")))?;
        let ok = v["message"].as_str() == Some("success")
            || v["data"]["error_code"].as_i64() == Some(0);
        if !ok {
            return Err(DouyinError::Rejected(format!(
                "发送短信验证码失败：{}",
                sms_error_text(&v)
            )));
        }
        let mobile_out = v["data"]["mobile"]
            .as_str()
            .map(str::to_string)
            .filter(|s| !s.is_empty())
            .or(mobile);
        let retry_after = v["data"]["retry_time"]
            .as_u64()
            .or_else(|| v["data"]["retry_time"].as_str().and_then(|s| s.parse().ok()))
            .unwrap_or(60)
            .max(1);
        let sms = SmsState {
            biz_trace_id: biz,
            ms_token,
            verify_way: way.clone(),
            raw,
            replay: verify.replay.clone(),
        };
        Ok((
            sms,
            QrSendCodeResult {
                ok: true,
                mobile: mobile_out,
                retry_after,
                verify_way: way,
                message: String::new(),
            },
            captured,
        ))
    }

    /// Submits a second-verification SMS code via the lite MFA endpoint and
    /// reports whether Douyin accepted it.
    async fn validate_second_verify_code(
        &self,
        dy: &reqwest::Client,
        jar: &Arc<Jar>,
        sms: &SmsState,
        code: &str,
    ) -> Result<(QrValidateResult, Vec<(String, String)>), DouyinError> {
        let raw_cookie = jar_cookie_header(jar, "https://www.douyin.com/");
        let cookie = raw_cookie
            .as_deref()
            .map(proto::ordered_cookie_header)
            .unwrap_or_default();
        let body = build_sms_body(&sms.raw, &sms.verify_way, false, code);
        let (v, captured) = post_sms_request(
            dy,
            &self.signer,
            jar,
            &cookie,
            "/passport/web/validate_code/",
            &sms.biz_trace_id,
            &sms.ms_token,
            &body,
        )
        .await
        .map_err(|e| DouyinError::Rejected(format!("提交短信验证码失败：{e:#}")))?;
        let ticket = v["data"]["ticket"]
            .as_str()
            .map(|s| !s.is_empty())
            .unwrap_or(false);
        let ok = ticket
            || v["data"]["error_code"].as_i64() == Some(0)
            || v["message"].as_str() == Some("success");
        if !ok {
            tracing::warn!(response = %v, "validate_code rejected");
            return Ok((
                QrValidateResult {
                    ok: false,
                    wrong_code: v["data"]["error_code"].as_i64() == Some(1202)
                        || v["error_code"].as_i64() == Some(1202),
                    message: sms_error_text(&v),
                },
                captured,
            ));
        }
        Ok((
            QrValidateResult {
                ok: true,
                wrong_code: false,
                message: String::new(),
            },
            captured,
        ))
    }

    /// Creates an original-device verification QR (`qr_code_verify`) for the
    /// active 2046 decision.
    async fn create_second_verify_qr(
        &self,
        dy: &reqwest::Client,
        jar: &Arc<Jar>,
        verify: &VerifyState,
    ) -> Result<(VerifyQrState, Vec<(String, String)>), DouyinError> {
        let raw = verify.data.clone().ok_or_else(|| {
            DouyinError::Rejected("当前登录没有待完成的二次验证信息，请重新发起登录".to_string())
        })?;
        let replay = verify.replay.clone();
        let raw_cookie = jar_cookie_header(jar, "https://www.douyin.com/");
        let cookie = raw_cookie
            .as_deref()
            .map(proto::ordered_cookie_header)
            .unwrap_or_default();
        let biz = random_hex(4);
        let ms_token = self
            .signer
            .ms_token()
            .await
            .map_err(|e| DouyinError::Unavailable(format!("获取 msToken 失败：{e}")))?;
        let body = build_verify_qr_start_body(&raw);
        let (v, captured) = post_sms_request(
            dy,
            &self.signer,
            jar,
            &cookie,
            "/passport/web/get_qrcode/",
            &biz,
            &ms_token,
            &body,
        )
        .await
        .map_err(|e| DouyinError::Rejected(format!("获取验证二维码失败：{e:#}")))?;
        let code = v["data"]["error_code"]
            .as_i64()
            .or_else(|| v["error_code"].as_i64())
            .unwrap_or(0);
        if code != 0 {
            return Err(DouyinError::Rejected(format!(
                "获取验证二维码失败：{}",
                sms_error_text(&v)
            )));
        }
        let d = &v["data"];
        let token = d["token"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                DouyinError::Rejected("获取验证二维码失败：响应缺少 token".to_string())
            })?
            .to_string();
        let qrcode = d["qrcode"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                DouyinError::Rejected("获取验证二维码失败：响应缺少二维码".to_string())
            })?;
        let (mime, bytes) = decode_qr_image(qrcode)
            .map_err(|e| DouyinError::Rejected(format!("解析验证二维码失败：{e:#}")))?;
        let now = now_ms();
        let state = VerifyQrState {
            raw,
            replay,
            token,
            status: "new".to_string(),
            description: String::new(),
            image_mime: mime,
            image: bytes,
            image_serial: now as u64,
            last_checked_ms: now,
        };
        Ok((state, captured))
    }

    /// Advances the active original-device verification QR by one upstream
    /// poll when due. Returns true when confirmation just came in.
    async fn advance_second_verify_qr(
        &self,
        dy: &reqwest::Client,
        jar: &Arc<Jar>,
        verify: &mut VerifyState,
        cookie_domains: &mut BTreeMap<String, String>,
    ) -> bool {
        let now = now_ms();
        let (raw, token) = {
            let Some(vq) = verify.qr.as_ref() else {
                return false;
            };
            if matches!(vq.status.as_str(), "confirmed" | "expired" | "error") {
                return false;
            }
            if now - vq.last_checked_ms < VERIFY_QR_POLL_INTERVAL_MS {
                return false;
            }
            (vq.raw.clone(), vq.token.clone())
        };
        let ms_token = match self.signer.ms_token().await {
            Ok(token) => token,
            Err(err) => {
                tracing::warn!(error = %err, "msToken for verify QR poll failed");
                return false;
            }
        };
        let raw_cookie = jar_cookie_header(jar, "https://www.douyin.com/");
        let cookie = raw_cookie
            .as_deref()
            .map(proto::ordered_cookie_header)
            .unwrap_or_default();
        let biz = random_hex(4);
        let body = build_verify_qr_poll_body(&raw, &token);
        if let Some(vq) = verify.qr.as_mut() {
            vq.last_checked_ms = now;
        }
        let result = post_sms_request(
            dy,
            &self.signer,
            jar,
            &cookie,
            "/passport/mobile/validate_by_qrcode/",
            &biz,
            &ms_token,
            &body,
        )
        .await;
        let (v, captured) = match result {
            Ok(pair) => pair,
            Err(err) => {
                tracing::warn!(error = %err, "validate_by_qrcode failed (will retry)");
                return false;
            }
        };
        let cookie_names = captured
            .iter()
            .map(|(name, _)| name.as_str())
            .collect::<Vec<_>>()
            .join(",");
        merge_cookie_domains(cookie_domains, captured);
        let d = &v["data"];
        let code = d["error_code"]
            .as_i64()
            .or_else(|| v["error_code"].as_i64())
            .unwrap_or(0);
        if code != 0 {
            let desc = sms_error_text(&v);
            if let Some(vq) = verify.qr.as_mut() {
                vq.status = "error".to_string();
                vq.description = format!("验证二维码查询失败：{desc}");
            }
            tracing::warn!(%desc, "validate_by_qrcode rejected");
            return false;
        }
        let raw_status = json_str(d, &["status"]);
        let status = normalize_verify_qr_status(&raw_status);
        let new_token = json_str(d, &["token"]);
        let new_qrcode = json_str(d, &["qrcode"]);
        let description = json_str(d, &["description"]);
        tracing::info!(
            raw_status = %raw_status,
            status = %status,
            has_token = !new_token.is_empty(),
            has_qrcode = !new_qrcode.is_empty(),
            set_cookies = %cookie_names,
            "validate_by_qrcode poll"
        );
        let new_image = if new_qrcode.is_empty() {
            None
        } else {
            decode_qr_image(&new_qrcode).ok()
        };
        if let Some(vq) = verify.qr.as_mut() {
            let known = matches!(
                status,
                "new" | "scanned" | "confirmed" | "refused" | "expired"
            );
            if known {
                vq.status = status.to_string();
                vq.description = description;
            } else {
                vq.status = "error".to_string();
                vq.description = if description.is_empty() {
                    format!("验证二维码返回未知状态：{raw_status}")
                } else {
                    description
                };
            }
            if !new_token.is_empty() {
                vq.token = new_token;
            }
            if let Some((mime, bytes)) = new_image {
                vq.image_mime = mime;
                vq.image = bytes;
                vq.image_serial = now as u64;
            }
        }
        if status == "confirmed" {
            // Douyin's official retry replays the signed request that produced
            // the 2046 decision with `std_verify_way=qr_code_verify` and the
            // decision's `biz_params` merged into the form body.
            let has_ticket = !json_str(d, &["ticket"]).is_empty();
            if let Some(replay) = verify.qr.as_ref().and_then(|vq| vq.replay.clone()) {
                verify.replay = Some(replay);
            }
            verify.passed_at_ms = Some(now_ms());
            verify.replay_way = Some(QR_CODE_VERIFY_WAY.to_string());
            tracing::info!(
                has_ticket,
                "second-verify original-device QR confirmed; replaying the 2046 login request"
            );
            return true;
        }
        false
    }

    /// Sends the SMS code for a QR flow paused at Douyin's 2046 decision.
    /// This replays the request shape captured from the real official web
    /// login page on 2026-12-26 (lite query + a_bogus + mix_mode form body).
    pub async fn send_qr_verify_code(
        &self,
        user_id: &str,
    ) -> Result<QrSendCodeResult, DouyinError> {
        let handle = {
            let map = self.flows.lock().unwrap_or_else(|p| p.into_inner());
            map.get(user_id).cloned()
        };
        let Some(handle) = handle else {
            return Err(DouyinError::Rejected("请先获取二维码".to_string()));
        };
        let flow_arc = handle.flow.clone();
        let mut flow = flow_arc.lock().await;
        if flow.status != "verify" {
            return Err(DouyinError::Rejected(
                "当前扫码流程不需要二次验证，请先扫码".to_string(),
            ));
        }
        let (sms, result, captured) = self
            .send_second_verify_code(&flow.dy, &flow.jar, &flow.verify)
            .await?;
        merge_cookie_domains(&mut flow.cookie_domains, captured);
        flow.verify.sms = Some(sms);
        tracing::info!(
            verify_way = %result.verify_way,
            flow_status = %flow.status,
            "second-verify SMS code sent"
        );
        Ok(result)
    }

    /// Submits the SMS code captured from the user for the active QR flow.
    /// On success Douyin records the verification against the same QR token;
    /// the normal poll loop then receives `confirmed` and finishes the login.
    pub async fn validate_qr_verify_code(
        &self,
        user_id: &str,
        code: &str,
    ) -> Result<QrValidateResult, DouyinError> {
        let handle = {
            let map = self.flows.lock().unwrap_or_else(|p| p.into_inner());
            map.get(user_id).cloned()
        };
        let Some(handle) = handle else {
            return Err(DouyinError::Rejected("请先获取二维码".to_string()));
        };
        let flow_arc = handle.flow.clone();
        let mut flow = flow_arc.lock().await;
        let sms = flow
            .verify
            .sms
            .clone()
            .ok_or_else(|| DouyinError::Rejected("请先点击「发送验证码」".to_string()))?;
        let (result, captured) = self
            .validate_second_verify_code(&flow.dy, &flow.jar, &sms, code)
            .await?;
        merge_cookie_domains(&mut flow.cookie_domains, captured);
        if !result.ok {
            return Ok(result);
        }
        flow.description = "身份验证已通过，正在等待抖音放行登录…".to_string();
        flow.verify.passed_at_ms = Some(now_ms());
        if let Some(replay) = sms.replay.clone() {
            flow.verify.replay = Some(replay);
        }
        flow.verify.replay_way = Some(sms.verify_way.clone());
        flow.last_checked_ms = 0;
        tracing::info!(
            flow_status = %flow.status,
            verify_way = %sms.verify_way,
            "second-verify SMS code accepted; replaying the 2046 check_qrconnect request"
        );
        Ok(result)
    }

    /// Starts (or returns) the `qr_code_verify` QR for the active 2046
    /// second-verification decision. The user scans this QR with the original,
    /// already logged-in Douyin app; the main QR poll keeps running and
    /// finishes the login once Douyin accepts the verification.
    pub async fn start_qr_verify(&self, user_id: &str) -> Result<QrSnapshot, DouyinError> {
        let handle = {
            let map = self.flows.lock().unwrap_or_else(|p| p.into_inner());
            map.get(user_id).cloned()
        };
        let Some(handle) = handle else {
            return Err(DouyinError::Rejected("请先获取二维码".to_string()));
        };
        let flow_arc = handle.flow.clone();
        let mut flow = flow_arc.lock().await;
        if flow.status != "verify" {
            return Err(DouyinError::Rejected(
                "当前扫码流程不需要二次验证，请先扫码".to_string(),
            ));
        }
        if let Some(vq) = flow.verify.qr.as_ref() {
            if matches!(vq.status.as_str(), "new" | "scanned" | "confirmed") {
                return Ok(flow.snapshot());
            }
        }
        let (state, captured) = self
            .create_second_verify_qr(&flow.dy, &flow.jar, &flow.verify)
            .await?;
        merge_cookie_domains(&mut flow.cookie_domains, captured);
        flow.verify.qr = Some(state);
        tracing::info!(flow_status = %flow.status, "second-verify original-device QR created");
        Ok(flow.snapshot())
    }

    /// Advances the active `qr_code_verify` QR by one upstream poll when due.
    /// Called from `poll_qr` so the existing status endpoint drives both the
    /// login QR and the verification QR.
    async fn advance_verify_qr(&self, flow: &mut QrFlow) {
        if flow.status != "verify" {
            return;
        }
        let confirmed = self
            .advance_second_verify_qr(
                &flow.dy,
                &flow.jar,
                &mut flow.verify,
                &mut flow.cookie_domains,
            )
            .await;
        if confirmed {
            flow.last_checked_ms = 0;
            flow.description = "身份验证已通过，正在等待抖音放行登录…".to_string();
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn finish_qr_login(
        &self,
        user_id: &str,
        flow_arc: &Arc<AsyncMutex<QrFlow>>,
        dy: &reqwest::Client,
        jar: &Arc<Jar>,
        device: &Device,
        redirect_url: Option<&str>,
        mut domains: BTreeMap<String, String>,
    ) -> Result<(DouyinAccount, BTreeMap<String, String>)> {
        let Some(redirect_url) = redirect_url else {
            bail!("confirmed but no redirect_url in response");
        };
        let captured = follow_redirect(dy, redirect_url).await?;
        merge_cookie_domains(&mut domains, captured);

        let (who, profile) = match whoami(dy, &self.cfg.douyin_web_base).await {
            Ok(result) => (result, true),
            Err(err) => {
                tracing::warn!(error = %err, "whoami after login failed; using fallback profile");
                (
                    WhoResult {
                        nickname: "抖音账号".to_string(),
                        douyin_id: "已通过扫码授权".to_string(),
                        avatar: None,
                        profile: Value::Null,
                    },
                    false,
                )
            }
        };
        let account = DouyinAccount {
            nickname: who.nickname,
            douyin_id: who.douyin_id,
            method: "qr".to_string(),
            connected_at: now_ms(),
            avatar: who.avatar,
        };
        // The user may have disconnected or replaced the QR while redirects
        // and whoami were in flight; drop the login in that case.
        if !self.is_current_flow(user_id, flow_arc) {
            bail!("登录流程已取消");
        }
        let stored = stored_session_from_jar(jar, &domains);
        let device_json = serde_json::to_string(device)?;
        let profile_value = if profile { Some(&who.profile) } else { None };
        self.db
            .save_douyin_session(user_id, &stored, &device_json, profile_value, now_ms())
            .await
            .context("save douyin session")?;
        if !self.is_current_flow(user_id, flow_arc) {
            let _ = self.db.delete_douyin_session(user_id).await;
            bail!("登录流程已取消");
        }
        self.db
            .attach_real_account(user_id, account.clone())
            .await
            .map_err(|e| anyhow!("{e}"))?;
        // Keep the completed flow in the map so repeated status polls stay
        // idempotent and keep returning `done` + the connected account.
        Ok((account, domains))
    }

    /// Posts a passport login form built by the signer with the headers the
    /// web account SDK attaches (browser referer, guard headers, CSRF token).
    async fn post_passport_form(
        &self,
        dy: &reqwest::Client,
        jar: &Jar,
        req: &signer::PasswordLoginReply,
    ) -> Result<reqwest::Response> {
        let mut builder = dy
            .post(&req.url)
            .header("accept", "application/json, text/javascript")
            .header("content-type", "application/x-www-form-urlencoded")
            .header("referer", "https://www.douyin.com/");
        for (k, v) in &req.headers {
            builder = builder.header(k.as_str(), v.as_str());
        }
        if let Some(csrf) = jar_cookie(jar, "passport_csrf_token") {
            builder = builder.header("x-tt-passport-csrf-token", csrf);
        }
        builder
            .body(req.body.clone())
            .send()
            .await
            .context("request passport login")
    }

    /// Drops the SMS login flow for `user_id` if it is still `expected`.
    fn clear_sms_flow(&self, user_id: &str, expected: &Arc<AsyncMutex<SmsLoginFlow>>) {
        let mut map = self.sms_logins.lock().unwrap_or_else(|p| p.into_inner());
        if map
            .get(user_id)
            .is_some_and(|current| Arc::ptr_eq(current, expected))
        {
            map.remove(user_id);
        }
    }

    /// Sends a primary-login SMS code to `mobile` (Douyin web `send_code`,
    /// `type=24`) and remembers the cookie session that `sms_login` must reuse.
    pub async fn send_login_sms_code(
        &self,
        user_id: &str,
        mobile: &str,
    ) -> std::result::Result<SmsSendResult, DouyinError> {
        let health = self
            .signer
            .health()
            .await
            .map_err(|e| DouyinError::Unavailable(format!("抖音签名服务不可用：{e}")))?;
        let device = self.ensure_device().await?;
        let (jar, mut domains) = self.new_login_jar(&device).await;
        let dy = dy_client(&health.ua, jar.clone())?;
        let raw_cookie = jar_cookie_header(&jar, "https://www.douyin.com/");
        let cookie = raw_cookie.as_deref().map(proto::ordered_cookie_header);
        let req = self
            .signer
            .send_sms_code(mobile, &device.s_v_web_id, cookie.as_deref())
            .await
            .map_err(|e| DouyinError::Unavailable(format!("签名服务调用失败：{e}")))?;
        let resp = self.post_passport_form(&dy, &jar, &req).await?;
        let captured = response_cookie_meta(&resp, "www.douyin.com");
        merge_cookie_domains(&mut domains, captured);
        let status = resp.status();
        let text = resp.text().await?;
        let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        let reply_code = passport_reply_code(&v);
        if reply_code != 0 {
            let description = passport_reply_description(&v);
            if reply_code == 7 || is_login_throttle_text(&description) {
                return Err(DouyinError::Rejected(format!(
                    "登录尝试次数过多，当前已被抖音限流，暂时无法获取验证码：{description}（error_code={reply_code}）"
                )));
            }
            let detail = if description.is_empty() {
                format!("error_code={reply_code}，http {status}")
            } else {
                format!("{description}（error_code={reply_code}，http {status}）")
            };
            return Err(DouyinError::Rejected(format!("发送验证码失败：{detail}")));
        }
        let flow = SmsLoginFlow {
            jar,
            dy,
            device,
            mobile: mobile.to_string(),
            cookie_domains: domains,
            started_at_ms: now_ms(),
            status: "sent".to_string(),
            description: String::new(),
            verify: VerifyState::default(),
            last_replay_ms: None,
            account: None,
        };
        let mut map = self.sms_logins.lock().unwrap_or_else(|p| p.into_inner());
        if map.len() > 1024 {
            // Keep flows that are mid-request; the rest are stale leftovers.
            map.retain(|_, flow| flow.try_lock().is_err());
        }
        map.insert(user_id.to_string(), Arc::new(AsyncMutex::new(flow)));
        tracing::info!(user_id = %user_id, "primary-login SMS code sent");
        Ok(SmsSendResult {
            ok: true,
            retry_after: passport_reply_retry_after(&v)
                .unwrap_or(SMS_SEND_RETRY_AFTER_SECS),
            message: "验证码已发送".to_string(),
        })
    }

    /// Submits the SMS code for a primary login started by
    /// `send_login_sms_code`. A successful login is persisted and attached to
    /// the platform user with login method `sms`. If Douyin answers `2046`
    /// (second-step verification required) the flow stays alive and the
    /// returned snapshot carries the verification options instead.
    pub async fn sms_login(
        &self,
        user_id: &str,
        mobile: &str,
        code: &str,
    ) -> std::result::Result<SmsLoginSnapshot, DouyinError> {
        let Some(flow_arc) = self
            .sms_logins
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(user_id)
            .cloned()
        else {
            return Err(DouyinError::Rejected("请先获取短信验证码".to_string()));
        };
        let mut flow = flow_arc.lock().await;
        if flow.mobile != mobile {
            return Err(DouyinError::Rejected(
                "手机号与已发送验证码的不一致，请重新获取".to_string(),
            ));
        }
        if now_ms().saturating_sub(flow.started_at_ms) > SMS_LOGIN_TTL_MS {
            drop(flow);
            self.clear_sms_flow(user_id, &flow_arc);
            return Err(DouyinError::Rejected(
                "验证码已过期，请重新发送".to_string(),
            ));
        }
        let raw_cookie = jar_cookie_header(&flow.jar, "https://www.douyin.com/");
        let cookie = raw_cookie.as_deref().map(proto::ordered_cookie_header);
        let req = self
            .signer
            .sms_login(mobile, code, &flow.device.s_v_web_id, cookie.as_deref())
            .await
            .map_err(|e| DouyinError::Unavailable(format!("签名服务调用失败：{e}")))?;
        let signed = SignedQrCheck {
            url: req.url.clone(),
            body: req.body.clone(),
        };
        let resp = self.post_passport_form(&flow.dy, &flow.jar, &req).await?;
        let captured = response_cookie_meta(&resp, "www.douyin.com");
        merge_cookie_domains(&mut flow.cookie_domains, captured);
        let status = resp.status();
        let text = resp.text().await?;
        let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        let reply_code = passport_reply_code(&v);
        if reply_code == 2046 {
            let description = passport_reply_description(&v);
            let decision = passport_reply_data(&v).clone();
            tracing::warn!(
                error_code = reply_code,
                description = %description,
                decision_keys = %decision
                    .as_object()
                    .map(|o| o.keys().cloned().collect::<Vec<_>>().join(","))
                    .unwrap_or_default(),
                "primary SMS login requires secondary verification; keeping the signed request for replay"
            );
            flow.status = "verify".to_string();
            flow.description = if description.is_empty() {
                "为保障账号安全，请在抖音 App 中完成验证后再登录".to_string()
            } else {
                description
            };
            flow.verify = VerifyState {
                data: if decision.is_object() {
                    Some(decision.clone())
                } else {
                    None
                },
                replay: Some(VerifyReplay {
                    url: signed.url.clone(),
                    body: signed.body.clone(),
                    biz_params: decision
                        .get("biz_params")
                        .filter(|v| v.is_object())
                        .cloned()
                        .unwrap_or(Value::Null),
                }),
                ..VerifyState::default()
            };
            flow.last_replay_ms = None;
            flow.account = None;
            return Ok(flow.snapshot());
        }
        if reply_code != 0 {
            let description = passport_reply_description(&v);
            if reply_code == 7 || is_login_throttle_text(&description) {
                return Err(DouyinError::Rejected(format!(
                    "登录尝试次数过多，当前已被抖音限流，暂时无法登录：{description}（error_code={reply_code}）"
                )));
            }
            let detail = if description.is_empty() {
                format!("error_code={reply_code}，http {status}")
            } else {
                format!("{description}（error_code={reply_code}，http {status}）")
            };
            return Err(DouyinError::Rejected(format!("抖音登录失败：{detail}")));
        }
        let redirect = passport_reply_data(&v)["redirect_url"]
            .as_str()
            .or_else(|| v["redirect_url"].as_str())
            .map(str::to_string);
        let account = self
            .finish_sms_login(user_id, &mut flow, redirect.as_deref())
            .await?;
        drop(flow);
        self.clear_sms_flow(user_id, &flow_arc);
        self.cancel_qr(user_id);
        tracing::info!(user_id = %user_id, "primary-login SMS verified");
        Ok(SmsLoginSnapshot {
            status: "done".to_string(),
            description: String::new(),
            verify: None,
            account: Some(account),
        })
    }

    /// Completes a primary SMS login once Douyin issued the login cookies:
    /// follows the redirect target, resolves the profile and persists/attaches
    /// the session. Shared by the direct success path and the post-2046
    /// replay path.
    async fn finish_sms_login(
        &self,
        user_id: &str,
        flow: &mut SmsLoginFlow,
        redirect: Option<&str>,
    ) -> Result<DouyinAccount> {
        if let Some(url) = redirect {
            let captured = follow_redirect(&flow.dy, url).await?;
            merge_cookie_domains(&mut flow.cookie_domains, captured);
        }
        let (who, profile_ok) = match whoami(&flow.dy, &self.cfg.douyin_web_base).await {
            Ok(result) => (result, true),
            Err(err) => {
                tracing::warn!(error = %err, "whoami after sms login failed");
                (
                    WhoResult {
                        nickname: "抖音账号".to_string(),
                        douyin_id: "抖音用户".to_string(),
                        avatar: None,
                        profile: Value::Null,
                    },
                    false,
                )
            }
        };
        let account = DouyinAccount {
            nickname: who.nickname,
            douyin_id: who.douyin_id,
            method: "sms".to_string(),
            connected_at: now_ms(),
            avatar: who.avatar,
        };
        let stored = stored_session_from_jar(&flow.jar, &flow.cookie_domains);
        let device_json = serde_json::to_string(&flow.device)?;
        let profile_value = if profile_ok { Some(&who.profile) } else { None };
        self.db
            .save_douyin_session(user_id, &stored, &device_json, profile_value, now_ms())
            .await
            .context("save douyin session")?;
        self.db
            .attach_real_account(user_id, account.clone())
            .await
            .map_err(|e| anyhow!("{e}"))?;
        Ok(account)
    }

    /// Polls an in-flight primary SMS login. After a 2046 decision this drives
    /// the same verification steps as the QR flow (secondary SMS code /
    /// original-device QR) and once verification succeeded replays the exact
    /// signed `sms_login` request that produced the 2046, until Douyin
    /// releases the login or the release grace elapses.
    pub async fn poll_sms_login(
        &self,
        user_id: &str,
    ) -> std::result::Result<Option<SmsLoginSnapshot>, DouyinError> {
        let flow_arc = self
            .sms_logins
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(user_id)
            .cloned();
        let Some(flow_arc) = flow_arc else {
            return Ok(None);
        };
        let mut flow_guard = flow_arc.lock().await;
        let flow = &mut *flow_guard;
        if flow.status != "verify" {
            return Ok(Some(flow.snapshot()));
        }
        let dy = flow.dy.clone();
        let jar = flow.jar.clone();
        if self
            .advance_second_verify_qr(&dy, &jar, &mut flow.verify, &mut flow.cookie_domains)
            .await
        {
            flow.last_replay_ms = None;
            flow.description = "身份验证已通过，正在等待抖音放行登录…".to_string();
        }
        let now = now_ms();
        let due = flow
            .last_replay_ms
            .map_or(true, |at| now.saturating_sub(at) >= VERIFY_RELEASE_POLL_INTERVAL_MS);
        if flow.verify.passed_at_ms.is_none() || !due {
            return Ok(Some(flow.snapshot()));
        }
        let (Some(replay), Some(way)) = (
            flow.verify.replay.clone(),
            flow.verify.replay_way.clone(),
        ) else {
            return Ok(Some(flow.snapshot()));
        };
        flow.last_replay_ms = Some(now);
        let signed = SignedQrCheck {
            url: replay.url.clone(),
            body: replay.body.clone(),
        };
        let raw_cookie = jar_cookie_header(&flow.jar, "https://www.douyin.com/");
        let cookie = raw_cookie.as_deref().map(proto::ordered_cookie_header);
        let req = match self
            .signer
            .sms_login_replay(
                &replay.url,
                &replay.body,
                &way,
                &replay.biz_params,
                cookie.as_deref(),
            )
            .await
        {
            Ok(req) => req,
            Err(err) => {
                tracing::warn!(error = %err, "sms_login replay signing failed (will retry)");
                return Ok(Some(flow.snapshot()));
            }
        };
        match self.post_passport_form(&flow.dy, &flow.jar, &req).await {
            Ok(resp) => {
                let captured = response_cookie_meta(&resp, "www.douyin.com");
                merge_cookie_domains(&mut flow.cookie_domains, captured);
                let http_status = resp.status();
                let text = resp.text().await.unwrap_or_default();
                let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
                let code = passport_reply_code(&v);
                tracing::info!(
                    error_code = code,
                    http = %http_status,
                    verify_way = %way,
                    "post-verification sms_login replay result"
                );
                if code == 0 {
                    let redirect = passport_reply_data(&v)["redirect_url"]
                        .as_str()
                        .or_else(|| v["redirect_url"].as_str())
                        .map(str::to_string);
                    match self
                        .finish_sms_login(user_id, &mut *flow, redirect.as_deref())
                        .await
                    {
                        Ok(account) => {
                            flow.status = "done".to_string();
                            flow.description = String::new();
                            flow.account = Some(account);
                            flow.verify = VerifyState::default();
                            self.cancel_qr(user_id);
                            tracing::info!(
                                user_id = %user_id,
                                "primary-login SMS verified after second verification"
                            );
                        }
                        Err(err) => {
                            flow.status = "error".to_string();
                            flow.description = format!("完成登录失败：{err}");
                        }
                    }
                } else if code == 2046 {
                    let description = passport_reply_description(&v);
                    let decision = passport_reply_data(&v).clone();
                    if verify_release_pending(flow.verify.passed_at_ms, now_ms()) {
                        remember_verify_replay(&mut flow.verify, &signed, &decision, true);
                        flow.description = "身份验证已通过，正在等待抖音放行登录…".to_string();
                    } else {
                        tracing::warn!(
                            "second verification was accepted but sms_login was not released within {}ms; requesting fresh verification",
                            VERIFY_RELEASE_GRACE_MS
                        );
                        flow.verify.passed_at_ms = None;
                        flow.verify.qr = None;
                        flow.verify.sms = None;
                        flow.verify.replay_way = None;
                        flow.last_replay_ms = None;
                        remember_verify_replay(&mut flow.verify, &signed, &decision, true);
                        if decision.is_object() {
                            flow.verify.data = Some(decision);
                        }
                        flow.description = if description.is_empty() {
                            "请在抖音 App 中完成身份验证".to_string()
                        } else {
                            description
                        };
                    }
                } else {
                    let description = passport_reply_description(&v);
                    if code == 7 || is_login_throttle_text(&description) {
                        flow.description = format!(
                            "登录尝试次数过多，当前已被抖音限流，请稍后再试：{description}（error_code={code}）"
                        );
                    } else {
                        let detail = if description.is_empty() {
                            format!("error_code={code}，http {http_status}")
                        } else {
                            format!("{description}（error_code={code}，http {http_status}）")
                        };
                        flow.status = "error".to_string();
                        flow.description = format!("抖音登录失败：{detail}");
                    }
                }
            }
            Err(err) => {
                tracing::warn!(error = %err, "sms_login replay request failed (will retry)");
            }
        }
        Ok(Some(flow.snapshot()))
    }

    /// Sends the secondary SMS verification code for a primary SMS login that
    /// Douyin answered with 2046.
    pub async fn send_sms_verify_code(
        &self,
        user_id: &str,
    ) -> Result<QrSendCodeResult, DouyinError> {
        let flow_arc = self
            .sms_logins
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(user_id)
            .cloned()
            .ok_or_else(|| DouyinError::Rejected("请先获取短信验证码".to_string()))?;
        let mut flow = flow_arc.lock().await;
        if flow.status != "verify" {
            return Err(DouyinError::Rejected(
                "当前登录流程不需要二次验证".to_string(),
            ));
        }
        let (sms, result, captured) = self
            .send_second_verify_code(&flow.dy, &flow.jar, &flow.verify)
            .await?;
        merge_cookie_domains(&mut flow.cookie_domains, captured);
        flow.verify.sms = Some(sms);
        tracing::info!(
            verify_way = %result.verify_way,
            flow_status = %flow.status,
            "second-verify SMS code sent for SMS login"
        );
        Ok(result)
    }

    /// Submits the secondary SMS verification code for a primary SMS login
    /// that Douyin answered with 2046.
    pub async fn validate_sms_verify_code(
        &self,
        user_id: &str,
        code: &str,
    ) -> Result<QrValidateResult, DouyinError> {
        let flow_arc = self
            .sms_logins
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(user_id)
            .cloned()
            .ok_or_else(|| DouyinError::Rejected("请先获取短信验证码".to_string()))?;
        let mut flow = flow_arc.lock().await;
        if flow.status != "verify" {
            return Err(DouyinError::Rejected(
                "当前登录流程不需要二次验证".to_string(),
            ));
        }
        let sms = flow
            .verify
            .sms
            .clone()
            .ok_or_else(|| DouyinError::Rejected("请先点击「发送验证码」".to_string()))?;
        let (result, captured) = self
            .validate_second_verify_code(&flow.dy, &flow.jar, &sms, code)
            .await?;
        merge_cookie_domains(&mut flow.cookie_domains, captured);
        if !result.ok {
            return Ok(result);
        }
        flow.description = "身份验证已通过，正在等待抖音放行登录…".to_string();
        flow.verify.passed_at_ms = Some(now_ms());
        if let Some(replay) = sms.replay.clone() {
            flow.verify.replay = Some(replay);
        }
        flow.verify.replay_way = Some(sms.verify_way.clone());
        flow.last_replay_ms = None;
        tracing::info!(
            flow_status = %flow.status,
            verify_way = %sms.verify_way,
            "second-verify SMS code accepted; replaying the 2046 sms_login request"
        );
        Ok(result)
    }

    /// Starts (or returns) the original-device verification QR for the active
    /// 2046 decision of a primary SMS login.
    pub async fn start_sms_verify_qr(
        &self,
        user_id: &str,
    ) -> Result<SmsLoginSnapshot, DouyinError> {
        let flow_arc = self
            .sms_logins
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(user_id)
            .cloned()
            .ok_or_else(|| DouyinError::Rejected("请先获取短信验证码".to_string()))?;
        let mut flow = flow_arc.lock().await;
        if flow.status != "verify" {
            return Err(DouyinError::Rejected(
                "当前登录流程不需要二次验证".to_string(),
            ));
        }
        if let Some(vq) = flow.verify.qr.as_ref() {
            if matches!(vq.status.as_str(), "new" | "scanned" | "confirmed") {
                return Ok(flow.snapshot());
            }
        }
        let (state, captured) = self
            .create_second_verify_qr(&flow.dy, &flow.jar, &flow.verify)
            .await?;
        merge_cookie_domains(&mut flow.cookie_domains, captured);
        flow.verify.qr = Some(state);
        tracing::info!(
            flow_status = %flow.status,
            "second-verify original-device QR created for SMS login"
        );
        Ok(flow.snapshot())
    }

    /// Image bytes of the active original-device verification QR for a
    /// primary SMS login.
    pub async fn sms_verify_qr_image(
        &self,
        user_id: &str,
    ) -> Option<(&'static str, Vec<u8>)> {
        let flow_arc = self
            .sms_logins
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(user_id)
            .cloned()?;
        let flow = flow_arc.lock().await;
        flow.verify
            .qr
            .as_ref()
            .map(|vq| (vq.image_mime, vq.image.clone()))
    }

    /// Password login; the password is only forwarded to the signer and never
    /// persisted or logged.
    pub async fn password_login(
        &self,
        user_id: &str,
        account: &str,
        password: &str,
    ) -> Result<DouyinAccount, DouyinError> {
        let health = self
            .signer
            .health()
            .await
            .map_err(|e| DouyinError::Unavailable(format!("抖音签名服务不可用：{e}")))?;
        let device = self.ensure_device().await?;
        let (jar, mut domains) = self.new_login_jar(&device).await;
        let dy = dy_client(&health.ua, jar.clone())?;
        let raw_cookie = jar_cookie_header(&jar, "https://www.douyin.com/");
        let cookie = raw_cookie.as_deref().map(proto::ordered_cookie_header);
        let req = self
            .signer
            .password_login(account, password, &device.s_v_web_id, cookie.as_deref())
            .await
            .map_err(|e| DouyinError::Unavailable(format!("签名服务调用失败：{e}")))?;

        let mut builder = dy
            .post(&req.url)
            .header("accept", "application/json, text/javascript")
            .header("content-type", "application/x-www-form-urlencoded")
            .header("referer", "https://www.douyin.com/");
        for (k, v) in &req.headers {
            builder = builder.header(k.as_str(), v.as_str());
        }
        if let Some(csrf) = jar_cookie(&jar, "passport_csrf_token") {
            builder = builder.header("x-tt-passport-csrf-token", csrf);
        }
        let resp = builder
            .body(req.body)
            .send()
            .await
            .context("request password login")?;
        let captured = response_cookie_meta(&resp, "www.douyin.com");
        merge_cookie_domains(&mut domains, captured);
        let status = resp.status();
        let text = resp.text().await?;
        let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        let d = &v["data"];
        let code = d["error_code"].as_i64().unwrap_or(-1);
        if code != 0 {
            let description = d["description"]
                .as_str()
                .or_else(|| v["message"].as_str())
                .unwrap_or("")
                .to_string();
            if code == 7 || is_login_throttle_text(&description) {
                return Err(DouyinError::Rejected(format!(
                    "登录尝试次数过多，当前已被抖音限流，暂时无法登录：{description}（error_code={code}）"
                )));
            }
            let extra = d["verify_ways"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(|s| format!("（需要额外验证：{s}）"))
                .unwrap_or_default();
            return Err(DouyinError::Rejected(format!(
                "抖音登录失败：{description}（error_code={code}，http {status}）{extra}"
            )));
        }
        let redirect = d["redirect_url"]
            .as_str()
            .or_else(|| v["redirect_url"].as_str())
            .map(str::to_string);
        if let Some(url) = redirect {
            let captured = follow_redirect(&dy, &url).await?;
            merge_cookie_domains(&mut domains, captured);
        }
        let (who, profile_ok) = match whoami(&dy, &self.cfg.douyin_web_base).await {
            Ok(result) => (result, true),
            Err(err) => {
                tracing::warn!(error = %err, "whoami after password login failed");
                (
                    WhoResult {
                        nickname: "抖音账号".to_string(),
                        douyin_id: "抖音用户".to_string(),
                        avatar: None,
                        profile: Value::Null,
                    },
                    false,
                )
            }
        };
        let account = DouyinAccount {
            nickname: who.nickname,
            douyin_id: who.douyin_id,
            method: "password".to_string(),
            connected_at: now_ms(),
            avatar: who.avatar,
        };
        let stored = stored_session_from_jar(&jar, &domains);
        let device_json = serde_json::to_string(&device)?;
        let profile_value = if profile_ok { Some(&who.profile) } else { None };
        self.db
            .save_douyin_session(user_id, &stored, &device_json, profile_value, now_ms())
            .await
            .context("save douyin session")?;
        self.db
            .attach_real_account(user_id, account.clone())
            .await
            .map_err(|e| anyhow!("{e}"))?;
        self.cancel_qr(user_id);
        Ok(account)
    }

    // -----------------------------------------------------------------------
    // Playwright browser login
    // -----------------------------------------------------------------------

    /// Admin-tunable browser options handed to the worker on every start.
    fn playwright_options(settings: &RuntimeSettings) -> Value {
        json!({
            "executable": settings.playwright_executable,
            "headless": settings.playwright_headless,
            "timeoutMinutes": settings.playwright_timeout_minutes,
        })
    }

    /// Worker liveness using the configured browser path as a hint.
    pub async fn playwright_health(&self, settings: &RuntimeSettings) -> Result<PlaywrightHealth> {
        self.playwright.health(&settings.playwright_executable).await
    }

    /// Makes sure the worker answers `/healthz`, spawning it when
    /// `playwright.auto_start` is on and it is not already running.
    async fn ensure_playwright_worker(&self, settings: &RuntimeSettings) -> anyhow::Result<()> {
        let first_err = match self.playwright.health(&settings.playwright_executable).await {
            Ok(_) => return Ok(()),
            Err(err) => err,
        };
        if !self.cfg.playwright_auto_start {
            bail!(
                "浏览器登录服务不可用：{first_err:#}。请先运行 node playwright-worker/src/main.js，或在 config.yml 开启 playwright.auto_start"
            );
        }
        self.spawn_playwright_worker()?;
        let deadline = tokio::time::Instant::now() + PLAYWRIGHT_BOOT_TIMEOUT;
        loop {
            match self.playwright.health(&settings.playwright_executable).await {
                Ok(_) => return Ok(()),
                Err(err) => {
                    if tokio::time::Instant::now() >= deadline {
                        bail!("浏览器登录服务不可用：{err:#}");
                    }
                }
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }

    fn spawn_playwright_worker(&self) -> anyhow::Result<()> {
        let _guard = self
            .playwright_spawn_lock
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        let main_js = self
            .cfg
            .playwright_worker_dir
            .join("src")
            .join("main.js");
        if !main_js.is_file() {
            bail!(
                "浏览器登录服务未运行，且找不到 worker 入口 {}",
                main_js.display()
            );
        }
        let mut cmd = std::process::Command::new(&self.cfg.playwright_command);
        cmd.arg(&main_js)
            .current_dir(&self.cfg.playwright_worker_dir)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        let child = cmd.spawn().with_context(|| {
            format!(
                "spawn playwright worker with `{}`",
                self.cfg.playwright_command
            )
        })?;
        *self
            .playwright_child
            .lock()
            .unwrap_or_else(|p| p.into_inner()) = Some(child);
        tracing::info!(worker = %main_js.display(), "playwright login worker spawned");
        Ok(())
    }

    /// Stops a worker this backend spawned (graceful shutdown). A worker that
    /// was already running before startup is left alone.
    pub fn shutdown_playwright_worker(&self) {
        let child = self
            .playwright_child
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .take();
        if let Some(mut child) = child {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    /// Starts (or restarts) the user's Playwright browser sign-in. Opens a
    /// real browser window on the server host where the user signs in to
    /// Douyin by hand; poll [`Self::poll_playwright_login`] until `done`.
    pub async fn start_playwright_login(
        &self,
        user_id: &str,
    ) -> std::result::Result<PlaywrightLoginSnapshot, DouyinError> {
        let _guard = self.playwright_start_lock.lock().await;
        let settings = settings::load_or_default_with(&self.db, &self.cfg).await;
        self.ensure_playwright_worker(&settings)
            .await
            .map_err(|e| DouyinError::Unavailable(format!("{e:#}")))?;
        let previous = self
            .playwright_flows
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(user_id)
            .cloned();
        if let Some(flow) = previous {
            // Starting while the same browser session is still open is
            // idempotent (React StrictMode double effects, a second tab).
            if flow.account.is_none() {
                if let Ok(Some(current)) = self.playwright.get_session().await {
                    if current.started_at == Some(flow.started_at)
                        && matches!(current.status.as_str(), "starting" | "waiting")
                    {
                        return Ok(PlaywrightLoginSnapshot::from_worker(&current));
                    }
                }
            }
            // Close the user's previous browser (best effort) before opening a
            // new one, so a stale session never keeps the window around.
            let _ = self.playwright.delete_session(Some(flow.started_at)).await;
        }
        let snapshot = self
            .playwright
            .start_session(Self::playwright_options(&settings))
            .await
            .map_err(|e| DouyinError::Unavailable(format!("启动浏览器登录失败：{e:#}")))?;
        let started_at = snapshot
            .started_at
            .ok_or_else(|| DouyinError::Other(anyhow!("playwright worker returned no startedAt")))?;
        {
            let mut flows = self
                .playwright_flows
                .lock()
                .unwrap_or_else(|p| p.into_inner());
            // Drop finished/cancelled entries that can no longer be polled.
            flows.retain(|_, flow| flow.account.is_none());
            flows.insert(
                user_id.to_string(),
                PlaywrightFlow {
                    started_at,
                    account: None,
                },
            );
        }
        Ok(PlaywrightLoginSnapshot::from_worker(&snapshot))
    }

    /// Polls the user's browser sign-in. When the worker reports `done`, the
    /// session cookies are imported once into `douyin_sessions` (the same
    /// store protocol logins write) and the account is resolved and attached.
    pub async fn poll_playwright_login(
        &self,
        user_id: &str,
    ) -> std::result::Result<Option<PlaywrightLoginSnapshot>, DouyinError> {
        let flow = self
            .playwright_flows
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(user_id)
            .cloned();
        let Some(flow) = flow else {
            return Ok(None);
        };
        if let Some(account) = flow.account {
            return Ok(Some(PlaywrightLoginSnapshot::done(account)));
        }
        let Some(snapshot) = self
            .playwright
            .get_session()
            .await
            .map_err(|e| DouyinError::Unavailable(format!("浏览器登录服务不可用：{e:#}")))?
        else {
            self.forget_playwright_login(user_id);
            return Ok(Some(PlaywrightLoginSnapshot::new(
                "cancelled",
                "浏览器登录会话已结束，请重新开始",
            )));
        };
        if snapshot.started_at != Some(flow.started_at) {
            // Another user opened a newer browser on the shared worker.
            self.forget_playwright_login(user_id);
            return Ok(Some(PlaywrightLoginSnapshot::new(
                "replaced",
                "浏览器登录已被新的登录会话替换，请重新开始",
            )));
        }
        if snapshot.status != "done" {
            return Ok(Some(PlaywrightLoginSnapshot::from_worker(&snapshot)));
        }
        match self.import_playwright_session(user_id, &snapshot).await {
            Ok(account) => {
                {
                    let mut flows = self
                        .playwright_flows
                        .lock()
                        .unwrap_or_else(|p| p.into_inner());
                    if let Some(entry) = flows.get_mut(user_id) {
                        if entry.started_at == flow.started_at {
                            entry.account = Some(account.clone());
                        }
                    }
                }
                // The browser has served its purpose: close the window now
                // that the session is safely stored on the protocol side.
                let _ = self.playwright.delete_session(Some(flow.started_at)).await;
                Ok(Some(PlaywrightLoginSnapshot::done(account)))
            }
            Err(err) => Ok(Some(PlaywrightLoginSnapshot::new(
                "error",
                format!("保存浏览器登录会话失败：{err:#}"),
            ))),
        }
    }

    /// Cancels the user's browser sign-in. Only the session this user started
    /// is closed; a newer session opened by somebody else is left untouched.
    pub async fn cancel_playwright_login(&self, user_id: &str) {
        let started_at = self
            .playwright_flows
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(user_id)
            .map(|flow| flow.started_at);
        if let Some(started_at) = started_at {
            let _ = self.playwright.delete_session(Some(started_at)).await;
        }
    }

    /// Forgets the user's browser flow without touching the worker (used on
    /// disconnect / account deletion).
    pub fn forget_playwright_login(&self, user_id: &str) {
        self.playwright_flows
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(user_id);
    }

    /// Drops every in-flight browser flow (account deletion).
    pub fn forget_all_playwright_flows(&self) {
        self.playwright_flows
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clear();
    }

    /// Turns a finished worker snapshot into a saved session plus the bound
    /// account. The cookies are imported exactly like a protocol login, so IM
    /// sending continues to run over the protocol path.
    async fn import_playwright_session(
        &self,
        user_id: &str,
        snapshot: &WorkerSnapshot,
    ) -> Result<DouyinAccount> {
        let stored = stored_session_from_worker(snapshot)?;
        let device = Device {
            s_v_web_id: stored
                .cookies
                .get("s_v_web_id")
                .cloned()
                .unwrap_or_default(),
            ttwid: stored.cookies.get("ttwid").cloned(),
        };
        let device_json = serde_json::to_string(&device)?;
        // Rebuild the client from the stored session with the same domain
        // metadata the browser reported (host-only stays host-only, domain
        // cookies stay domain cookies). The signer's UA is used for profile
        // lookups so they match what the protocol path sends.
        let ua = self.signer_ua().await;
        let (_, _, dy) = self.stored_client_from_parts(&stored, &device, &ua)?;
        let (who, profile_ok) = match whoami(&dy, &self.cfg.douyin_web_base).await {
            Ok(result) => (result, true),
            Err(err) => {
                tracing::warn!(error = %err, "whoami after playwright login failed; saving cookies anyway");
                (
                    WhoResult {
                        nickname: "抖音账号".to_string(),
                        douyin_id: "已通过浏览器登录".to_string(),
                        avatar: None,
                        profile: Value::Null,
                    },
                    false,
                )
            }
        };
        let account = DouyinAccount {
            nickname: who.nickname,
            douyin_id: who.douyin_id,
            method: "playwright".to_string(),
            connected_at: now_ms(),
            avatar: who.avatar,
        };
        let profile_value = if profile_ok { Some(&who.profile) } else { None };
        self.db
            .save_douyin_session(user_id, &stored, &device_json, profile_value, now_ms())
            .await
            .context("save douyin session")?;
        self.db
            .attach_real_account(user_id, account.clone())
            .await
            .map_err(|e| anyhow!("{e}"))?;
        self.cancel_qr(user_id);
        tracing::info!(
            user_id = %user_id,
            cookies = stored.cookies.len(),
            "playwright browser login imported"
        );
        Ok(account)
    }

    /// Sends a text or sticker message to a spark. Requires a stored Douyin
    /// session and a bound conversation id.
    pub async fn send_message(
        &self,
        user_id: &str,
        spark: &Spark,
        message: &SparkMessage,
    ) -> std::result::Result<(), String> {
        self.try_send_message(user_id, spark, message)
            .await
            .map_err(|e| format!("{e:#}"))
    }

    /// Resolves a chosen sticker to its current signed CDN link from the live
    /// panel: match by sticker id, name or stored URL; multi-variant stickers
    /// (dice / rock-paper-scissors) pick a random outcome. Falls back to the
    /// stored link when the panel cannot be refreshed.
    async fn resolve_sticker_url(
        &self,
        user_id: &str,
        sticker: &crate::domain::models::StickerMessage,
    ) -> String {
        match self.cached_stickers(user_id).await {
            Ok(items) => {
                if let Some(found) = items.iter().find(|item| {
                    item.id == sticker.sticker_id
                        || item.url == sticker.url
                        || (!sticker.name.is_empty() && item.name == sticker.name)
                }) {
                    if !found.variants.is_empty() {
                        let idx = rand::random_range(0..found.variants.len());
                        return found.variants[idx].clone();
                    }
                    return found.url.clone();
                }
            }
            Err(err) => {
                tracing::warn!(error = %err, "refresh sticker link failed; using stored link");
            }
        }
        sticker.url.clone()
    }

    async fn try_send_message(
        &self,
        user_id: &str,
        spark: &Spark,
        message: &SparkMessage,
    ) -> Result<()> {
        let row = self
            .db
            .load_douyin_session(user_id)
            .await
            .context("load douyin session")?
            .ok_or_else(|| anyhow!("抖音登录会话已失效，请重新连接账号"))?;
        let conversation_id = spark
            .conversation_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                anyhow!("该好友尚未绑定真实抖音会话，请重新添加后再试")
            })?;
        let (message_type, content) = match message {
            SparkMessage::Text(text) => (proto::MSG_TYPE_TEXT, proto::text_content(text)?),
            SparkMessage::Sticker(sticker) => {
                let url = self.resolve_sticker_url(user_id, sticker).await;
                if !is_allowed_sticker_url(&url) {
                    bail!("贴纸链接无效，请重新选择表情");
                }
                (
                    proto::MSG_TYPE_EMOJI,
                    proto::sticker_content(
                        &url,
                        &sticker.name,
                        sticker.width.unwrap_or(100),
                        sticker.height.unwrap_or(100),
                    )?,
                )
            }
        };
        let health = self
            .signer
            .health()
            .await
            .context("抖音签名服务不可用，请先启动 signature sidecar")?;
        let (jar, device, dy) = self.stored_client(&row, &health.ua)?;
        let short_id = spark
            .conversation_short_id
            .as_deref()
            .and_then(|s| s.trim().parse::<u64>().ok());
        let conv_type = spark
            .conversation_type
            .filter(|t| *t == 1 || *t == 2)
            .map(u32::from);
        proto::im_send(
            &dy,
            &self.signer,
            &jar,
            &device,
            &health.ua,
            &self.cfg.douyin_imapi_base,
            &self.cfg.douyin_web_base,
            conversation_id,
            short_id,
            conv_type,
            message_type,
            &content,
            self.cfg.douyin_im_report_access_key.as_deref(),
        )
        .await?;
        // Deliberately no cookie write-back: a concurrent reconnect may have
        // replaced the stored session while this send was in flight.
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Cookie and HTTP helpers
// ---------------------------------------------------------------------------

pub fn seed_cookie(jar: &Jar, name: &str, value: &str) -> Result<()> {
    seed_cookie_domain(jar, name, value, None)
}

/// Seeds a cookie into the jar.
/// * `Some("douyin.com")` / `Some(".douyin.com")` -> domain cookie on douyin.com
/// * `Some(other.douyin.com)` -> host-only cookie for that host
/// * `None` -> domain cookie on douyin.com
pub fn seed_cookie_domain(
    jar: &Jar,
    name: &str,
    value: &str,
    domain: Option<&str>,
) -> Result<()> {
    let normalized = domain
        .map(|d| d.trim().trim_start_matches('.').to_ascii_lowercase())
        .filter(|d| !d.is_empty());
    let (url, header) = match normalized.as_deref() {
        Some("douyin.com") => (
            Url::parse("https://www.douyin.com/")?,
            format!("{name}={value}; Path=/; Domain=douyin.com"),
        ),
        Some(host) if host.ends_with(".douyin.com") => (
            Url::parse(&format!("https://{host}/"))?,
            format!("{name}={value}; Path=/"),
        ),
        _ => (
            Url::parse("https://www.douyin.com/")?,
            format!("{name}={value}; Path=/; Domain=douyin.com"),
        ),
    };
    let header = reqwest::header::HeaderValue::from_str(&header)?;
    let mut iter = std::iter::once(&header);
    jar.set_cookies(&mut iter, &url);
    Ok(())
}

pub fn jar_cookie(jar: &Jar, name: &str) -> Option<String> {
    let url = Url::parse("https://www.douyin.com/").ok()?;
    let hv = jar.cookies(&url)?;
    let raw = hv.to_str().ok()?;
    for pair in raw.split(';') {
        if let Some((k, v)) = pair.trim().split_once('=') {
            if k == name {
                return Some(v.to_string());
            }
        }
    }
    None
}

pub fn jar_cookie_header(jar: &Jar, url: &str) -> Option<String> {
    let u = Url::parse(url).ok()?;
    jar.cookies(&u).and_then(|h| h.to_str().ok().map(str::to_string))
}

fn response_cookie_meta(resp: &reqwest::Response, host: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for value in resp.headers().get_all(reqwest::header::SET_COOKIE) {
        let Ok(raw) = value.to_str() else { continue };
        let mut parts = raw.split(';');
        let Some(first) = parts.next() else { continue };
        let Some((name, _)) = first.split_once('=') else { continue };
        let name = name.trim();
        if name.is_empty() {
            continue;
        }
        let mut domain = host.to_string();
        for attr in parts {
            let attr = attr.trim();
            if attr.len() >= 7 && attr[..7].eq_ignore_ascii_case("domain=") {
                let d = attr[7..].trim().trim_start_matches('.').to_ascii_lowercase();
                if !d.is_empty() {
                    domain = d;
                }
            }
        }
        out.push((name.to_string(), domain));
    }
    out
}

fn merge_cookie_domains(
    domains: &mut BTreeMap<String, String>,
    captured: Vec<(String, String)>,
) {
    for (name, domain) in captured {
        domains.insert(name, domain);
    }
}

fn jar_from_stored(session: &StoredDouyinSession) -> Jar {
    let jar = Jar::default();
    for (name, value) in &session.cookies {
        if name.is_empty() {
            continue;
        }
        let domain = session.cookie_domains.get(name).map(String::as_str);
        let _ = seed_cookie_domain(&jar, name, value, domain);
    }
    jar
}

fn stored_session_from_jar(jar: &Jar, domains: &BTreeMap<String, String>) -> StoredDouyinSession {
    let mut cookies = BTreeMap::new();
    for url_str in ["https://www.douyin.com/", "https://imapi.douyin.com/"] {
        let Ok(url) = Url::parse(url_str) else { continue };
        let Some(hv) = jar.cookies(&url) else { continue };
        let Ok(raw) = hv.to_str() else { continue };
        for pair in raw.split(';') {
            if let Some((k, v)) = pair.trim().split_once('=') {
                cookies
                    .entry(k.to_string())
                    .or_insert_with(|| v.to_string());
            }
        }
    }
    StoredDouyinSession {
        cookies,
        cookie_domains: domains.clone(),
    }
}

fn base_query() -> String {
    let mut q = url::form_urlencoded::Serializer::new(String::new());
    for (k, v) in [
        ("passport_jssdk_version", "3.4.9"),
        ("passport_jssdk_type", "normal"),
        ("is_from_ttaccountsdk", "1"),
        ("aid", "6383"),
        ("is_from_iesaccountsaas", "1"),
        ("next", NEXT),
    ] {
        q.append_pair(k, v);
    }
    q.finish()
}

fn qr_query() -> String {
    let mut q = url::form_urlencoded::Serializer::new(String::new());
    q.append_pair("need_short_url", "true");
    format!("{}&{}", base_query(), q.finish())
}

async fn fetch_ttwid(http: &reqwest::Client) -> Result<String> {
    let resp = http
        .post("https://ttwid.bytedance.com/ttwid/union/register/")
        .header("content-type", "application/json")
        .header("referer", "https://www.douyin.com/")
        .json(&json!({
            "region": "cn", "aid": 1768, "needFid": false,
            "service": "www.ixigua.com",
            "migrate_info": {"ticket": "", "source": "node"},
            "cbUrlProtocol": "https", "union": true
        }))
        .send()
        .await
        .context("ttwid register")?;
    for v in resp.headers().get_all("set-cookie") {
        if let Ok(s) = v.to_str() {
            if let Some(rest) = s.strip_prefix("ttwid=") {
                let val = rest.split(';').next().unwrap_or("").to_string();
                if !val.is_empty() {
                    return Ok(val);
                }
            }
        }
    }
    bail!("no ttwid in register response")
}

/// Chromium client hints matching the User-Agent the signer fingerprints.
pub fn sec_ch_ua(ua: &str) -> String {
    let major = ua
        .split("Chrome/")
        .nth(1)
        .and_then(|s| s.split('.').next())
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(138);
    format!(
        "\"Google Chrome\";v=\"{major}\", \"Not/A)Brand\";v=\"8\", \"Chromium\";v=\"{major}\""
    )
}

fn dy_client(ua: &str, jar: Arc<Jar>) -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .user_agent(ua)
        .cookie_provider(jar)
        // Redirects are followed manually so every hop is checked against the
        // douyin.com host allowlist and its Set-Cookie headers are captured.
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(20))
        .build()
        .context("build douyin client")
}

/// Returns at most `max` bytes of `text` without splitting a UTF-8 code point.
fn utf8_head(text: &str, max: usize) -> &str {
    if text.len() <= max {
        return text;
    }
    let mut end = max;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

fn api_error(v: &Value) -> Option<String> {
    let d = v.get("data")?;
    let code = d.get("error_code").and_then(Value::as_i64).unwrap_or(-1);
    if code == 0 {
        return None;
    }
    Some(format!(
        "error_code={code} description={}",
        d.get("description").and_then(Value::as_str).unwrap_or("")
    ))
}

/// `data` object of a passport JSON reply (`error_code`/`description` live
/// there); falls back to the whole document for unwrapped shapes.
fn passport_reply_data(v: &Value) -> &Value {
    match v.get("data") {
        Some(d) if d.is_object() => d,
        _ => v,
    }
}

/// `error_code` of a passport reply, accepting both the `{data:{error_code}}`
/// and flat `{error_code}` shapes. A successful `send_code` / `sms_login`
/// reply may omit numeric status fields altogether and only say
/// `"message": "success"`; accept that shape, but never treat a missing
/// status as success without the explicit success message.
fn passport_reply_code(v: &Value) -> i64 {
    let d = passport_reply_data(v);
    if let Some(code) = d
        .get("error_code")
        .and_then(Value::as_i64)
        .or_else(|| d.get("status_code").and_then(Value::as_i64))
        .or_else(|| v.get("error_code").and_then(Value::as_i64))
        .or_else(|| v.get("status_code").and_then(Value::as_i64))
    {
        return code;
    }
    if [v, d].iter().any(|source| {
        source
            .get("message")
            .and_then(Value::as_str)
            .is_some_and(|message| message.trim().eq_ignore_ascii_case("success"))
    }) {
        return 0;
    }
    -1
}

/// Human-readable reason of a passport reply.
fn passport_reply_description(v: &Value) -> String {
    let d = passport_reply_data(v);
    for source in [d, v] {
        for key in ["description", "message", "msg"] {
            if let Some(text) = source.get(key).and_then(Value::as_str) {
                let text = text.trim();
                if !text.is_empty() {
                    return text.to_string();
                }
            }
        }
    }
    String::new()
}

/// Positive `retry_after` (seconds) offered by a passport reply, if any.
fn passport_reply_retry_after(v: &Value) -> Option<u64> {
    let d = passport_reply_data(v);
    for source in [d, v] {
        for key in ["retry_after", "retry_time"] {
            let seconds = source.get(key).and_then(|value| {
                value
                    .as_u64()
                    .or_else(|| value.as_str().and_then(|raw| raw.parse().ok()))
            });
            if let Some(seconds) = seconds.filter(|secs| (1..=600).contains(secs)) {
                return Some(seconds);
            }
        }
    }
    None
}

/// Whether a locally expired login QR is safe to replace. The upstream answer
/// for the *old* token wins: a scan/verify/confirm response must be handled
/// even if our local lifetime says the image has run out.
fn should_rotate_stale_qr(
    flow_status: &str,
    is_live: bool,
    error_code: i64,
    upstream_status: &str,
) -> bool {
    !is_live
        && matches!(flow_status, "new" | "expired")
        && ((error_code == 0 && matches!(upstream_status, "new" | "expired"))
            || error_code == 2156)
}

/// Douyin's check endpoint accepts both numeric (`1`..`5`) and named QR
/// statuses; the official login page switches on both forms.
fn normalize_login_qr_status(raw: &str) -> String {
    match raw {
        "1" | "new" => "new",
        "2" | "scanned" => "scanned",
        "3" | "confirmed" => "confirmed",
        "4" | "refused" => "refused",
        "5" | "expired" => "expired",
        other => other,
    }
    .to_string()
}

/// Whether a new `start_qr` call should reuse the in-memory flow instead of
/// replacing it (e.g. React StrictMode double effects or a second tab).
/// Once scanned, the confirmation / 2046 session can outlive the image's 60s
/// display timer, so only an unscanned `new` QR expires by lifetime here.
/// Explicit refreshes use `DELETE /douyin/qr` first and still replace it.
fn qr_flow_is_active(flow_status: &str, is_live: bool, elapsed_ms: i64) -> bool {
    let known = matches!(flow_status, "new" | "scanned" | "verify" | "confirmed");
    let lifetime_active = !matches!(flow_status, "new") || is_live;
    known && lifetime_active && elapsed_ms <= QR_FLOW_TIMEOUT_MS
}

/// True while a successful second verification is still waiting for Douyin to
/// release the same QR token on its post-verification `isResend` replay.
fn verify_release_pending(passed_at_ms: Option<i64>, now_ms: i64) -> bool {
    passed_at_ms.is_some_and(|at| now_ms.saturating_sub(at) < VERIFY_RELEASE_GRACE_MS)
}

/// Remembers the signed request that triggered the current 2046 decision.
/// A retry request built from it (`from_replay`) must never replace the
/// stored original; it only refreshes the decision's `biz_params`.
fn remember_verify_replay(
    verify: &mut VerifyState,
    signed: &SignedQrCheck,
    decision: &Value,
    from_replay: bool,
) {
    let biz_params = decision.get("biz_params").filter(|v| v.is_object());
    if from_replay {
        if let (Some(existing), Some(biz_params)) = (verify.replay.as_mut(), biz_params) {
            existing.biz_params = biz_params.clone();
        }
        return;
    }
    verify.replay = Some(VerifyReplay {
        url: signed.url.clone(),
        body: signed.body.clone(),
        biz_params: biz_params.cloned().unwrap_or(Value::Null),
    });
}

/// Whether Douyin's `error_code=7` throttle should still be shown as active.
fn rate_limit_active(rate_limited_at_ms: Option<i64>, now_ms: i64) -> bool {
    rate_limited_at_ms.is_some_and(|at| {
        let elapsed = now_ms.saturating_sub(at);
        elapsed >= 0 && elapsed < QR_RATE_LIMIT_HOLD_MS
    })
}

/// Extra delay before the next upstream poll after `streak` consecutive
/// `error_code=7` answers. Starts at QR_RATE_LIMIT_POLL_DELAY_MS and doubles
/// per consecutive hit up to QR_RATE_LIMIT_MAX_DELAY_MS, so an already
/// throttled login does not keep hammering `check_qrconnect`.
fn rate_limit_backoff_ms(streak: u32) -> i64 {
    let shift = streak.saturating_sub(1).min(4);
    QR_RATE_LIMIT_POLL_DELAY_MS
        .saturating_mul(1i64 << shift)
        .min(QR_RATE_LIMIT_MAX_DELAY_MS)
}

/// Whether Douyin's passport error text says this login is throttled after too
/// many attempts (e.g. "访问太频繁，请稍后再试" / error_code=7).
fn is_login_throttle_text(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    text.contains("频繁")
        || text.contains("限流")
        || text.contains("尝试次数过多")
        || lower.contains("too many")
        || lower.contains("frequently")
        || lower.contains("rate limit")
        || lower.contains("rate-limit")
}

/// Replaces the flow's QR with a freshly fetched one from the same Douyin
/// session, updating the stored PNG and resetting the QR lifetime.
async fn rotate_qr(flow: &mut QrFlow, png_slot: &StdMutex<Vec<u8>>) -> Result<()> {
    let (qr, captured) = fetch_qrcode(&flow.dy).await?;
    merge_cookie_domains(&mut flow.cookie_domains, captured);
    let now = now_ms();
    flow.token = qr.token;
    flow.expire_time = qr.expire_time;
    flow.fetched_at_ms = now;
    flow.lifetime_ms = qr_lifetime_ms(qr.expire_time, now);
    flow.qr_serial = now as u64;
    flow.status = "new".to_string();
    flow.description = String::new();
    flow.last_checked_ms = now;
    flow.verify = VerifyState::default();
    *png_slot.lock().unwrap_or_else(|p| p.into_inner()) = qr.png;
    Ok(())
}

async fn fetch_qrcode(dy: &reqwest::Client) -> Result<(QrFetch, Vec<(String, String)>)> {
    let url = format!("{QR_URL}?{}", qr_query());
    let resp = dy
        .get(&url)
        .header("accept", "application/json, text/plain, */*")
        .header("referer", REFERER)
        .send()
        .await
        .context("request get_qrcode")?;
    let captured = response_cookie_meta(&resp, "www.douyin.com");
    let text = resp.text().await?;
    let v: Value = serde_json::from_str(&text)
        .with_context(|| format!("get_qrcode non-json: {}", utf8_head(&text, 300)))?;
    if let Some(err) = api_error(&v) {
        bail!("get_qrcode rejected: {err}");
    }
    let d = &v["data"];
    let token = d["token"]
        .as_str()
        .ok_or_else(|| anyhow!("no token in get_qrcode response"))?
        .to_string();
    let b64 = d["qrcode"]
        .as_str()
        .ok_or_else(|| anyhow!("no qrcode in get_qrcode response"))?;
    let png = base64::engine::general_purpose::STANDARD
        .decode(b64)
        .context("decode qrcode png")?;
    Ok((
        QrFetch {
            token,
            expire_time: d["expire_time"].as_u64().unwrap_or(0),
            png,
        },
        captured,
    ))
}

async fn check_once(
    dy: &reqwest::Client,
    signer: &Signer,
    jar: &Jar,
    device: &Device,
    token: &str,
) -> Result<CheckResult> {
    let signed = signer.check_qrconnect(&device.s_v_web_id, token).await?;
    let request = SignedQrCheck {
        url: signed.url.clone(),
        body: signed.body.clone(),
    };
    let (outcome, captured) = post_qr_check(dy, jar, &signed, false).await?;
    Ok(CheckResult {
        outcome,
        captured,
        request,
    })
}

/// Fresh signed `check_qrconnect` poll after second verification succeeds.
/// It carries the 2046 decision's `biz_params` (`passport_mfa_retry_tag`,
/// `std_verify_*`) and the completed `std_verify_way`; the sidecar builds new
/// query nonces/key material so Douyin releases the login for this session.
#[allow(clippy::too_many_arguments)]
async fn check_once_verify(
    dy: &reqwest::Client,
    signer: &Signer,
    jar: &Jar,
    device: &Device,
    token: &str,
    verify_way: &str,
    biz_params: &Value,
) -> Result<CheckResult> {
    let signed = signer
        .check_qrconnect_verify(&device.s_v_web_id, token, verify_way, biz_params)
        .await?;
    let request = SignedQrCheck {
        url: signed.url.clone(),
        body: signed.body.clone(),
    };
    let (outcome, captured) = post_qr_check(dy, jar, &signed, true).await?;
    Ok(CheckResult {
        outcome,
        captured,
        request,
    })
}

async fn post_qr_check(
    dy: &reqwest::Client,
    jar: &Jar,
    signed: &signer::CheckQrRequest,
    is_verify: bool,
) -> Result<(CheckOutcome, Vec<(String, String)>)> {
    let mut req = dy
        .post(&signed.url)
        .header("accept", "application/json, text/plain, */*")
        .header("referer", REFERER)
        .header("content-type", "application/x-www-form-urlencoded")
        .header("web-sdk-version", "1");
    if let Some(csrf) = jar_cookie(jar, "passport_csrf_token") {
        req = req.header("x-tt-passport-csrf-token", csrf);
    }
    if is_verify {
        // Same CSRF downgrade marker the official second-verification page
        // sends on its post-verification retry poll.
        req = req.header("x-secsdk-csrf-token", "DOWNGRADE");
    }
    let resp = req
        .body(signed.body.clone())
        .send()
        .await
        .context("request check_qrconnect")?;
    let captured = response_cookie_meta(&resp, "www.douyin.com");
    let http_status = resp.status();
    let text = resp.text().await?;
    let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    let d = &v["data"];
    if !d.is_object() {
        bail!(
            "check_qrconnect http {http_status} non-json/empty: {}",
            utf8_head(&text, 300)
        );
    }
    Ok((
        CheckOutcome {
            error_code: d["error_code"].as_i64().unwrap_or(-1),
            status: normalize_login_qr_status(d["status"].as_str().unwrap_or("")),
            description: d["description"].as_str().unwrap_or("").to_string(),
            redirect_url: d["redirect_url"].as_str().map(str::to_string),
            data: d.clone(),
            raw: v.clone(),
        },
        captured,
    ))
}

/// `new_authn_sdk_version` reported by the official second-verification
/// component (`window.$$secondVerificationVersion`) at capture time.
const SECOND_VERIFY_SDK_VERSION: &str = "1.0.0.444-web";

fn json_str(v: &Value, keys: &[&str]) -> String {
    for k in keys {
        if let Some(s) = v.get(*k).and_then(Value::as_str) {
            if !s.is_empty() {
                return s.to_string();
            }
        }
    }
    String::new()
}

/// `(verify_way, masked mobile, is_safe_mobile)` entries from a 2046 decision.
fn verify_way_entries(raw: &Value) -> Vec<(String, Option<String>, bool)> {
    raw.get("verify_ways")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|w| {
                    let way = json_str(w, &["verify_way"]);
                    if way.is_empty() {
                        return None;
                    }
                    let mobile = w
                        .get("mobile")
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string);
                    let safe = match w.get("is_safe_mobile") {
                        Some(Value::Bool(b)) => *b,
                        Some(Value::Number(n)) => n.as_i64().unwrap_or(0) != 0,
                        Some(Value::String(s)) => s == "true" || s == "1",
                        _ => false,
                    };
                    Some((way, mobile, safe))
                })
                .collect()
        })
        .unwrap_or_default()
}

fn preferred_sms_way(entries: &[(String, Option<String>, bool)]) -> Option<(String, Option<String>)> {
    entries
        .iter()
        .find(|(w, _, _)| w == "mobile_sms_verify")
        .or_else(|| entries.iter().find(|(w, _, _)| w == "assist_mobile_sms_verify"))
        .map(|(w, m, _)| (w.clone(), m.clone()))
}

fn qr_verify_info(raw: &Value, verify_qr: Option<&VerifyQrState>) -> Option<QrVerifyInfo> {
    if !raw.is_object() {
        return None;
    }
    let entries = verify_way_entries(raw);
    let sms = preferred_sms_way(&entries);
    let has_uid = !json_str(raw, &["encrypt_uid"]).is_empty();
    // The QR way is an explicit choice for every 2046 decision. Douyin's
    // login 2046 often omits `qr_code_verify` from `verify_ways` (the list
    // only advertises SMS/face/password/up-sms), yet the verification
    // endpoints accept it: `get_qrcode` returns a dedicated verification QR
    // and `validate_by_qrcode` reports new/scanned/confirmed for it. Offer it
    // regardless of the advertised list so the user can pick either method.
    let qr_available = true;
    if entries.is_empty() && !has_uid {
        return None;
    }
    Some(QrVerifyInfo {
        ways: entries.iter().map(|(w, _, _)| w.clone()).collect(),
        sms_mobile: sms.as_ref().and_then(|(_, m)| m.clone()),
        sms_available: sms.is_some() && has_uid,
        qr_available,
        qr: verify_qr
            .filter(|_| qr_available)
            .map(|vq| QrVerifyCode {
                status: vq.status.clone(),
                description: vq.description.clone(),
                image_serial: Some(vq.image_serial),
            }),
    })
}

/// Stores the 2046 decision on a flow for display/polling.
fn set_verify_data(verify: &mut VerifyState, data: &Value) {
    if !data.is_object() {
        return;
    }
    verify.data = Some(data.clone());
}

fn random_hex(bytes: usize) -> String {
    use rand::RngCore;
    let mut buf = vec![0u8; bytes];
    rand::rng().fill_bytes(&mut buf);
    buf.iter().map(|b| format!("{b:02x}")).collect()
}

fn encode_form(pairs: &[(String, String)]) -> String {
    let mut s = url::form_urlencoded::Serializer::new(String::new());
    for (k, v) in pairs {
        s.append_pair(k, v);
    }
    s.finish()
}

/// passport's field obfuscation: each UTF-8 byte XOR 5, lowercase hex, no
/// zero padding (verified against the captured `validate_code` request:
/// `653091` -> `333036353c34`).
fn xor5_hex(text: &str) -> String {
    let mut out = String::new();
    for b in text.as_bytes() {
        out.push_str(&format!("{:x}", b ^ 5));
    }
    out
}

/// Query string of the lite second-verification endpoints, in the exact
/// order captured from the official page. `a_bogus` is appended by the signer.
fn sms_lite_query(biz: &str, ms_token: &str) -> String {
    let pairs = [
        ("passport_jssdk_version", "5.1.2"),
        ("passport_jssdk_type", "lite"),
        ("is_from_ttaccountsdk", "1"),
        ("aid", "6383"),
        ("language", "zh"),
        ("account_app_language", "zh-CN"),
        ("new_authn_sdk_version", SECOND_VERIFY_SDK_VERSION),
        ("device_platform", "web_app"),
        ("biz_trace_id", biz),
        ("msToken", ms_token),
    ];
    let mut s = url::form_urlencoded::Serializer::new(String::new());
    for (k, v) in pairs {
        s.append_pair(k, v);
    }
    s.finish()
}

/// Form body of send_code / validate_code, in the exact order captured from
/// the official page. The `type` stays plaintext; only `code` is XOR-5 hex.
fn build_sms_body(raw: &Value, way: &str, is_send: bool, code: &str) -> String {
    let common = raw.get("common_params").cloned().unwrap_or(Value::Null);
    let pick = |keys: &[&str], default: &str| -> String {
        for source in [&common, raw] {
            let v = json_str(source, keys);
            if !v.is_empty() {
                return v;
            }
        }
        default.to_string()
    };
    let mut body: Vec<(String, String)> = vec![
        ("mix_mode".to_string(), "1".to_string()),
        ("type".to_string(), "3737".to_string()),
        ("encrypt_uid".to_string(), json_str(raw, &["encrypt_uid"])),
        ("verify_ticket".to_string(), pick(&["verify_ticket"], "")),
        ("copywriting_key".to_string(), pick(&["copywriting_key"], "qr_connect")),
        ("ies_safety_diversion_tag".to_string(), pick(&["ies_safety_diversion_tag"], "mfa")),
        ("new_verify_flow".to_string(), pick(&["new_verify_flow"], "")),
    ];
    // Present on the qr_connect/assist decisions; empty on the login-2FA one.
    for key in [
        "std_verify_flow_id",
        "std_verify_scene",
        "std_verify_template",
        "std_verify_token",
        "std_verify_type",
    ] {
        let v = pick(&[key], "");
        if !v.is_empty() {
            body.push((key.to_string(), v));
        }
    }
    if is_send {
        body.push(("is6Digits".to_string(), "1".to_string()));
    } else {
        body.push(("code".to_string(), xor5_hex(code)));
    }
    body.push(("aid".to_string(), "6383".to_string()));
    body.push(("std_verify_way".to_string(), way.to_string()));
    body.push((
        "new_authn_sdk_version".to_string(),
        SECOND_VERIFY_SDK_VERSION.to_string(),
    ));
    encode_form(&body)
}

/// Common form fields merged by the official second-verification component:
/// `encrypt_uid` + `verify_ticket` + every `common_params` entry except
/// `copywriting` (the host strips that one before handing it to the SDK).
fn second_verify_common_pairs(raw: &Value) -> Vec<(String, String)> {
    let common = raw.get("common_params").cloned().unwrap_or(Value::Null);
    let pick = |key: &str| -> String {
        for source in [&common, raw] {
            let v = json_str(source, &[key]);
            if !v.is_empty() {
                return v;
            }
        }
        String::new()
    };
    let mut pairs = vec![
        ("encrypt_uid".to_string(), pick("encrypt_uid")),
        ("verify_ticket".to_string(), pick("verify_ticket")),
    ];
    if let Some(obj) = common.as_object() {
        for (key, value) in obj {
            if matches!(key.as_str(), "copywriting" | "encrypt_uid" | "verify_ticket") {
                continue;
            }
            let text = match value {
                Value::String(s) => s.clone(),
                Value::Number(n) => n.to_string(),
                Value::Bool(b) => b.to_string(),
                Value::Null => continue,
                other => other.to_string(),
            };
            pairs.push((key.clone(), text));
        }
    }
    pairs
}

fn verify_event_field(raw: &Value, key: &str) -> String {
    raw.get("event_params")
        .map(|ev| json_str(ev, &[key]))
        .unwrap_or_default()
}

fn verify_qr_tail(raw: &Value, token: Option<&str>) -> Vec<(String, String)> {
    let mut pairs = second_verify_common_pairs(raw);
    pairs.push(("aid".to_string(), "6383".to_string()));
    if let Some(token) = token {
        pairs.push(("token".to_string(), token.to_string()));
    }
    pairs.push(("verify_type".to_string(), String::new()));
    if token.is_none() {
        pairs.push(("next".to_string(), "https://www.douyin.com/".to_string()));
    }
    pairs.push(("need_record".to_string(), "1".to_string()));
    pairs.push(("scene".to_string(), "secondary_verify".to_string()));
    pairs.push((
        "verify_scene".to_string(),
        verify_event_field(raw, "verify_scene"),
    ));
    pairs.push((
        "verify_reason".to_string(),
        verify_event_field(raw, "verify_reason"),
    ));
    pairs.push((
        "std_verify_way".to_string(),
        QR_CODE_VERIFY_WAY.to_string(),
    ));
    if token.is_none() {
        pairs.push(("source".to_string(), "app".to_string()));
    }
    pairs.push((
        "new_authn_sdk_version".to_string(),
        SECOND_VERIFY_SDK_VERSION.to_string(),
    ));
    pairs
}

/// Form body of `POST /passport/web/get_qrcode/` when called by the official
/// second-verification component for the `qr_code_verify` way.
fn build_verify_qr_start_body(raw: &Value) -> String {
    encode_form(&verify_qr_tail(raw, None))
}

/// Form body of `POST /passport/mobile/validate_by_qrcode/` for polling the
/// original-device verification QR.
fn build_verify_qr_poll_body(raw: &Value, token: &str) -> String {
    encode_form(&verify_qr_tail(raw, Some(token)))
}

/// Decodes the QR image returned by Douyin: either a bare base64 JPEG or a
/// full `data:image/...;base64,` URL.
fn decode_qr_image(raw: &str) -> Result<(&'static str, Vec<u8>)> {
    let raw = raw.trim();
    if raw.is_empty() {
        bail!("empty qrcode image");
    }
    let (mime, payload) = if let Some(rest) = raw.strip_prefix("data:") {
        let (meta, data) = rest
            .split_once(',')
            .ok_or_else(|| anyhow!("invalid qrcode data url"))?;
        let mime = if meta.contains("image/png") {
            "image/png"
        } else if meta.contains("image/webp") {
            "image/webp"
        } else if meta.contains("image/gif") {
            "image/gif"
        } else {
            "image/jpeg"
        };
        (mime, data)
    } else {
        ("image/jpeg", raw)
    };
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(payload.trim())
        .context("decode verify qrcode base64")?;
    if bytes.is_empty() {
        bail!("empty qrcode image bytes");
    }
    Ok((mime, bytes))
}

fn normalize_verify_qr_status(raw: &str) -> &'static str {
    match raw {
        "1" | "new" => "new",
        "2" | "scanned" => "scanned",
        "3" | "confirmed" | "success" => "confirmed",
        "4" | "refused" => "refused",
        "5" | "expired" => "expired",
        _ => "unknown",
    }
}

fn sms_error_text(v: &Value) -> String {
    let d = &v["data"];
    let code = d
        .get("error_code")
        .and_then(Value::as_i64)
        .or_else(|| v.get("error_code").and_then(Value::as_i64));
    let desc = d
        .get("description")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .or_else(|| v.get("description").and_then(Value::as_str).filter(|s| !s.is_empty()))
        .or_else(|| {
            v.get("message")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty() && *s != "error")
        })
        .unwrap_or("");
    match code {
        Some(c) => format!("error_code={c} {desc}").trim().to_string(),
        None if !desc.is_empty() => desc.to_string(),
        None => "验证服务返回异常".to_string(),
    }
}

#[allow(clippy::too_many_arguments)]
async fn post_sms_request(
    dy: &reqwest::Client,
    signer: &Signer,
    jar: &Jar,
    cookie: &str,
    path: &str,
    biz: &str,
    ms_token: &str,
    body: &str,
) -> Result<(Value, Vec<(String, String)>), anyhow::Error> {
    let unsigned = format!(
        "https://www.douyin.com{}?{}",
        path,
        sms_lite_query(biz, ms_token)
    );
    let mut sign_headers = HashMap::new();
    sign_headers.insert(
        "Content-Type".to_string(),
        "application/x-www-form-urlencoded".to_string(),
    );
    let signed = signer
        .sign_request(
            &unsigned,
            "POST",
            Some(body),
            &sign_headers,
            if cookie.is_empty() { None } else { Some(cookie) },
        )
        .await
        .context("sign second-verify request")?;
    let mut req = dy
        .post(&signed.url)
        .header("accept", "application/json, text/plain, */*")
        .header("accept-language", "zh-CN")
        .header("content-type", "application/x-www-form-urlencoded")
        .header("referer", "https://www.douyin.com/jingxuan")
        .header("x-secsdk-csrf-token", "DOWNGRADE")
        .header("x-tt-passport-trace-id", biz);
    if let Some(csrf) = jar_cookie(jar, "passport_csrf_token")
        .or_else(|| jar_cookie(jar, "passport_csrf_token_default"))
    {
        req = req.header("x-tt-passport-csrf-token", csrf);
    }
    let resp = req
        .body(body.to_string())
        .send()
        .await
        .context("request passport second-verify")?;
    let captured = response_cookie_meta(&resp, "www.douyin.com");
    let status = resp.status();
    let text = resp.text().await?;
    let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    if !v.is_object() {
        bail!(
            "二次验证接口返回非 JSON（http {status}）: {}",
            utf8_head(&text, 200)
        );
    }
    Ok((v, captured))
}

/// Writes the full raw 2046 response to `data/second_verify_2046.json` so the
/// real request/decision material can be analysed offline. Diagnostic only:
/// this never sends anything to Douyin. The file contains tokens, so keep it
/// private (mode 0600 on Unix) and out of version control.
fn dump_verify_raw(raw: &Value) -> Result<()> {
    let dir = std::path::Path::new("data");
    std::fs::create_dir_all(dir).ok();
    let path = dir.join("second_verify_2046.json");
    std::fs::write(&path, serde_json::to_vec_pretty(raw)?)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    }
    tracing::warn!(path = %path.display(), "captured raw 2046 response for offline analysis");
    Ok(())
}

fn host_of(raw: &str) -> String {
    Url::parse(raw)
        .map(|u| u.host_str().unwrap_or("").to_string())
        .unwrap_or_default()
}

/// Follows the redirect chain after confirmation with the shared cookie jar.
async fn follow_redirect(
    dy: &reqwest::Client,
    first: &str,
) -> Result<Vec<(String, String)>> {
    let mut next = if first.starts_with("http") {
        first.to_string()
    } else {
        Url::parse("https://www.douyin.com/")?.join(first)?.to_string()
    };
    let mut captured = Vec::new();
    for hop in 0..8 {
        let host = host_of(&next);
        if !(host == "douyin.com" || host.ends_with(".douyin.com")) {
            bail!("refusing to follow redirect to non-douyin host: {host}");
        }
        let resp = dy
            .get(&next)
            .header(
                "accept",
                "text/html,application/xhtml+xml,application/json;q=0.9,*/*;q=0.8",
            )
            .header("referer", REFERER)
            .send()
            .await
            .context("follow redirect")?;
        let status = resp.status();
        captured.extend(response_cookie_meta(&resp, &host));
        let location = resp
            .headers()
            .get("location")
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        let _ = resp.bytes().await?;
        tracing::debug!(hop, host = %host, status = %status, "login redirect hop");
        match location {
            Some(loc) if (300..400).contains(&status.as_u16()) => {
                next = if loc.starts_with("http") {
                    loc
                } else {
                    Url::parse(&next)?.join(&loc)?.to_string()
                };
            }
            _ => break,
        }
    }
    // Cookies set on the redirect chain are already stored in the client's jar.
    Ok(captured)
}

/// Public profile fields from `aweme/v1/web/user/profile/self`. The passport
/// account-info payload only carries a registration-time `screen_name` and no
/// public `unique_id`, so the name and Douyin ID shown to the user come from
/// here whenever this call succeeds.
#[derive(Debug, PartialEq)]
struct SelfProfile {
    nickname: Option<String>,
    unique_id: Option<String>,
    avatar: Option<String>,
}

fn parse_profile_self(v: &Value) -> Option<SelfProfile> {
    let u = v.get("user").filter(|u| u.is_object())?;
    let text = |key: &str| {
        u[key]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    };
    Some(SelfProfile {
        nickname: text("nickname"),
        unique_id: text("unique_id").or_else(|| text("short_id")),
        avatar: u["avatar_thumb"]["url_list"][0]
            .as_str()
            .or_else(|| u["avatar_larger"]["url_list"][0].as_str())
            .filter(|s| !s.is_empty())
            .map(str::to_string),
    })
}

async fn fetch_profile_self(dy: &reqwest::Client, web_base: &str) -> Option<SelfProfile> {
    let url = format!(
        "{}/aweme/v1/web/user/profile/self/?device_platform=webapp&aid=6383&channel=channel_pc_web",
        web_base.trim_end_matches('/')
    );
    let resp = dy
        .get(url)
        .header("accept", "application/json, text/plain, */*")
        .header("referer", "https://www.douyin.com/")
        .send()
        .await
        .ok()?;
    let text = resp.text().await.ok()?;
    let v: Value = serde_json::from_str(&text).ok()?;
    parse_profile_self(&v)
}

async fn whoami(dy: &reqwest::Client, web_base: &str) -> Result<WhoResult> {
    let account_url = format!(
        "{}/passport/account/info/v2/",
        web_base.trim_end_matches('/')
    );
    let resp = dy
        .get(account_url)
        .header("accept", "application/json, text/plain, */*")
        .header("referer", "https://www.douyin.com/")
        .send()
        .await
        .context("request account info")?;
    let status = resp.status();
    let text = resp.text().await?;
    let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    let d = &v["data"];
    if !d.is_object() {
        bail!("account info unavailable (http {status})");
    }
    // The passport account-info payload names the profile `screen_name` (or
    // `name`) rather than `nickname`, and carries the numeric id as
    // `user_id` / `user_id_str`. `nickname` is still read for older shapes.
    let nickname = ["nickname", "screen_name", "name"]
        .iter()
        .find_map(|key| d[*key].as_str().filter(|s| !s.is_empty()))
        .unwrap_or("抖音账号")
        .to_string();
    let mut douyin_id = d["unique_id"]
        .as_str()
        .map(str::to_string)
        .unwrap_or_default();
    if douyin_id.is_empty() {
        if let Some(short) = d["short_id"].as_str() {
            douyin_id = short.to_string();
        } else if let Some(short) = d["short_id"].as_u64() {
            douyin_id = short.to_string();
        }
    }
    if douyin_id.is_empty() {
        // `user_id` arrives as a JSON number here; `user_id_str` is the same
        // value as a string. Accept either.
        if let Some(uid) = d["user_id_str"].as_str().or_else(|| d["user_id"].as_str()) {
            douyin_id = uid.to_string();
        } else if let Some(uid) = d["user_id"].as_u64() {
            douyin_id = uid.to_string();
        }
    }
    if douyin_id.is_empty() {
        douyin_id = "已通过扫码授权".to_string();
    }
    // The passport payload carries the profile picture as `avatar_url`
    // (same shape as `user_info` in the password-login reply); fall back to
    // the `avatar_thumb` url list some responses use instead.
    let avatar = d["avatar_url"]
        .as_str()
        .or_else(|| d["avatar_thumb"]["url_list"][0].as_str())
        .or_else(|| d["avatar_larger"]["url_list"][0].as_str())
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    tracing::info!(
        user_id = ?d["user_id"],
        has_unique_id = d["unique_id"].as_str().is_some_and(|s| !s.is_empty()),
        has_avatar = avatar.is_some(),
        "douyin account info fetched"
    );
    // Prefer the public profile for the displayed name, Douyin ID and avatar;
    // the passport values stay as the fallback when that call fails.
    let (nickname, douyin_id, avatar) = match fetch_profile_self(dy, web_base).await {
        Some(p) => (
            p.nickname.unwrap_or(nickname),
            p.unique_id.unwrap_or(douyin_id),
            p.avatar.or(avatar),
        ),
        None => {
            tracing::warn!("profile/self unavailable; using passport account info");
            (nickname, douyin_id, avatar)
        }
    };
    Ok(WhoResult {
        nickname,
        douyin_id,
        avatar,
        profile: v,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stored_session_cookies_follow_host_only_and_domain_rules() {
        let mut cookies = BTreeMap::new();
        cookies.insert("sessionid".to_string(), "sid".to_string());
        cookies.insert("s_v_web_id".to_string(), "verify_x".to_string());
        cookies.insert("ttwid".to_string(), "tt".to_string());
        let mut domains = BTreeMap::new();
        domains.insert("sessionid".to_string(), "douyin.com".to_string());
        domains.insert("s_v_web_id".to_string(), "www.douyin.com".to_string());
        domains.insert("ttwid".to_string(), "douyin.com".to_string());
        let session = StoredDouyinSession {
            cookies,
            cookie_domains: domains,
        };
        let jar = jar_from_stored(&session);
        let imapi = jar_cookie_header(&jar, "https://imapi.douyin.com/").unwrap_or_default();
        assert!(imapi.contains("sessionid=sid"));
        assert!(imapi.contains("ttwid=tt"));
        assert!(!imapi.contains("s_v_web_id"));
        let www = jar_cookie_header(&jar, "https://www.douyin.com/").unwrap_or_default();
        assert!(www.contains("s_v_web_id=verify_x"));
        assert!(www.contains("sessionid=sid"));
    }

    #[test]
    fn parses_public_nickname_and_unique_id_from_profile_self() {
        let v = json!({
            "status_code": 0,
            "user": {
                "uid": "378675435412477",
                "nickname": "Emoless",
                "unique_id": "70977534062",
                "short_id": "70977534062",
                "avatar_thumb": {"url_list": ["https://p3.example/thumb.jpeg"]}
            }
        });
        let p = parse_profile_self(&v).expect("profile parsed");
        assert_eq!(p.nickname.as_deref(), Some("Emoless"));
        assert_eq!(p.unique_id.as_deref(), Some("70977534062"));
        assert_eq!(p.avatar.as_deref(), Some("https://p3.example/thumb.jpeg"));
    }

    #[test]
    fn profile_self_without_user_yields_none() {
        assert!(parse_profile_self(&json!({"status_code": 2, "user": null})).is_none());
    }

    #[test]
    fn parses_interactive_stickers_from_strategy_config() {
        let v = json!({
            "status_code": 0,
            "decision_trees": {
                "interactive_resources": {
                    "root": {
                        "node_type": "hit_node",
                        "node_attribute": "app_id",
                        "node_value": "true",
                        "config_name": "cfg-main"
                    },
                    "default_config_name": ""
                }
            },
            "interactive_resource_config": {
                "cfg-main": {
                    "interactive_resources": [
                        {
                            "display_name": "续火花",
                            "static_url": "https://p3-sign.douyinpic.com/obj/im-resource/1687263281313-ts-e7bbade781abe88ab12e706e67?s=im_111&static=1",
                            "animate_url": "https://p26-sign.douyinpic.com/obj/im-resource/1687263281313-ts-e7bbade781abe88ab12e706e67?s=im_111&animate=1",
                            "animate_type": "png",
                            "width": 100, "height": 100, "resource_type": 4
                        },
                        {
                            "display_name": "摇骰子",
                            "static_url": "https://p11-sign.douyinpic.com/obj/im-resource/dice.png",
                            "animate_url": "https://p11-sign.douyinpic.com/obj/im-resource/dice.webp",
                            "width": 100, "height": 100, "resource_type": 5,
                            "static_url_list": [
                                {"static_url": "https://p11-sign.douyinpic.com/obj/im-resource/dice-1.png"},
                                {"static_url": "https://p11-sign.douyinpic.com/obj/im-resource/dice-6.png"}
                            ]
                        },
                        {
                            "display_name": "毁灭博士",
                            "static_url": "https://p3-aweme-im-img.byteimg.com/tos-cn-i-7lppr0tkux/abc.webp~tplv-7lppr0tkux-image.image",
                            "animate_url": "https://p3-aweme-im-img.byteimg.com/tos-cn-i-7lppr0tkux/def.webp~tplv-7lppr0tkux-image.image",
                            "width": 200, "height": 200, "resource_type": 2,
                            "visible_start_time": 1796961600, "visible_end_time": 1797825600
                        },
                        {
                            "display_name": "外链",
                            "animate_url": "https://evil.example/obj/im-resource/x"
                        },
                        {
                            "display_name": "",
                            "animate_url": "https://p3-sign.douyinpic.com/obj/im-resource/y"
                        }
                    ]
                },
                "cfg-other": {
                    "interactive_resources": [
                        {"display_name": "不应选中", "animate_url": "https://p3-sign.douyinpic.com/obj/im-resource/other.png"}
                    ]
                }
            }
        });
        let items = parse_interactive_stickers(&v);
        assert_eq!(items.len(), 3, "items={items:?}");
        assert_eq!(items[0].name, "续火花");
        assert!(items[0].animated);
        assert!(items[0].url.contains("animate=1"));
        assert_eq!(
            items[0].id,
            "obj/im-resource/1687263281313-ts-e7bbade781abe88ab12e706e67"
        );
        assert_eq!((items[0].width, items[0].height), (100, 100));
        assert!(items[0].variants.is_empty());

        assert_eq!(items[1].name, "摇骰子");
        assert_eq!(items[1].variants.len(), 2);
        assert!(items[1].variants[0].ends_with("dice-1.png"));
        assert!(items[1].variants[1].ends_with("dice-6.png"));

        assert_eq!(items[2].name, "毁灭博士");
        assert!(items[2].url.contains("p3-aweme-im-img.byteimg.com"));
        assert_eq!((items[2].width, items[2].height), (200, 200));
    }

    #[test]
    fn interactive_sticker_tree_walk_follows_matching_sub_nodes() {
        let v = json!({
            "decision_trees": {
                "interactive_resources": {
                    "root": {
                        "node_type": "hit_node",
                        "node_attribute": "default",
                        "node_value": "true",
                        "sub_node": [
                            {"node_type": "hit_node", "node_attribute": "app_id", "node_value": "true", "config_name": "cfg-target"},
                            {"node_type": "hit_node", "node_attribute": "app_id", "node_value": "false", "config_name": "cfg-skip"}
                        ]
                    },
                    "default_config_name": "cfg-fallback"
                }
            },
            "interactive_resource_config": {
                "cfg-target": {
                    "interactive_resources": [
                        {"display_name": "比心", "animate_url": "https://p26-sign.douyinpic.com/obj/im-resource/bixin.png"}
                    ]
                },
                "cfg-fallback": {
                    "interactive_resources": [
                        {"display_name": "回退", "animate_url": "https://p26-sign.douyinpic.com/obj/im-resource/fallback.png"}
                    ]
                }
            }
        });
        let items = parse_interactive_stickers(&v);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].name, "比心");
    }

    #[test]
    fn parses_small_emojis_and_filters_hidden_entries() {
        let v = json!({
            "status_code": 0,
            "emoji_list": [
                {
                    "origin_uri": "weixiao.png",
                    "display_name": "[微笑]",
                    "hide": 0,
                    "emoji_url": {"uri": "tos-cn-i-x/abc", "url_list": ["https://p3-pc-sign.douyinpic.com/obj/tos-cn-i-x/abc"]}
                },
                {"origin_uri": "hidden.png", "display_name": "[隐藏]", "hide": 1, "emoji_url": {"url_list": ["https://p3.douyinpic.com/obj/x"]}},
                {"origin_uri": "noname.png", "display_name": "", "hide": 0, "emoji_url": {"url_list": ["https://p3.douyinpic.com/obj/y"]}}
            ]
        });
        let items = parse_small_emojis(&v);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].id, "weixiao");
        assert_eq!(items[0].name, "[微笑]");
        assert!(items[0].url.contains("douyinpic.com/obj/"));
    }

    #[test]
    fn sticker_urls_must_be_douyin_cdn_links() {
        assert!(is_allowed_sticker_url(
            "https://p11-sign.douyinpic.com/obj/im-resource/1687263281313-ts-abc?s=im_111"
        ));
        assert!(is_allowed_sticker_url(
            "https://p3-aweme-im-img.byteimg.com/tos-cn-i-7lppr0tkux/def.webp~tplv-7lppr0tkux-image.image"
        ));
        assert!(is_allowed_sticker_url(
            "https://p3-pc-sign.douyinpic.com/obj/tos-cn-i-x/abc"
        ));
        assert!(!is_allowed_sticker_url("https://evil.example/obj/im-resource/x"));
        assert!(!is_allowed_sticker_url("javascript:alert(1)"));
        assert!(!is_allowed_sticker_url("https://p3-sign.douyinpic.com/"));
        assert!(!is_allowed_sticker_url("not a url"));
    }

    #[test]
    fn qr_lifetime_tolerates_clock_skew_and_missing_expiry() {
        let fetched = 1_798_000_000_000;
        // Normal: Douyin's expire_time is 60s after the fetch.
        assert_eq!(qr_lifetime_ms(1_798_000_060, fetched), 60_000);
        // Server clock ahead of Douyin's: raw lifetime is negative -> 60s default.
        assert_eq!(qr_lifetime_ms(1_798_000_000, fetched + 120_000), 60_000);
        // Missing expire_time -> 60s default.
        assert_eq!(qr_lifetime_ms(0, fetched), 60_000);
        // Server clock far behind Douyin's -> 60s default.
        assert_eq!(qr_lifetime_ms(1_798_009_000, fetched), 60_000);
    }

    #[test]
    fn qr_remaining_seconds_count_down_and_never_go_negative() {
        let fetched = 1_798_000_000_000;
        assert_eq!(qr_remaining_secs(fetched, 60_000, fetched), 60);
        assert_eq!(qr_remaining_secs(fetched, 60_000, fetched + 59_100), 1);
        assert_eq!(qr_remaining_secs(fetched, 60_000, fetched + 60_000), 0);
        assert_eq!(qr_remaining_secs(fetched, 60_000, fetched + 90_000), 0);
    }

    #[test]
    fn sms_body_matches_captured_official_request() {
        let data = json!({
            "encrypt_uid": "/qpdgaQ==",
            "common_params": {
                "copywriting_key": "self_secondary_verify",
                "ies_safety_diversion_tag": "mfa",
                "new_verify_flow": ""
            },
            "verify_ways": [
                { "verify_way": "mobile_sms_verify", "act_type": "22", "mobile": "189******32" }
            ]
        });
        let send = build_sms_body(&data, "mobile_sms_verify", true, "");
        assert_eq!(
            send,
            "mix_mode=1&type=3737&encrypt_uid=%2FqpdgaQ%3D%3D&verify_ticket=&copywriting_key=self_secondary_verify&ies_safety_diversion_tag=mfa&new_verify_flow=&is6Digits=1&aid=6383&std_verify_way=mobile_sms_verify&new_authn_sdk_version=1.0.0.444-web"
        );
        let validate = build_sms_body(&data, "mobile_sms_verify", false, "653091");
        assert!(validate.contains(
            "&new_verify_flow=&code=333036353c34&aid=6383&std_verify_way=mobile_sms_verify&new_authn_sdk_version=1.0.0.444-web"
        ));
        let info = qr_verify_info(&data, None).expect("verify info");
        assert!(info.sms_available);
        assert_eq!(info.sms_mobile.as_deref(), Some("189******32"));
        // Even when Douyin's 2046 advertises only SMS, the original-device QR
        // way is valid upstream and must be offered as a choice.
        assert!(info.qr_available);
        assert!(info.qr.is_none());
    }

    #[test]
    fn xor5_hex_matches_captured_code() {
        assert_eq!(xor5_hex("653091"), "333036353c34");
        assert_eq!(xor5_hex("a"), "64");
    }

    #[test]
    fn verify_qr_bodies_match_official_component_shape() {
        let data = json!({
            "encrypt_uid": "/qpdgaQ==",
            "common_params": {
                "copywriting": "{\"title\":\"登录双重验证\"}",
                "copywriting_key": "self_secondary_verify",
                "ies_safety_diversion_tag": "mfa",
                "new_verify_flow": ""
            },
            "event_params": {
                "verify_scene": "self_secondary_verify",
                "verify_reason": "self_secondary_verify"
            },
            "verify_ways": [
                { "verify_way": "mobile_sms_verify", "mobile": "189******32" },
                { "verify_way": "qr_code_verify" }
            ]
        });
        let start = build_verify_qr_start_body(&data);
        assert_eq!(
            start,
            "encrypt_uid=%2FqpdgaQ%3D%3D&verify_ticket=&copywriting_key=self_secondary_verify&ies_safety_diversion_tag=mfa&new_verify_flow=&aid=6383&verify_type=&next=https%3A%2F%2Fwww.douyin.com%2F&need_record=1&scene=secondary_verify&verify_scene=self_secondary_verify&verify_reason=self_secondary_verify&std_verify_way=qr_code_verify&source=app&new_authn_sdk_version=1.0.0.444-web"
        );
        let poll = build_verify_qr_poll_body(&data, "verify-token-123");
        assert_eq!(
            poll,
            "encrypt_uid=%2FqpdgaQ%3D%3D&verify_ticket=&copywriting_key=self_secondary_verify&ies_safety_diversion_tag=mfa&new_verify_flow=&aid=6383&token=verify-token-123&verify_type=&need_record=1&scene=secondary_verify&verify_scene=self_secondary_verify&verify_reason=self_secondary_verify&std_verify_way=qr_code_verify&new_authn_sdk_version=1.0.0.444-web"
        );
        let info = qr_verify_info(&data, None).expect("verify info");
        assert!(info.sms_available);
        assert!(info.qr_available);
    }

    #[test]
    fn verify_qr_status_aliases_are_normalized() {
        assert_eq!(normalize_verify_qr_status("1"), "new");
        assert_eq!(normalize_verify_qr_status("new"), "new");
        assert_eq!(normalize_verify_qr_status("2"), "scanned");
        assert_eq!(normalize_verify_qr_status("scanned"), "scanned");
        assert_eq!(normalize_verify_qr_status("3"), "confirmed");
        assert_eq!(normalize_verify_qr_status("confirmed"), "confirmed");
        assert_eq!(normalize_verify_qr_status("4"), "refused");
        assert_eq!(normalize_verify_qr_status("refused"), "refused");
        assert_eq!(normalize_verify_qr_status("5"), "expired");
        assert_eq!(normalize_verify_qr_status("expired"), "expired");
        assert_eq!(normalize_verify_qr_status("weird"), "unknown");
    }

    #[test]
    fn verify_qr_image_accepts_bare_base64_and_data_url() {
        let payload = base64::engine::general_purpose::STANDARD.encode([0xff, 0xd8, 0xff, 0x01]);
        let (mime, bytes) = decode_qr_image(&payload).expect("bare base64");
        assert_eq!(mime, "image/jpeg");
        assert_eq!(bytes, vec![0xff, 0xd8, 0xff, 0x01]);
        let data_url = format!("data:image/png;base64,{payload}");
        let (mime, bytes) = decode_qr_image(&data_url).expect("data url");
        assert_eq!(mime, "image/png");
        assert_eq!(bytes, vec![0xff, 0xd8, 0xff, 0x01]);
    }

    #[test]
    fn login_qr_status_aliases_are_normalized() {
        assert_eq!(normalize_login_qr_status("1"), "new");
        assert_eq!(normalize_login_qr_status("new"), "new");
        assert_eq!(normalize_login_qr_status("2"), "scanned");
        assert_eq!(normalize_login_qr_status("scanned"), "scanned");
        assert_eq!(normalize_login_qr_status("3"), "confirmed");
        assert_eq!(normalize_login_qr_status("confirmed"), "confirmed");
        assert_eq!(normalize_login_qr_status("4"), "refused");
        assert_eq!(normalize_login_qr_status("refused"), "refused");
        assert_eq!(normalize_login_qr_status("5"), "expired");
        assert_eq!(normalize_login_qr_status("expired"), "expired");
        assert_eq!(normalize_login_qr_status("weird"), "weird");
    }

    #[test]
    fn in_progress_verification_survives_login_qr_lifetime_expiry() {
        // A reload/second tab while the phone is confirming or completing 2046
        // must not replace the flow after the original QR's 60s display timer.
        assert!(qr_flow_is_active("scanned", false, 65_000));
        assert!(qr_flow_is_active("verify", false, 90_000));
        assert!(qr_flow_is_active("confirmed", false, 90_000));
        // An unscanned, no-longer-live image is replaced by a fresh flow.
        assert!(!qr_flow_is_active("new", false, 65_000));
        // The flow-wide hard timeout still applies.
        assert!(!qr_flow_is_active("verify", false, QR_FLOW_TIMEOUT_MS + 1));
    }

    #[test]
    fn verification_release_grace_is_bounded() {
        let t = 1_000_000;
        assert!(!verify_release_pending(None, t));
        assert!(verify_release_pending(Some(t), t + 1_000));
        assert!(verify_release_pending(
            Some(t),
            t + VERIFY_RELEASE_GRACE_MS - 1
        ));
        assert!(!verify_release_pending(
            Some(t),
            t + VERIFY_RELEASE_GRACE_MS
        ));
    }

    #[test]
    fn stale_login_qr_is_only_rotated_when_upstream_says_unused() {
        // The local timer says the old QR ran out, but upstream still reports
        // the user's scan: never rotate that token away.
        assert!(!should_rotate_stale_qr("new", false, 0, "scanned"));
        assert!(!should_rotate_stale_qr("new", false, 0, "verify"));
        assert!(!should_rotate_stale_qr("new", false, 0, "confirmed"));
        assert!(!should_rotate_stale_qr("new", false, 2046, ""));
        // Upstream confirms the token is still unused/expired or invalid.
        assert!(should_rotate_stale_qr("new", false, 0, "new"));
        assert!(should_rotate_stale_qr("new", false, 0, "expired"));
        assert!(should_rotate_stale_qr("expired", false, 0, "expired"));
        assert!(should_rotate_stale_qr("new", false, 2156, ""));
        // Not due yet, or already scanned/verifying: keep the current token.
        assert!(!should_rotate_stale_qr("new", true, 0, "new"));
        assert!(!should_rotate_stale_qr("scanned", false, 0, "new"));
        assert!(!should_rotate_stale_qr("verify", false, 0, "new"));
    }

    #[test]
    fn douyin_error_code_7_holds_rate_limit_for_a_bounded_window() {
        let t = 1_000_000;
        assert!(!rate_limit_active(None, t));
        assert!(rate_limit_active(Some(t), t));
        assert!(rate_limit_active(Some(t), t + QR_RATE_LIMIT_HOLD_MS - 1));
        // A clock that went backwards must not extend the notice forever.
        assert!(!rate_limit_active(Some(t), t - 1));
        assert!(!rate_limit_active(Some(t), t + QR_RATE_LIMIT_HOLD_MS));
        // Backing off by less than the normal in-between window would keep
        // hammering the throttled endpoint; the extra delay must be real.
        assert!(QR_RATE_LIMIT_POLL_DELAY_MS >= QR_POLL_INTERVAL_MS);
    }

    #[test]
    fn rate_limit_backoff_doubles_per_consecutive_throttle_and_caps() {
        assert_eq!(rate_limit_backoff_ms(0), QR_RATE_LIMIT_POLL_DELAY_MS);
        assert_eq!(rate_limit_backoff_ms(1), QR_RATE_LIMIT_POLL_DELAY_MS);
        assert_eq!(rate_limit_backoff_ms(2), QR_RATE_LIMIT_POLL_DELAY_MS * 2);
        assert_eq!(rate_limit_backoff_ms(3), QR_RATE_LIMIT_POLL_DELAY_MS * 4);
        assert_eq!(rate_limit_backoff_ms(4), QR_RATE_LIMIT_MAX_DELAY_MS);
        assert_eq!(rate_limit_backoff_ms(99), QR_RATE_LIMIT_MAX_DELAY_MS);
    }

    #[test]
    fn login_throttle_text_recognizes_douyin_messages() {
        assert!(is_login_throttle_text("访问太频繁，请稍后再试"));
        assert!(is_login_throttle_text("操作过于频繁"));
        assert!(is_login_throttle_text("登录尝试次数过多，请稍后再试"));
        assert!(is_login_throttle_text("Too many requests, try again later"));
        assert!(is_login_throttle_text("rate limit exceeded"));
        assert!(!is_login_throttle_text("密码错误"));
        assert!(!is_login_throttle_text(""));
    }

    #[test]
    fn passport_reply_parses_wrapped_and_flat_sms_shapes() {
        let send_ok = json!({
            "data": { "error_code": 0, "description": "", "retry_after": 45 },
            "message": "success"
        });
        assert_eq!(passport_reply_code(&send_ok), 0);
        assert_eq!(passport_reply_retry_after(&send_ok), Some(45));

        let login_err = json!({
            "data": { "error_code": 10005, "description": "验证码错误" },
            "message": "error"
        });
        assert_eq!(passport_reply_code(&login_err), 10005);
        assert_eq!(passport_reply_description(&login_err), "验证码错误");
        assert_eq!(passport_reply_retry_after(&login_err), None);

        let flat = json!({ "error_code": 2046, "description": "需要二次验证" });
        assert_eq!(passport_reply_code(&flat), 2046);
        assert_eq!(passport_reply_description(&flat), "需要二次验证");

        // Without a numeric status, only an explicit success message counts.
        assert_eq!(passport_reply_code(&json!({ "data": {} })), -1);
        assert_eq!(passport_reply_code(&json!({ "data": {}, "message": "error" })), -1);
        assert_eq!(passport_reply_code(&Value::Null), -1);
        assert_eq!(passport_reply_retry_after(&json!({ "data": { "retry_after": 0 } })), None);
        assert_eq!(passport_reply_retry_after(&json!({ "data": { "retry_after": 9999 } })), None);
    }

    #[test]
    fn passport_reply_accepts_success_message_without_numeric_status() {
        // The primary-login SMS endpoints can report success without an
        // error_code/status_code field. The SMS has already been sent here;
        // treating this as a failure would discard the login flow.
        let send_ok = json!({
            "data": {
                "log_id": "log-1",
                "mobile": "138****8000",
                "mobile_ticket": "ticket-1",
                "retry_time": 37
            },
            "message": "success"
        });
        assert_eq!(passport_reply_code(&send_ok), 0);
        assert_eq!(passport_reply_retry_after(&send_ok), Some(37));

        let login_ok = json!({ "data": { "user_id": "10001" }, "message": "success" });
        assert_eq!(passport_reply_code(&login_ok), 0);

        // An explicit failure always wins, even if the envelope claims success.
        let rejected = json!({
            "data": {
                "error_code": 1203,
                "description": "错误次数过多或验证码过期，请稍后重试",
                "mobile_ticket": "ticket-1"
            },
            "message": "error"
        });
        assert_eq!(passport_reply_code(&rejected), 1203);
        assert_eq!(passport_reply_description(&rejected), "错误次数过多或验证码过期，请稍后重试");
        let contradictory = json!({
            "data": { "error_code": 2156 },
            "message": "success"
        });
        assert_eq!(passport_reply_code(&contradictory), 2156);

        assert_eq!(
            passport_reply_retry_after(&json!({ "data": { "retry_time": "45" } })),
            Some(45)
        );
        assert_eq!(passport_reply_retry_after(&json!({ "retry_time": "60" })), Some(60));
        assert_eq!(passport_reply_retry_after(&json!({ "data": { "retry_time": 0 } })), None);
    }

    #[test]
    fn rate_limited_snapshot_exposes_flag_and_replaces_description() {
        let now = now_ms();
        let mut flow = QrFlow {
            jar: Arc::new(Jar::default()),
            dy: reqwest::Client::new(),
            device: Device {
                s_v_web_id: "verify_test".to_string(),
                ttwid: None,
            },
            token: "token".to_string(),
            expire_time: 0,
            fetched_at_ms: now,
            lifetime_ms: 60_000,
            status: "new".to_string(),
            description: String::new(),
            last_checked_ms: now,
            started_at_ms: now,
            qr_serial: 1,
            cookie_domains: BTreeMap::new(),
            account: None,
            verify: VerifyState::default(),
            rate_limited_at_ms: Some(now),
            rate_limit_streak: 0,
        };

        let limited = flow.snapshot();
        assert!(limited.rate_limited);
        assert_eq!(limited.description, QR_RATE_LIMIT_NOTICE);
        let json = serde_json::to_value(&limited).expect("snapshot json");
        assert_eq!(json["rate_limited"], serde_json::Value::Bool(true));
        assert_eq!(json["description"], serde_json::Value::String(QR_RATE_LIMIT_NOTICE.to_string()));

        // Once the hold window is over the normal description comes back and
        // the waiting UI can resume on its own.
        flow.rate_limited_at_ms = Some(now - QR_RATE_LIMIT_HOLD_MS);
        flow.description = "ordinary".to_string();
        let recovered = flow.snapshot();
        assert!(!recovered.rate_limited);
        assert_eq!(recovered.description, "ordinary");
        let json = serde_json::to_value(&recovered).expect("snapshot json");
        assert_eq!(json["rate_limited"], serde_json::Value::Bool(false));
    }

    #[test]
    fn verify_replay_keeps_original_signed_request_on_retry_answers() {
        let now = now_ms();
        let mut flow = QrFlow {
            jar: Arc::new(Jar::default()),
            dy: reqwest::Client::new(),
            device: Device {
                s_v_web_id: "verify_test".to_string(),
                ttwid: None,
            },
            token: "token".to_string(),
            expire_time: 0,
            fetched_at_ms: now,
            lifetime_ms: 60_000,
            status: "verify".to_string(),
            description: String::new(),
            last_checked_ms: now,
            started_at_ms: now,
            qr_serial: 1,
            cookie_domains: BTreeMap::new(),
            account: None,
            verify: VerifyState::default(),
            rate_limited_at_ms: None,
            rate_limit_streak: 0,
        };
        let signed = SignedQrCheck {
            url: "https://www.douyin.com/passport/web/check_qrconnect/?sign=orig".to_string(),
            body: "need_logo=false&token=q".to_string(),
        };
        let decision = json!({
            "biz_params": { "passport_mfa_retry_tag": "1" },
            "encrypt_uid": "uid"
        });
        remember_verify_replay(&mut flow.verify, &signed, &decision, false);
        let stored = flow.verify.replay.clone().expect("replay stored");
        assert_eq!(stored.url, signed.url);
        assert_eq!(stored.body, signed.body);
        assert_eq!(stored.biz_params["passport_mfa_retry_tag"], "1");

        // A replay that still got 2046 must not replace the stored original
        // signed request; it only refreshes the decision's biz_params.
        let retry = SignedQrCheck {
            url: "https://www.douyin.com/passport/web/check_qrconnect/?sign=orig&a_bogus=new".to_string(),
            body: "need_logo=false&token=q&passport_mfa_retry_tag=1&std_verify_way=qr_code_verify".to_string(),
        };
        let refreshed = json!({ "biz_params": { "passport_mfa_retry_tag": "2" } });
        remember_verify_replay(&mut flow.verify, &retry, &refreshed, true);
        let stored = flow.verify.replay.clone().expect("replay kept");
        assert_eq!(stored.url, signed.url);
        assert_eq!(stored.body, signed.body);
        assert_eq!(stored.biz_params["passport_mfa_retry_tag"], "2");

        // A fresh (non-replay) 2046 supersedes the stored request.
        let fresh = SignedQrCheck {
            url: "https://www.douyin.com/passport/web/check_qrconnect/?sign=fresh".to_string(),
            body: "need_logo=false&token=q2".to_string(),
        };
        remember_verify_replay(&mut flow.verify, &fresh, &decision, false);
        let stored = flow.verify.replay.clone().expect("fresh replay stored");
        assert_eq!(stored.url, fresh.url);
        assert_eq!(stored.body, fresh.body);
        assert_eq!(stored.biz_params["passport_mfa_retry_tag"], "1");
    }

}
