//! Douyin web protocol integration: QR / password login, session persistence
//! and real message sending through the local signature sidecar.
//!
//! Ported from the verified probe in `src/bin/probe.rs`.

pub mod proto;
pub mod signer;

use crate::config::Config;
use crate::infrastructure::db::{Db, DouyinSessionRow, StoredDouyinSession};
use crate::common::error::ApiError;
use crate::domain::models::{DouyinAccount, Spark, SparkMessage};
use crate::common::util::{now_ms, now_secs};
use anyhow::{Context, Result, anyhow, bail};
use base64::Engine;
use reqwest::cookie::{CookieStore, Jar};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use signer::{Health, Signer};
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
pub struct QrSnapshot {
    pub status: String,
    pub description: String,
    /// Unix seconds.
    pub expires_at: u64,
    pub qr_serial: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account: Option<DouyinAccount>,
}

struct QrFlow {
    jar: Arc<Jar>,
    dy: reqwest::Client,
    device: Device,
    token: String,
    expire_time: u64,
    status: String,
    description: String,
    last_checked_ms: i64,
    started_at_ms: i64,
    qr_serial: u64,
    cookie_domains: BTreeMap<String, String>,
    account: Option<DouyinAccount>,
}

impl QrFlow {
    fn snapshot(&self) -> QrSnapshot {
        QrSnapshot {
            status: self.status.clone(),
            description: self.description.clone(),
            expires_at: self.expire_time,
            qr_serial: self.qr_serial,
            account: self.account.clone(),
        }
    }
}

#[derive(Clone)]
struct QrHandle {
    flow: Arc<AsyncMutex<QrFlow>>,
    png: Arc<StdMutex<Vec<u8>>>,
}

#[derive(Clone)]
pub struct DouyinCtx {
    pub cfg: Arc<Config>,
    pub db: Db,
    pub signer: Signer,
    http: reqwest::Client,
    device: Arc<AsyncMutex<Option<Device>>>,
    flows: Arc<StdMutex<HashMap<String, QrHandle>>>,
    start_locks: Arc<StdMutex<HashMap<String, Arc<AsyncMutex<()>>>>>,
    sticker_cache: Arc<StdMutex<Option<(i64, Vec<StickerItem>)>>>,
    emoji_cache: Arc<StdMutex<Option<(i64, Vec<SmallEmoji>)>>>,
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
            start_locks: Arc::new(StdMutex::new(HashMap::new())),
            sticker_cache: Arc::new(StdMutex::new(None)),
            emoji_cache: Arc::new(StdMutex::new(None)),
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
        let jar = Arc::new(jar_from_stored(&row.session));
        let device: Device = serde_json::from_str(&row.device_json).unwrap_or_else(|_| Device {
            s_v_web_id: jar_cookie(&jar, "s_v_web_id").unwrap_or_default(),
            ttwid: None,
        });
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
        Ok((jar, device, dy))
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

    /// One page of message history in a conversation (older pages via cursor).
    #[allow(clippy::too_many_arguments)]
    pub async fn chat_messages(
        &self,
        user_id: &str,
        conversation_id: &str,
        conversation_type: u32,
        short_id: u64,
        cursor: u64,
        limit: usize,
    ) -> std::result::Result<proto::MessagePage, DouyinError> {
        let row = self.load_real_session(user_id).await?;
        let ua = self.signer_ua().await;
        let (_jar, _device, dy) = self.stored_client(&row, &ua)?;
        proto::im_fetch_messages(
            &dy,
            &ua,
            &self.cfg.douyin_imapi_base,
            conversation_id,
            conversation_type,
            short_id,
            cursor,
            limit,
        )
        .await
        .map_err(Self::map_im_error)
    }

    /// Marks a conversation read up to `read_index` on Douyin's IM server.
    pub async fn mark_chat_read(
        &self,
        user_id: &str,
        conversation_id: &str,
        conversation_type: u32,
        short_id: u64,
        read_index: u64,
    ) -> std::result::Result<(), DouyinError> {
        let row = self.load_real_session(user_id).await?;
        let ua = self.signer_ua().await;
        let (_jar, _device, dy) = self.stored_client(&row, &ua)?;
        proto::im_mark_read(
            &dy,
            &ua,
            &self.cfg.douyin_imapi_base,
            conversation_id,
            short_id,
            conversation_type,
            read_index,
            1,
        )
        .await
        .map_err(Self::map_im_error)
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
        let active = matches!(flow.status.as_str(), "new" | "scanned" | "confirmed")
            && flow.expire_time > now_secs() as u64
            && now_ms_value - flow.started_at_ms <= QR_FLOW_TIMEOUT_MS;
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
            status: "new".to_string(),
            description: String::new(),
            last_checked_ms: now,
            started_at_ms: now,
            qr_serial: serial,
            cookie_domains: domains,
            account: None,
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
        let mut flow = flow_arc.lock().await;
        let now = now_ms();
        if matches!(
            flow.status.as_str(),
            "done" | "error" | "expired" | "timeout"
        ) {
            return Ok(Some(flow.snapshot()));
        }
        if now - flow.last_checked_ms < QR_POLL_INTERVAL_MS {
            return Ok(Some(flow.snapshot()));
        }
        if now - flow.started_at_ms > QR_FLOW_TIMEOUT_MS {
            flow.status = "timeout".to_string();
            flow.description = "等待扫码超时".to_string();
            return Ok(Some(flow.snapshot()));
        }
        flow.last_checked_ms = now;

        let dy = flow.dy.clone();
        let jar = flow.jar.clone();
        let device = flow.device.clone();
        let token = flow.token.clone();
        match check_once(&dy, &self.signer, &jar, &device, &token).await {
            Ok((out, captured)) => {
                // The flow may have been cancelled or replaced while the
                // upstream request was in flight; never apply stale results.
                if !self.is_current_flow(user_id, &flow_arc) {
                    return Ok(None);
                }
                merge_cookie_domains(&mut flow.cookie_domains, captured);
                if out.error_code == 0 {
                    match out.status.as_str() {
                        "new" => {
                            flow.status = "new".to_string();
                            flow.description = out.description;
                        }
                        "scanned" => {
                            flow.status = "scanned".to_string();
                            flow.description = out.description;
                        }
                        "confirmed" => {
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
                                }
                                Err(err) => {
                                    tracing::warn!(error = %err, "qr login finish failed");
                                    flow.status = "error".to_string();
                                    flow.description = format!("完成登录失败：{err}");
                                }
                            }
                        }
                        "expired" => {
                            flow.status = "expired".to_string();
                            flow.description = if out.description.is_empty() {
                                "二维码已过期".to_string()
                            } else {
                                out.description
                            };
                        }
                        other => {
                            flow.status = "error".to_string();
                            flow.description = format!("未知的扫码状态：{other}");
                        }
                    }
                } else if out.error_code == 2156 || out.error_code == 2046 {
                    flow.status = "expired".to_string();
                    flow.description = if out.description.is_empty() {
                        "二维码已过期，请刷新".to_string()
                    } else {
                        out.description
                    };
                } else if out.error_code == 7 {
                    // Polling too fast: slow down.
                    flow.last_checked_ms = now_ms() + 2000;
                } else {
                    flow.status = "error".to_string();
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
                    flow.description = "抖音签名服务异常，请确认 signature sidecar 已启动".to_string();
                } else {
                    tracing::warn!(error = %err, "qr poll failed (will retry)");
                }
            }
        }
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

    pub fn cancel_qr(&self, user_id: &str) {
        let mut map = self.flows.lock().unwrap_or_else(|p| p.into_inner());
        map.remove(user_id);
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

        let (who, profile) = match whoami(dy).await {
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
        let (who, profile_ok) = match whoami(&dy).await {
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
) -> Result<(CheckOutcome, Vec<(String, String)>)> {
    let signed = signer.check_qrconnect(&device.s_v_web_id, token).await?;
    let mut req = dy
        .post(&signed.url)
        .header("accept", "application/json, text/plain, */*")
        .header("referer", REFERER)
        .header("content-type", "application/x-www-form-urlencoded")
        .header("web-sdk-version", "1");
    if let Some(csrf) = jar_cookie(jar, "passport_csrf_token") {
        req = req.header("x-tt-passport-csrf-token", csrf);
    }
    let resp = req
        .body(signed.body)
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
            status: d["status"].as_str().unwrap_or("").to_string(),
            description: d["description"].as_str().unwrap_or("").to_string(),
            redirect_url: d["redirect_url"].as_str().map(str::to_string),
        },
        captured,
    ))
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

const PROFILE_SELF_URL: &str =
    "https://www.douyin.com/aweme/v1/web/user/profile/self/?device_platform=webapp&aid=6383&channel=channel_pc_web";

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

async fn fetch_profile_self(dy: &reqwest::Client) -> Option<SelfProfile> {
    let resp = dy
        .get(PROFILE_SELF_URL)
        .header("accept", "application/json, text/plain, */*")
        .header("referer", "https://www.douyin.com/")
        .send()
        .await
        .ok()?;
    let text = resp.text().await.ok()?;
    let v: Value = serde_json::from_str(&text).ok()?;
    parse_profile_self(&v)
}

async fn whoami(dy: &reqwest::Client) -> Result<WhoResult> {
    let resp = dy
        .get("https://www.douyin.com/passport/account/info/v2/")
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
    let (nickname, douyin_id, avatar) = match fetch_profile_self(dy).await {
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
}
