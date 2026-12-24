//! Douyin web IM protobuf helpers: chat list, message history, read receipts
//! and text sending through `imapi.douyin.com`.
//!
//! The request envelope and send flow are ported from the verified probe in
//! `src/bin/probe.rs`; the read endpoints were captured from the web chat page
//! (cmds 2043 / 301 / 2002 / 608).

use anyhow::{Context, Result, anyhow, bail};
use base64::Engine;
use rand::Rng;
use reqwest::cookie::Jar;
use serde::Serialize;
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicU64, Ordering};

use super::signer::Signer;
use super::{Device, jar_cookie, jar_cookie_header, sec_ch_ua};
use crate::common::util::{hex_lower, now_ms};

pub const DEFAULT_IMAPI: &str = "https://imapi.douyin.com";

/// Chrome sends cookies in creation order; replay that wire order so the
/// Cookie header looks identical to the browser's.
const BROWSER_COOKIE_ORDER: &[&str] = &[
    "passport_csrf_token", "passport_csrf_token_default", "bd_ticket_guard_regenerate_keys_time",
    "bd_ticket_guard_client_web_domain", "s_v_web_id", "n_mh", "is_staff_user", "has_biz_token",
    "enter_pc_once", "web_sign_token", "UIFID_TEMP", "gfkadpd", "hevc_supported",
    "bd_ticket_guard_core_version", "dy_swidth", "dy_sheight", "_bd_ticket_crypt_doamin",
    "__security_server_data_status", "strategyABtestKey", "fpk1", "fpk2", "UIFID", "is_dash_user",
    "bd-ticket-guard-request-tlb-group", "__ac_nonce", "__ac_signature", "SelfTabRedDotControl",
    "ttwid", "passport_auth_status", "passport_auth_status_ss", "d_ticket", "passport_mfa_token",
    "passport_assist_user", "uid_tt", "uid_tt_ss", "sid_tt", "sessionid", "sessionid_ss",
    "bd_ticket_guard_server_data", "bd_ticket_guard_web_domain",
    "__security_mc_1_s_sdk_sign_data_key_web_protect", "__security_mc_1_s_sdk_cert_key",
    "__security_mc_1_s_sdk_crypt_sdk", "_bd_ticket_crypt_cookie", "sid_guard", "session_tlb_tag",
    "sid_ucp_v1", "ssid_ucp_v1", "is_dbsc", "x_tt_token", "FOLLOW_LIVE_POINT_INFO",
    "publish_badge_show_info", "IsDouyinActive", "home_can_add_dy_2_desktop", "bd_ticket_guide_tool",
    "sdk_source_info", "bit_env", "gulu_source_res", "passport_auth_mix_state", "douyin.com",
    "device_web_cpu_core", "device_web_memory_size", "architecture", "is_support_rtm_web_ts",
    "stream_recommend_feed_params", "odin_tt", "bd-web-sign-page-guard", "biz_trace_id", "bdtg_rcpt",
];

/// Reorder a Cookie header's `k=v` pairs to match Chrome's creation order.
pub fn ordered_cookie_header(raw: &str) -> String {
    let pairs: Vec<(&str, &str)> = raw
        .split(';')
        .filter_map(|part| {
            let p = part.trim();
            if p.is_empty() {
                return None;
            }
            match p.split_once('=') {
                Some((k, v)) => Some((k.trim(), v)),
                None => Some((p, "")),
            }
        })
        .collect();
    let rank = |name: &str| -> usize {
        BROWSER_COOKIE_ORDER
            .iter()
            .position(|n| *n == name)
            .unwrap_or(usize::MAX)
    };
    let mut indexed: Vec<(usize, usize, (&str, &str))> = pairs
        .into_iter()
        .enumerate()
        .map(|(i, (k, v))| (rank(k), i, (k, v)))
        .collect();
    indexed.sort_by_key(|(r, i, _)| (*r, *i));
    indexed
        .into_iter()
        .map(|(_, _, (k, v))| {
            if v.is_empty() {
                k.to_string()
            } else {
                format!("{k}={v}")
            }
        })
        .collect::<Vec<_>>()
        .join("; ")
}

/// Like a fresh page load of the official SDK: request ids start around 10001
/// and increase by one per packet.
static IM_SEQ: AtomicU64 = AtomicU64::new(10000);
fn next_seq() -> u64 {
    IM_SEQ.fetch_add(1, Ordering::Relaxed) + 1
}

pub fn pb_varint(mut n: u64) -> Vec<u8> {
    let mut out = Vec::new();
    loop {
        let b = (n & 0x7f) as u8;
        n >>= 7;
        if n == 0 {
            out.push(b);
            return out;
        }
        out.push(b | 0x80);
    }
}

pub fn pb_uint(field: u64, n: u64) -> Vec<u8> {
    let mut out = pb_varint((field << 3) | 0);
    out.extend(pb_varint(n));
    out
}

pub fn pb_bytes(field: u64, bytes: &[u8]) -> Vec<u8> {
    let mut out = pb_varint((field << 3) | 2);
    out.extend(pb_varint(bytes.len() as u64));
    out.extend_from_slice(bytes);
    out
}

pub fn pb_str(field: u64, s: &str) -> Vec<u8> {
    pb_bytes(field, s.as_bytes())
}

fn read_varint(buf: &[u8]) -> Option<(u64, usize)> {
    let mut v = 0u64;
    let mut shift = 0u32;
    for (i, &b) in buf.iter().enumerate() {
        if shift >= 64 {
            return None;
        }
        v |= ((b & 0x7f) as u64) << shift;
        if b & 0x80 == 0 {
            return Some((v, i + 1));
        }
        shift += 7;
    }
    None
}

#[derive(Clone, Copy, Debug)]
pub enum PbVal<'a> {
    Varint(u64),
    Bytes(&'a [u8]),
}

pub fn pb_parse(buf: &[u8]) -> Option<Vec<(u64, PbVal<'_>)>> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < buf.len() {
        let (tag, n) = read_varint(&buf[i..])?;
        i += n;
        let field = tag >> 3;
        if field == 0 {
            return None;
        }
        match tag & 7 {
            0 => {
                let (v, n) = read_varint(&buf[i..])?;
                i += n;
                out.push((field, PbVal::Varint(v)));
            }
            1 => {
                if i + 8 > buf.len() {
                    return None;
                }
                i += 8;
            }
            2 => {
                let (len, n) = read_varint(&buf[i..])?;
                i += n;
                let len = len as usize;
                if i + len > buf.len() {
                    return None;
                }
                out.push((field, PbVal::Bytes(&buf[i..i + len])));
                i += len;
            }
            5 => {
                if i + 4 > buf.len() {
                    return None;
                }
                i += 4;
            }
            _ => return None,
        }
    }
    Some(out)
}

fn pb_get<'a>(fields: &[(u64, PbVal<'a>)], num: u64) -> Option<PbVal<'a>> {
    fields
        .iter()
        .find(|(f, _)| *f == num)
        .map(|(_, v)| *v)
}

fn pb_get_bytes<'a>(fields: &[(u64, PbVal<'a>)], num: u64) -> Option<&'a [u8]> {
    match pb_get(fields, num) {
        Some(PbVal::Bytes(b)) => Some(b),
        _ => None,
    }
}

fn pb_get_all_bytes<'a>(fields: &[(u64, PbVal<'a>)], num: u64) -> Vec<&'a [u8]> {
    fields
        .iter()
        .filter_map(|(f, v)| match (f, v) {
            (f, PbVal::Bytes(b)) if *f == num => Some(*b),
            _ => None,
        })
        .collect()
}

fn pb_get_uint(fields: &[(u64, PbVal<'_>)], num: u64) -> Option<u64> {
    match pb_get(fields, num) {
        Some(PbVal::Varint(v)) => Some(v),
        _ => None,
    }
}

fn pb_get_string(fields: &[(u64, PbVal<'_>)], num: u64) -> Option<String> {
    pb_get_bytes(fields, num).map(|b| String::from_utf8_lossy(b).to_string())
}

fn gen_uuid() -> String {
    const HEX: &[u8] = b"0123456789abcdef";
    let mut rng = rand::rng();
    let mut h: Vec<char> = (0..32)
        .map(|_| HEX[rng.random_range(0..HEX.len())] as char)
        .collect();
    h[12] = '4';
    h[16] = ['8', '9', 'a', 'b'][rng.random_range(0..4)];
    let s: String = h.into_iter().collect();
    format!(
        "{}-{}-{}-{}-{}",
        &s[0..8],
        &s[8..12],
        &s[12..16],
        &s[16..20],
        &s[20..32]
    )
}

/// Outer request envelope of the current web IM SDK (protobuf, not JSON).
#[allow(clippy::too_many_arguments)]
fn im_envelope(
    cmd: u64,
    seq: u64,
    body_field: u64,
    body: &[u8],
    identity: Option<&(String, String)>,
    f6: u64,
    ua: &str,
) -> Vec<u8> {
    let mut o = Vec::new();
    o.extend(pb_uint(1, cmd));
    o.extend(pb_uint(2, seq));
    o.extend(pb_bytes(3, b""));
    o.extend(pb_bytes(4, b""));
    o.extend(pb_uint(5, 3));
    o.extend(pb_uint(6, f6));
    o.extend(pb_bytes(7, b""));
    let mut req_body = Vec::new();
    req_body.extend(pb_bytes(body_field, body));
    o.extend(pb_bytes(8, &req_body));
    o.extend(pb_bytes(9, b"0"));
    o.extend(pb_bytes(10, b""));
    o.extend(pb_str(11, "douyin_pc"));
    o.extend(pb_bytes(12, b""));
    o.extend(pb_bytes(13, b""));
    o.extend(pb_bytes(14, b"0"));

    let mut headers: Vec<(&str, String)> = Vec::new();
    headers.push(("aid", "6383".to_string()));
    headers.push(("app_name", "douyin_pc".to_string()));
    headers.push(("flow-tag", "new".to_string()));
    if let Some((token, device_id)) = identity {
        headers.push(("id_token_abtest_group", "0".to_string()));
        headers.push((
            "identity_security_token",
            serde_json::json!({ "token": token }).to_string(),
        ));
        headers.push(("identity_security_aid", String::new()));
        headers.push(("identity_security_device_id", device_id.clone()));
    }
    let ua_tail = ua.strip_prefix("Mozilla/").unwrap_or(ua);
    for (k, v) in [
        ("session_aid", "6383"),
        ("session_did", "0"),
        ("priority_region", "cn"),
        ("user_agent", ua),
        ("cookie_enabled", "true"),
        ("browser_language", "zh-CN"),
        ("browser_platform", "Win32"),
        ("browser_name", "Mozilla"),
        ("browser_version", ua_tail),
        ("browser_online", "true"),
        ("screen_width", "1440"),
        ("screen_height", "900"),
        ("referer", ""),
        ("timezone_name", "Asia/Shanghai"),
        ("deviceId", "0"),
        ("is-retry", "0"),
    ] {
        headers.push((k, v.to_string()));
    }
    for (k, v) in &headers {
        let entry = [pb_str(1, k), pb_str(2, v)].concat();
        o.extend(pb_bytes(15, &entry));
    }
    o.extend(pb_uint(18, 1));
    o.extend(pb_str(21, "douyin_web"));
    o.extend(pb_str(22, "web_sdk"));
    o
}

// ---------------------------------------------------------------------------
// IM RPC transport
// ---------------------------------------------------------------------------

/// Why an IM read/write call did not succeed. Rejections are expected upstream
/// answers (expired session, missing conversation, verification); transport
/// errors are network/protocol failures.
#[derive(Debug)]
pub enum ImError {
    SessionExpired,
    Rejected(String),
    Transport(anyhow::Error),
}

impl std::fmt::Display for ImError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ImError::SessionExpired => write!(f, "抖音登录已失效，请重新登录"),
            ImError::Rejected(m) => write!(f, "{m}"),
            ImError::Transport(e) => write!(f, "{e:#}"),
        }
    }
}

impl std::error::Error for ImError {}

impl From<anyhow::Error> for ImError {
    fn from(value: anyhow::Error) -> Self {
        Self::Transport(value)
    }
}

impl From<reqwest::Error> for ImError {
    fn from(value: reqwest::Error) -> Self {
        Self::Transport(value.into())
    }
}

impl From<serde_json::Error> for ImError {
    fn from(value: serde_json::Error) -> Self {
        Self::Transport(value.into())
    }
}

struct ImReply {
    uid: Option<u64>,
    body: Vec<u8>,
}

/// Decode the web IM response envelope:
/// `{ 3: status_code, 4: "OK" | error_desc, 6: ResponseBody, 13: my_uid }`,
/// where ResponseBody carries the command-specific field `cmd`.
fn decode_reply(bytes: &[u8], cmd: u64) -> Option<(u64, String, Option<u64>, Vec<u8>)> {
    let top = pb_parse(bytes)?;
    let status = pb_get_uint(&top, 3).unwrap_or(0);
    let message = pb_get_string(&top, 4).unwrap_or_default();
    let uid = pb_get_uint(&top, 13).filter(|v| *v != 0);
    let mut body = Vec::new();
    if let Some(rb) = pb_get_bytes(&top, 6) {
        if let Some(rbf) = pb_parse(rb) {
            if let Some((_, PbVal::Bytes(b))) = rbf.iter().find(|(f, _)| *f == cmd) {
                body = b.to_vec();
            }
        }
    }
    Some((status, message, uid, body))
}

/// One IM command over HTTP protobuf. `cmd` is the command id used in the
/// envelope; `body_field` is the matching `RequestBody` field number (they are
/// equal except for `MARK_CONVERSATION_READ_V3`, 2002 -> 604).
#[allow(clippy::too_many_arguments)]
async fn im_call(
    dy: &reqwest::Client,
    ua: &str,
    imapi: &str,
    path: &str,
    cmd: u64,
    body_field: u64,
    body: &[u8],
    inbox_type: u64,
) -> std::result::Result<ImReply, ImError> {
    let payload = im_envelope(cmd, next_seq(), body_field, body, None, inbox_type, ua);
    let url = format!("{}{}", imapi.trim_end_matches('/'), path);
    let resp = dy
        .post(&url)
        .header("accept", "application/x-protobuf")
        .header("content-type", "application/x-protobuf")
        .header("referer", "https://www.douyin.com/")
        .body(payload)
        .send()
        .await
        .map_err(|e| ImError::Transport(anyhow::Error::new(e).context("request imapi")))?;
    if let Some(v) = resp.headers().get("x-vc-bdturing-parameters") {
        if !v.is_empty() {
            return Err(ImError::Rejected(
                "抖音要求完成安全验证，请稍后在抖音网页版完成验证后再试".to_string(),
            ));
        }
    }
    let status = resp.status();
    let bytes = resp
        .bytes()
        .await
        .map_err(|e| ImError::Transport(anyhow::Error::new(e)))?;
    if status.as_u16() == 401 {
        return Err(ImError::SessionExpired);
    }
    if !status.is_success() {
        return Err(ImError::Rejected(format!("抖音接口返回 HTTP {status}")));
    }
    if bytes.is_empty() {
        return Ok(ImReply {
            uid: None,
            body: Vec::new(),
        });
    }
    let Some((status_code, message, uid, body)) = decode_reply(&bytes, cmd) else {
        return Err(ImError::Transport(anyhow!(
            "抖音 IM 返回非 protobuf 响应（HTTP {status}，{} 字节）",
            bytes.len()
        )));
    };
    if status_code == 8 {
        return Err(ImError::SessionExpired);
    }
    if status_code != 0 {
        return Err(ImError::Rejected(if message.is_empty() || message == "OK" {
            format!("抖音 IM 请求失败（status={status_code}）")
        } else {
            format!("抖音 IM 请求失败：{message}（status={status_code}）")
        }));
    }
    Ok(ImReply { uid, body })
}

// ---------------------------------------------------------------------------
// Conversation / message decoding
// ---------------------------------------------------------------------------

/// One conversation as shown in the chat list.
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ChatSummary {
    pub conversation_id: String,
    /// 1 = direct chat, 2 = group chat.
    pub conversation_type: u32,
    /// 64-bit id kept as a decimal string so JS never rounds it.
    pub conversation_short_id: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avatar: Option<String>,
    pub is_group: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub peer_uid: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub peer_sec_uid: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_message: Option<String>,
    pub last_message_time: i64,
    /// Highest message index in the conversation (decimal string), used when
    /// marking the conversation read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_message_index: Option<String>,
    pub unread_count: u64,
    pub inbox_type: u32,
    /// Current 火花 (mutual daily-chat streak) in days; 0 when there is none or it lapsed.
    pub streak_days: u32,
    /// Unix ms at which the current streak lapses unless both sides chat again.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub streak_expires_at: Option<i64>,
    #[serde(skip)]
    pub ticket: Option<String>,
}

/// One message in a conversation.
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ChatMessage {
    pub server_message_id: String,
    /// `index_in_conversation` (decimal string) — the cursor unit.
    pub index: String,
    pub sender_uid: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sender_sec_uid: Option<String>,
    pub message_type: i32,
    pub text: String,
    /// Unix milliseconds.
    pub time: i64,
    pub is_mine: bool,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct MessagePage {
    pub messages: Vec<ChatMessage>,
    pub next_cursor: String,
    pub has_more: bool,
}

struct ParsedInitPage {
    chats: Vec<ChatSummary>,
    has_more: bool,
    next_cursor: Option<u64>,
}

#[derive(Clone, Debug)]
struct Participant {
    uid: u64,
    alias: String,
    sec_uid: String,
}

struct DecodedMessage {
    view: ChatMessage,
    index_v1: Option<u64>,
    index_v2: Option<u64>,
}

fn decode_participant(raw: &[u8]) -> Option<Participant> {
    let fields = pb_parse(raw)?;
    let uid = pb_get_uint(&fields, 1).unwrap_or(0);
    let alias = pb_get_string(&fields, 4).unwrap_or_default();
    let sec_uid = pb_get_string(&fields, 5).unwrap_or_default();
    Some(Participant {
        uid,
        alias,
        sec_uid,
    })
}

fn parse_map_entry(raw: &[u8]) -> Option<(String, String)> {
    let fields = pb_parse(raw)?;
    let key = pb_get_string(&fields, 1)?;
    let value = pb_get_string(&fields, 2).unwrap_or_default();
    Some((key, value))
}

fn peer_from_conversation_id(cid: &str, my_uid: Option<u64>) -> Option<String> {
    let parts: Vec<&str> = cid.split(':').collect();
    if parts.len() >= 4 && parts[0] == "0" && parts[1] == "1" {
        let a = parts[2];
        let b = parts[3];
        if a == b {
            return Some(a.to_string());
        }
        if let Some(me) = my_uid.map(|u| u.to_string()) {
            if a == me {
                return Some(b.to_string());
            }
            if b == me {
                return Some(a.to_string());
            }
        }
        return Some(b.to_string());
    }
    None
}

fn truncate_chars(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut out: String = text.chars().take(max).collect();
    out.push('…');
    out
}

fn str_field<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or("").trim()
}

/// Turn a message's JSON `content` into the one-line preview shown in chat
/// lists. Mirrors the web chat page's content kinds (text, tips, stickers,
/// images, shares, cards) closely enough for a readable preview.
pub fn summarize_content(content: &str, message_type: u64) -> String {
    let trimmed = content.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let Ok(v) = serde_json::from_str::<Value>(trimmed) else {
        let line = trimmed.lines().next().unwrap_or("").trim();
        return truncate_chars(line, 120);
    };
    // System / spark tips: `{"tips":"...{{0}}...","template":[{"key":0,"name":"..."}]}`
    let tips = str_field(&v, "tips");
    if !tips.is_empty() {
        let mut text = tips.to_string();
        if let Some(template) = v.get("template").and_then(Value::as_array) {
            for entry in template {
                let name = str_field(entry, "name");
                if name.is_empty() {
                    continue;
                }
                let key = entry
                    .get("key")
                    .and_then(|k| {
                        k.as_str()
                            .map(str::to_string)
                            .or_else(|| k.as_u64().map(|n| n.to_string()))
                    })
                    .unwrap_or_default();
                if !key.is_empty() {
                    text = text.replace(&format!("{{{{{key}}}}}"), name);
                }
            }
        }
        if !text.trim().is_empty() {
            return truncate_chars(text.trim(), 120);
        }
    }
    let text = str_field(&v, "text");
    if !text.is_empty() {
        return truncate_chars(text, 120);
    }
    let awe_type = v.get("aweType").and_then(Value::as_i64).unwrap_or(0);
    let aweme_type = v.get("awemeType").and_then(Value::as_i64).unwrap_or(0);
    let display_name = str_field(&v, "display_name");
    if message_type == 5
        || message_type == 51
        || (500..=508).contains(&awe_type)
        || awe_type == 510
    {
        return if display_name.is_empty() {
            "[表情]".to_string()
        } else {
            format!("[表情] {display_name}")
        };
    }
    if message_type == 27 || awe_type == 2702 || awe_type == 2703 {
        return "[图片]".to_string();
    }
    if message_type == 30 {
        return "[视频]".to_string();
    }
    if message_type == 150 {
        let name = str_field(&v, "name");
        return if name.is_empty() {
            "[文件]".to_string()
        } else {
            format!("[文件] {name}")
        };
    }
    if message_type == 17 {
        let duration = v.get("duration").and_then(Value::as_f64).unwrap_or(0.0);
        return if duration >= 1000.0 {
            format!("[语音] {}秒", ((duration + 500.0) / 1000.0) as i64)
        } else {
            "[语音]".to_string()
        };
    }
    if message_type == 26 {
        let title = ["title", "card_title", "desc"]
            .iter()
            .map(|k| str_field(&v, k))
            .find(|s| !s.is_empty())
            .unwrap_or("链接卡片");
        return format!("[链接] {title}");
    }
    if message_type == 21 {
        let title = ["room_owner_name", "title"].iter().map(|k| str_field(&v, k)).find(|s| !s.is_empty());
        return match title {
            Some(t) => format!("[直播] {t}"),
            None => "[直播]".to_string(),
        };
    }
    let description = str_field(&v, "description");
    if !description.is_empty() {
        return truncate_chars(description, 120);
    }
    let content_name = str_field(&v, "content_name");
    if !content_name.is_empty() {
        let prefix = if aweme_type == 68 || message_type == 8 || awe_type == 800 {
            "[分享]"
        } else {
            "[视频]"
        };
        return truncate_chars(&format!("{prefix} {content_name}"), 120);
    }
    let item_id = ["item_id", "itemId", "aweme_id"]
        .iter()
        .map(|k| str_field(&v, k))
        .find(|s| !s.is_empty());
    if item_id.is_some() || message_type == 8 || message_type == 77 || message_type == 105 {
        let title = ["content_title", "title", "description"]
            .iter()
            .map(|k| str_field(&v, k))
            .find(|s| !s.is_empty())
            .unwrap_or("");
        let prefix = if message_type == 77 { "[图文]" } else { "[视频]" };
        return if title.is_empty() {
            prefix.to_string()
        } else {
            truncate_chars(&format!("{prefix} {title}"), 120)
        };
    }
    let hint = [str_field(&v, "hint_text"), str_field(&v, "hello_text")]
        .into_iter()
        .find(|s| !s.is_empty());
    if let Some(h) = hint {
        return truncate_chars(h, 120);
    }
    "[分享或卡片]".to_string()
}

fn decode_message(raw: &[u8], my_uid: Option<u64>) -> Option<DecodedMessage> {
    let fields = pb_parse(raw)?;
    let server_id = pb_get_uint(&fields, 3).unwrap_or(0);
    let index_v1 = pb_get_uint(&fields, 4);
    let message_type = pb_get_uint(&fields, 6).unwrap_or(0);
    let sender_uid = pb_get_uint(&fields, 7).unwrap_or(0);
    let content = pb_get_string(&fields, 8).unwrap_or_default();
    let time = pb_get_uint(&fields, 10).unwrap_or(0) as i64;
    let sender_sec_uid = pb_get_string(&fields, 14).filter(|s| !s.is_empty());
    let index_v2 = pb_get_uint(&fields, 17);
    let text = summarize_content(&content, message_type);
    let view = ChatMessage {
        server_message_id: server_id.to_string(),
        index: index_v1.or(index_v2).unwrap_or(0).to_string(),
        sender_uid: sender_uid.to_string(),
        sender_sec_uid,
        message_type: message_type as i32,
        text,
        time,
        is_mine: my_uid.is_some_and(|me| me == sender_uid && me != 0),
    };
    Some(DecodedMessage {
        view,
        index_v1,
        index_v2,
    })
}

fn decode_chat_block(raw: &[u8], my_uid: Option<u64>) -> Option<ChatSummary> {
    let block = pb_parse(raw)?;
    let conv = pb_parse(pb_get_bytes(&block, 1)?)?;
    let conversation_id = pb_get_string(&conv, 1)?;
    if conversation_id.is_empty() {
        return None;
    }
    if pb_get_uint(&conv, 8).is_some_and(|v| v == 0) {
        return None;
    }
    let conversation_short_id = pb_get_uint(&conv, 2).unwrap_or(0);
    let conversation_type = pb_get_uint(&conv, 3).unwrap_or(1) as u32;
    let is_group = conversation_type == 2;
    let ticket = pb_get_string(&conv, 4).filter(|s| !s.is_empty());

    let mut inbox_type = pb_get_uint(&conv, 9).unwrap_or(0) as u32;
    let mut badge_count = pb_get_uint(&conv, 10).unwrap_or(0);

    let mut participants: Vec<Participant> = Vec::new();
    if let Some(page_raw) = pb_get_bytes(&conv, 6) {
        if let Some(page) = pb_parse(page_raw) {
            for p_raw in pb_get_all_bytes(&page, 1) {
                if let Some(p) = decode_participant(p_raw) {
                    participants.push(p);
                }
            }
        }
    }
    if let Some(ui_raw) = pb_get_bytes(&conv, 20) {
        if let Some(p) = decode_participant(ui_raw) {
            if p.uid != 0 {
                participants.push(p);
            }
        }
    }

    let mut core_name = String::new();
    let mut core_icon = String::new();
    let mut ext: BTreeMap<String, String> = BTreeMap::new();
    if let Some(core) = pb_get_bytes(&conv, 50).and_then(pb_parse) {
        core_name = pb_get_string(&core, 5).unwrap_or_default().trim().to_string();
        core_icon = pb_get_string(&core, 7).unwrap_or_default().trim().to_string();
        for entry in pb_get_all_bytes(&core, 11) {
            if let Some((k, v)) = parse_map_entry(entry) {
                ext.insert(k, v);
            }
        }
    }

    if let Some(setting) = pb_get_bytes(&conv, 51).and_then(pb_parse) {
        let setting_inbox = pb_get_uint(&setting, 8).unwrap_or(0) as u32;
        if inbox_type == 0 {
            inbox_type = setting_inbox;
        }
        badge_count = badge_count.max(pb_get_uint(&setting, 16).unwrap_or(0));
    }
    if inbox_type == 0 {
        inbox_type = 1;
    }

    let peer_uid = if is_group {
        None
    } else {
        peer_from_conversation_id(&conversation_id, my_uid).or_else(|| {
            participants
                .iter()
                .find(|p| p.uid != 0 && Some(p.uid) != my_uid)
                .or_else(|| participants.iter().find(|p| p.uid != 0))
                .map(|p| p.uid.to_string())
        })
    };
    let peer_part = peer_uid.as_ref().and_then(|uid| {
        participants
            .iter()
            .find(|p| p.uid.to_string() == *uid)
    });
    let peer_sec_uid = peer_part
        .map(|p| p.sec_uid.clone())
        .filter(|s| !s.is_empty());
    let alias = peer_part
        .map(|p| p.alias.trim().to_string())
        .filter(|s| !s.is_empty());

    let (name, avatar) = if is_group {
        let name = if core_name.is_empty() {
            "群聊".to_string()
        } else {
            core_name
        };
        let avatar = ext
            .get("a:ab_avatar")
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .or_else(|| (!core_icon.is_empty()).then_some(core_icon));
        (name, avatar)
    } else {
        (alias.unwrap_or_else(|| "抖音好友".to_string()), None)
    };

    let mut max_index: Option<u64> = None;
    let mut newest: Option<(i64, u64, u64, String)> = None;
    for msg_raw in pb_get_all_bytes(&block, 2) {
        let Some(msg) = decode_message(msg_raw, my_uid) else {
            continue;
        };
        if let Some(i1) = msg.index_v1 {
            max_index = Some(max_index.map_or(i1, |cur| cur.max(i1)));
        }
        let key = (
            msg.view.time,
            msg.index_v1.unwrap_or(0),
            msg.index_v2.unwrap_or(0),
        );
        let replace = match &newest {
            Some((t, i1, i2, _)) => key > (*t, *i1, *i2),
            None => true,
        };
        if replace {
            newest = Some((key.0, key.1, key.2, msg.view.text));
        }
    }
    let (last_message_time, last_message) = match newest {
        Some((t, _, _, text)) => (
            t,
            if text.is_empty() { None } else { Some(text) },
        ),
        None => (0, None),
    };

    let (streak_days, streak_expires_at) = parse_streak(&ext, now_ms());
    Some(ChatSummary {
        conversation_id,
        conversation_type,
        conversation_short_id: conversation_short_id.to_string(),
        name,
        avatar,
        is_group,
        peer_uid,
        peer_sec_uid,
        last_message,
        last_message_time,
        last_message_index: max_index.filter(|v| *v != 0).map(|v| v.to_string()),
        unread_count: badge_count,
        inbox_type,
        streak_days,
        streak_expires_at,
        ticket,
    })
}

/// Reads the 火花 streak from a conversation's extension map. The
/// `a:consecutive_chat` value is `days:start:end:...`, where `end` is when the
/// streak lapses unless both sides chat again. A lapsed streak reads as 0.
pub fn parse_streak(ext: &BTreeMap<String, String>, now_ms: i64) -> (u32, Option<i64>) {
    let Some(raw) = ext.get("a:consecutive_chat") else {
        return (0, None);
    };
    let mut parts = raw.split(':');
    let days = parts
        .next()
        .and_then(|d| d.trim().parse::<u32>().ok())
        .unwrap_or(0);
    let _start = parts.next();
    let end_ms = parts
        .next()
        .and_then(|e| e.trim().parse::<i64>().ok())
        .map(|secs| secs.saturating_mul(1000));
    match end_ms {
        Some(end) if end > now_ms => (days, Some(end)),
        Some(_) => (0, None),
        None => (days, None),
    }
}

fn parse_init_page(body: &[u8], my_uid: Option<u64>) -> Result<ParsedInitPage> {
    let fields = pb_parse(body).ok_or_else(|| anyhow!("bad get_message_by_init body"))?;
    let has_more = pb_get_uint(&fields, 2).unwrap_or(0) != 0;
    let next_cursor = pb_get_uint(&fields, 3).filter(|v| *v != 0);
    let mut chats = Vec::new();
    for raw in pb_get_all_bytes(&fields, 1) {
        if let Some(chat) = decode_chat_block(raw, my_uid) {
            chats.push(chat);
        }
    }
    Ok(ParsedInitPage {
        chats,
        has_more,
        next_cursor,
    })
}

fn merge_chat(existing: &mut ChatSummary, incoming: ChatSummary) {
    let incoming_text = incoming.last_message;
    if incoming.last_message_time > existing.last_message_time {
        existing.last_message_time = incoming.last_message_time;
        existing.last_message = incoming_text.clone();
    }
    if existing.last_message.is_none() {
        existing.last_message = incoming_text;
    }
    if existing.last_message_index.is_none() {
        existing.last_message_index = incoming.last_message_index;
    }
    if existing.unread_count == 0 {
        existing.unread_count = incoming.unread_count;
    }
    if existing.avatar.is_none() {
        existing.avatar = incoming.avatar;
    }
    if existing.streak_days == 0 {
        existing.streak_days = incoming.streak_days;
        existing.streak_expires_at = incoming.streak_expires_at;
    }
    if existing.ticket.is_none() {
        existing.ticket = incoming.ticket;
    }
    if existing.peer_sec_uid.is_none() {
        existing.peer_sec_uid = incoming.peer_sec_uid;
    }
    if existing.conversation_short_id == "0" {
        existing.conversation_short_id = incoming.conversation_short_id;
    }
}

/// Fetches up to `max_chats` most recent conversations (cmd 2043,
/// `/v1/message/get_message_by_init`), paging with the response cursor.
pub async fn im_fetch_chats(
    dy: &reqwest::Client,
    ua: &str,
    imapi: &str,
    max_chats: usize,
) -> std::result::Result<Vec<ChatSummary>, ImError> {
    let max_chats = max_chats.clamp(1, 300);
    let mut out: Vec<ChatSummary> = Vec::new();
    let mut positions: HashMap<String, usize> = HashMap::new();
    let mut cursor: Option<u64> = None;
    for _page in 0..10 {
        let body = match cursor {
            Some(c) => pb_uint(1, c),
            None => Vec::new(),
        };
        let reply = im_call(
            dy,
            ua,
            imapi,
            "/v1/message/get_message_by_init",
            2043,
            2043,
            &body,
            1,
        )
        .await?;
        let page = parse_init_page(&reply.body, reply.uid).map_err(ImError::Transport)?;
        for chat in page.chats {
            if let Some(&idx) = positions.get(&chat.conversation_id) {
                merge_chat(&mut out[idx], chat);
            } else {
                positions.insert(chat.conversation_id.clone(), out.len());
                out.push(chat);
            }
        }
        if out.len() >= max_chats || !page.has_more {
            break;
        }
        let Some(next) = page.next_cursor else {
            break;
        };
        if cursor == Some(next) || next == 0 {
            break;
        }
        cursor = Some(next);
    }
    out.sort_by(|a, b| {
        b.last_message_time
            .cmp(&a.last_message_time)
            .then_with(|| a.conversation_id.cmp(&b.conversation_id))
    });
    out.truncate(max_chats);
    Ok(out)
}

/// Reads a page of conversation history (cmd 301, `/v1/message/get_by_conversation`).
/// `cursor` is the anchor message index ("0" starts from the latest messages).
#[allow(clippy::too_many_arguments)]
pub async fn im_fetch_messages(
    dy: &reqwest::Client,
    ua: &str,
    imapi: &str,
    conversation_id: &str,
    conversation_type: u32,
    short_id: u64,
    cursor: u64,
    limit: usize,
) -> std::result::Result<MessagePage, ImError> {
    let limit = limit.clamp(1, 100);
    let mut body = Vec::new();
    body.extend(pb_str(1, conversation_id));
    body.extend(pb_uint(2, conversation_type as u64));
    body.extend(pb_uint(3, short_id));
    body.extend(pb_uint(4, 1)); // MessageDirection::OLDER
    body.extend(pb_uint(5, cursor));
    body.extend(pb_uint(6, limit as u64));
    let reply = im_call(
        dy,
        ua,
        imapi,
        "/v1/message/get_by_conversation",
        301,
        301,
        &body,
        1,
    )
    .await?;
    let fields = pb_parse(&reply.body)
        .ok_or_else(|| ImError::Transport(anyhow!("bad get_by_conversation body")))?;
    let next_cursor = pb_get_uint(&fields, 2).unwrap_or(0);
    let has_more = pb_get_uint(&fields, 3).unwrap_or(0) != 0;

    let mut seen: HashMap<String, ()> = HashMap::new();
    let mut rows: Vec<(i64, u64, u64, ChatMessage)> = Vec::new();
    for raw in pb_get_all_bytes(&fields, 1) {
        let Some(msg) = decode_message(raw, reply.uid) else {
            continue;
        };
        let dedupe_key = if msg.view.server_message_id == "0" {
            format!("{}:{}", msg.view.sender_uid, msg.view.index)
        } else {
            msg.view.server_message_id.clone()
        };
        if seen.insert(dedupe_key, ()).is_some() {
            continue;
        }
        rows.push((
            msg.view.time,
            msg.index_v1.unwrap_or(0),
            msg.index_v2.unwrap_or(0),
            msg.view,
        ));
    }
    rows.sort_by_key(|(time, i1, i2, _)| (*time, *i1, *i2));
    Ok(MessagePage {
        messages: rows.into_iter().map(|(_, _, _, m)| m).collect(),
        next_cursor: next_cursor.to_string(),
        has_more,
    })
}

/// Marks a conversation read on the server (cmd 2002, `/v3/conversation/mark_read`,
/// body field 604) so the unread badge clears across Douyin clients.
#[allow(clippy::too_many_arguments)]
pub async fn im_mark_read(
    dy: &reqwest::Client,
    ua: &str,
    imapi: &str,
    conversation_id: &str,
    short_id: u64,
    conversation_type: u32,
    read_index: u64,
    inbox_type: u32,
) -> std::result::Result<(), ImError> {
    let mut body = Vec::new();
    body.extend(pb_str(1, conversation_id));
    body.extend(pb_uint(2, short_id));
    body.extend(pb_uint(3, conversation_type as u64));
    body.extend(pb_uint(4, read_index));
    im_call(
        dy,
        ua,
        imapi,
        "/v3/conversation/mark_read",
        2002,
        604,
        &body,
        u64::from(inbox_type.max(1)),
    )
    .await?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Send / identity
// ---------------------------------------------------------------------------

/// The SDK asks passport for a short-lived token that must accompany sends.
pub async fn fetch_identity_token(
    dy: &reqwest::Client,
    signer: &Signer,
    jar: &Jar,
    ua: &str,
    timestamp: Option<u64>,
) -> Result<Option<(String, String)>> {
    let raw_cookie = jar_cookie_header(jar, "https://www.douyin.com/");
    let cookie = raw_cookie.as_deref().map(ordered_cookie_header);
    let signed = signer.identity_token(cookie.as_deref(), timestamp).await?;
    let ch_ua = sec_ch_ua(ua);
    let mut req = dy
        .get(&signed.url)
        .header("accept", "application/json, text/javascript")
        .header("accept-language", "zh-CN")
        .header("referer", "https://www.douyin.com/chat")
        .header("sec-ch-ua", ch_ua.as_str())
        .header("sec-ch-ua-mobile", "?0")
        .header("sec-ch-ua-platform", "\"Windows\"")
        .header("priority", "u=1, i")
        .header("sec-fetch-site", "same-origin")
        .header("sec-fetch-mode", "cors")
        .header("sec-fetch-dest", "empty")
        .header("x-tt-passport-trace-id", &signed.biz_trace_id);
    if let Some(c) = cookie.as_deref() {
        req = req.header("cookie", c);
    }
    for (k, v) in &signed.headers {
        req = req.header(k.as_str(), v.as_str());
    }
    if let Some(csrf) = jar_cookie(jar, "passport_csrf_token") {
        req = req.header("x-tt-passport-csrf-token", csrf);
    }
    let resp = req
        .send()
        .await
        .context("request identity security token")?;
    let status = resp.status();
    let text = resp.text().await?;
    let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    let d = &v["data"];
    let tok = d["identity_security_token"]
        .as_str()
        .filter(|s| !s.is_empty());
    let dev = d["device_id"]
        .as_str()
        .map(str::to_string)
        .or_else(|| d["device_id"].as_u64().map(|x| x.to_string()))
        .unwrap_or_default();
    tracing::debug!(
        http = %status,
        error_code = ?d["error_code"],
        token_len = tok.map(str::len).unwrap_or(0),
        "identity security token fetched"
    );
    Ok(tok.map(|t| (t.to_string(), dev)))
}

/// Pull the conversation's short id / type from get_message_by_init (2043),
/// paging through the inbox until the conversation is found.
async fn im_fetch_ticket(
    dy: &reqwest::Client,
    ua: &str,
    imapi: &str,
    conversation_id: &str,
) -> Result<(u64, u64)> {
    let mut cursor: Option<u64> = None;
    for _page in 0..10 {
        let body = match cursor {
            Some(c) => pb_uint(1, c),
            None => Vec::new(),
        };
        let reply = im_call(dy, ua, imapi, "/v1/message/get_message_by_init", 2043, 2043, &body, 1)
            .await
            .map_err(|e| anyhow!("{e}"))?;
        let Some(fields) = pb_parse(&reply.body) else {
            bail!("bad get_message_by_init body");
        };
        for block in pb_get_all_bytes(&fields, 1) {
            let Some(bf) = pb_parse(block) else { continue };
            let Some(conv) = pb_get_bytes(&bf, 1).and_then(pb_parse) else {
                continue;
            };
            let Some(cid) = pb_get_bytes(&conv, 1) else {
                continue;
            };
            if cid != conversation_id.as_bytes() {
                continue;
            }
            let short = pb_get_uint(&conv, 2)
                .ok_or_else(|| anyhow!("conversation has no short id"))?;
            let ctype = pb_get_uint(&conv, 3).unwrap_or(1);
            return Ok((short, ctype));
        }
        let has_more = pb_get_uint(&fields, 2).unwrap_or(0) != 0;
        let next = pb_get_uint(&fields, 3).filter(|v| *v != 0);
        if !has_more || next.is_none() || next == cursor {
            break;
        }
        cursor = next;
    }
    bail!("conversation {conversation_id} not found in get_message_by_init")
}

/// Fetch a fresh conversation ticket via IMCMD 610 `v2/conversation/get_info_list`,
/// plus the clock offset (server ms - local ms) from the response envelope.
async fn im_fetch_send_ticket(
    dy: &reqwest::Client,
    ua: &str,
    imapi: &str,
    conversation_id: &str,
    conv_type: u64,
    short_id: u64,
) -> Result<(String, i64)> {
    let mut item = Vec::new();
    item.extend(pb_str(1, conversation_id));
    item.extend(pb_uint(2, short_id));
    item.extend(pb_uint(3, conv_type));
    let body = im_envelope(610, next_seq(), 610, &pb_bytes(1, &item), None, 1, ua);
    let resp = dy
        .post(format!("{}/v2/conversation/get_info_list", imapi.trim_end_matches('/')))
        .header("accept", "application/x-protobuf")
        .header("content-type", "application/x-protobuf")
        .header("referer", "https://www.douyin.com/")
        .body(body)
        .send()
        .await
        .context("request conversation/get_info_list")?;
    let status = resp.status();
    let bytes = resp.bytes().await?;
    let recv_ms = now_ms();
    let Some(top) = pb_parse(&bytes) else {
        bail!(
            "get_info_list non-protobuf http {status} {} bytes hex={}",
            bytes.len(),
            hex_lower(&bytes[..bytes.len().min(64)])
        );
    };
    let msg = pb_get_bytes(&top, 4)
        .map(|b| String::from_utf8_lossy(b).to_string())
        .unwrap_or_default();
    let code = pb_get_uint(&top, 5).unwrap_or(u64::MAX);
    if msg != "OK" {
        bail!("get_info_list rejected: message={msg:?} code={code}");
    }
    let server_ms = pb_get_uint(&top, 11)
        .or_else(|| pb_get_uint(&top, 10))
        .ok_or_else(|| anyhow!("get_info_list response has no server timestamp"))?
        as i64;
    let clock_offset_ms = server_ms - recv_ms;
    let rb = pb_parse(
        pb_get_bytes(&top, 6).ok_or_else(|| anyhow!("get_info_list response has no body"))?,
    )
    .ok_or_else(|| anyhow!("bad get_info_list response body"))?;
    let list = pb_get_bytes(&rb, 610)
        .ok_or_else(|| anyhow!("get_info_list response missing field 610"))?;
    let entries = pb_parse(list).ok_or_else(|| anyhow!("bad get_info_list body"))?;
    for (f, val) in &entries {
        if *f != 1 {
            continue;
        }
        let PbVal::Bytes(conv) = val else { continue };
        let Some(cf) = pb_parse(conv) else { continue };
        let Some(cid) = pb_get_bytes(&cf, 1) else { continue };
        if cid != conversation_id.as_bytes() {
            continue;
        }
        let ticket = pb_get_bytes(&cf, 4)
            .and_then(|b| std::str::from_utf8(b).ok())
            .filter(|t| !t.is_empty())
            .ok_or_else(|| anyhow!("conversation info has no ticket"))?;
        return Ok((ticket.to_string(), clock_offset_ms));
    }
    bail!("conversation {conversation_id} missing from get_info_list response")
}

fn describe_check_message(check_message: &str, check_code: u64) -> String {
    if check_message.trim().is_empty() {
        return format!("check_code={check_code}");
    }
    if let Ok(v) = serde_json::from_str::<Value>(check_message) {
        for key in ["status_msg", "statusMsg", "tips", "toast", "message"] {
            if let Some(s) = v.get(key).and_then(Value::as_str).filter(|s| !s.trim().is_empty()) {
                return s.to_string();
            }
        }
        if let Some(code) = v
            .get("status_code")
            .or_else(|| v.get("statusCode"))
            .and_then(Value::as_i64)
        {
            if code != 0 {
                return format!("check_code={code}");
            }
        }
    }
    truncate_chars(check_message.trim(), 160)
}

/// Send a fixed text to a conversation (P2P id like `0:1:<uid>:<uid>` or a group id).
/// When the conversation's short id & type are already known (bound from the
/// chat list) the inbox scan is skipped and the ticket is fetched directly.
#[allow(clippy::too_many_arguments)]
pub async fn im_send(
    dy: &reqwest::Client,
    signer: &Signer,
    jar: &Jar,
    device: &Device,
    ua: &str,
    imapi: &str,
    conversation_id: &str,
    short_id: Option<u64>,
    conversation_type: Option<u32>,
    text: &str,
) -> Result<()> {
    // The signer's ticket-guard key must be the one the browser session
    // registered with; a mismatch signs client-data the server will reject
    // (and can get the session revoked), so fail before touching imapi.
    if let Some(existing) = jar_cookie(jar, "bd_ticket_guard_client_data") {
        if let Ok(tg) = signer.ticket_guard_cookies().await {
            if let Some(signer_cd) = tg.cookies.get("bd_ticket_guard_client_data") {
                if signer_cd != &existing {
                    bail!(
                        "signer ticket-guard key does not match the browser session; set signer.guard_key_file in backend/config.yml to this session's browser_guard.json and restart the signer"
                    );
                }
            }
        }
    }
    let (short_id, conv_type) = match (short_id, conversation_type) {
        (Some(s), Some(t)) if s != 0 && (t == 1 || t == 2) => (s, u64::from(t)),
        _ => im_fetch_ticket(dy, ua, imapi, conversation_id).await?,
    };
    let (ticket, clock_offset_ms) =
        im_fetch_send_ticket(dy, ua, imapi, conversation_id, conv_type, short_id).await?;
    let calibrated_now_ms = || (now_ms() as i128 + clock_offset_ms as i128).max(0) as u64;
    tracing::debug!(
        conv_type,
        short_id,
        ticket_len = ticket.len(),
        clock_offset_ms,
        "conversation ticket fetched"
    );

    let identity_ts_secs = calibrated_now_ms() / 1000;
    let identity: Option<(String, String)> =
        fetch_identity_token(dy, signer, jar, ua, Some(identity_ts_secs)).await?;

    let cmid = gen_uuid();
    let send_ms = calibrated_now_ms();
    let send_ts_secs = send_ms / 1000;
    let send_ms_str = send_ms.to_string();
    let sdk_ms_str = (send_ms + 44).to_string();
    // Captured from the account's web client; a random id is rejected.
    let bubble_id = 7668630276347528713u64;
    let content = format!(
        r#"{{"aweType":700,"type":0,"richTextInfos":[],"text":{}}}"#,
        serde_json::to_string(text)?
    );
    let mut send_body = Vec::new();
    send_body.extend(pb_str(1, conversation_id));
    send_body.extend(pb_uint(2, conv_type));
    send_body.extend(pb_uint(3, short_id));
    send_body.extend(pb_str(4, &content));
    let bubble_ext = format!(r#"{{"bubble_id":"{bubble_id}","bubble_source":"1"}}"#);
    for (k, v) in [
        ("s:client_message_id", cmid.as_str()),
        ("a:chat_bubble", bubble_ext.as_str()),
        ("im_client_send_msg_time", send_ms_str.as_str()),
        ("a:ntp_ready", "0"),
        ("a:smp_token_fetch", "0"),
        ("im_sdk_client_send_msg_time", sdk_ms_str.as_str()),
    ] {
        let entry = [pb_str(1, k), pb_str(2, v)].concat();
        send_body.extend(pb_bytes(5, &entry));
    }
    send_body.extend(pb_uint(6, 7));
    send_body.extend(pb_str(7, &ticket));
    send_body.extend(pb_str(8, &cmid));
    for (k, v) in [
        ("s:send_ignore_ticket", "true"),
        ("s:im_creator_chat_opt_exp", "0"),
        ("s:reverse_creator_im_ex", "0"),
        ("s:im_chat_priv_opt_exp", "1"),
    ] {
        let entry = [pb_str(1, k), pb_str(2, v)].concat();
        send_body.extend(pb_bytes(12, &entry));
    }

    let body = im_envelope(100, next_seq(), 100, &send_body, identity.as_ref(), 0, ua);
    let body_b64 = base64::engine::general_purpose::STANDARD.encode(&body);
    let raw_cookie = jar_cookie_header(jar, "https://imapi.douyin.com/");
    let cookie = raw_cookie.as_deref().map(ordered_cookie_header);
    // fp/verifyFp must equal the session's s_v_web_id cookie.
    let fp = jar_cookie(jar, "s_v_web_id")
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| device.s_v_web_id.clone());
    let signed = signer
        .im_send(&fp, &body_b64, cookie.as_deref(), Some(send_ts_secs))
        .await?;
    // Security-SDK cookies the browser attaches to message/send only.
    for (k, v) in &signed.cookies {
        if k == "bd_ticket_guard_client_data" {
            continue;
        }
        super::seed_cookie_domain(jar, k, v, Some("douyin.com"))?;
    }
    let ch_ua = sec_ch_ua(ua);
    let mut req = dy
        .post(&signed.url)
        .header("accept", "application/x-protobuf")
        .header("accept-language", "zh-CN")
        .header("content-type", "application/x-protobuf")
        .header("origin", "https://www.douyin.com")
        .header("referer", "https://www.douyin.com/")
        .header("sec-ch-ua", ch_ua.as_str())
        .header("sec-ch-ua-mobile", "?0")
        .header("sec-ch-ua-platform", "\"Windows\"")
        .header("priority", "u=1, i")
        .header("sec-fetch-site", "same-site")
        .header("sec-fetch-mode", "cors")
        .header("sec-fetch-dest", "empty");
    if let Some(c) = cookie.as_deref() {
        req = req.header("cookie", c);
    }
    for (k, v) in &signed.headers {
        req = req.header(k.as_str(), v.as_str());
    }
    let resp = req.body(body).send().await.context("request message/send")?;
    let status = resp.status();
    let bytes = resp.bytes().await?;
    let Some(fields) = pb_parse(&bytes) else {
        bail!(
            "send response not protobuf: http {status}, {} bytes, head {}",
            bytes.len(),
            hex_lower(&bytes[..bytes.len().min(24)])
        );
    };
    let cmd = pb_get_uint(&fields, 1).unwrap_or(0);
    let status_code = pb_get_uint(&fields, 3).unwrap_or(0);
    let message = pb_get_bytes(&fields, 4)
        .map(|b| String::from_utf8_lossy(b).to_string())
        .unwrap_or_default();
    let log_id = pb_get_bytes(&fields, 7)
        .map(|b| String::from_utf8_lossy(b).to_string())
        .unwrap_or_default();
    tracing::debug!(%status, cmd, message = ?message, status_code, log_id, "message/send response");
    if status_code == 8 {
        bail!("抖音登录已失效，请重新扫码登录");
    }
    if status_code != 0 || (message != "OK" && !message.is_empty()) {
        if let Some(b) = pb_get_bytes(&fields, 6) {
            tracing::debug!(body_head = %hex_lower(&b[..b.len().min(64)]), "send error body");
        }
        bail!(
            "send rejected: {} (status {status_code})",
            if message.is_empty() || message == "OK" {
                format!("status={status_code}")
            } else {
                message
            }
        );
    }
    // The command body carries the business-level result/check code.
    if let Some(rb) = pb_get_bytes(&fields, 6).and_then(pb_parse) {
        if let Some(inner) = rb
            .iter()
            .find(|(f, _)| *f == 100)
            .and_then(|(_, v)| match v {
                PbVal::Bytes(b) => Some(*b),
                _ => None,
            })
            .and_then(pb_parse)
        {
            let body_status = pb_get_uint(&inner, 3).unwrap_or(0);
            let check_code = pb_get_uint(&inner, 5).unwrap_or(0);
            let check_message = pb_get_string(&inner, 6).unwrap_or_default();
            if body_status != 0 || check_code != 0 {
                let reason = describe_check_message(&check_message, check_code);
                tracing::warn!(
                    body_status,
                    check_code,
                    check_message = %check_message,
                    "message/send rejected in body"
                );
                bail!("send rejected: {reason}");
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reply_envelope(cmd: u64, status_code: u64, message: &str, uid: u64, body: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend(pb_uint(1, cmd));
        out.extend(pb_uint(2, 10001));
        out.extend(pb_uint(3, status_code));
        out.extend(pb_str(4, message));
        out.extend(pb_uint(5, 1));
        out.extend(pb_bytes(6, &pb_bytes(cmd, body)));
        out.extend(pb_uint(13, uid));
        out
    }

    fn message(server_id: u64, index_v1: u64, index_v2: u64, sender: u64, kind: u64, content: &str, time: u64) -> Vec<u8> {
        let mut m = Vec::new();
        m.extend(pb_uint(3, server_id));
        m.extend(pb_uint(4, index_v1));
        m.extend(pb_uint(6, kind));
        m.extend(pb_uint(7, sender));
        m.extend(pb_str(8, content));
        m.extend(pb_uint(10, time));
        m.extend(pb_uint(17, index_v2));
        m
    }

    fn participant(uid: u64, alias: &str, sec_uid: &str) -> Vec<u8> {
        let mut p = Vec::new();
        p.extend(pb_uint(1, uid));
        if !alias.is_empty() {
            p.extend(pb_str(4, alias));
        }
        p.extend(pb_str(5, sec_uid));
        p
    }

    fn chat_block(
        cid: &str,
        short_id: u64,
        conv_type: u64,
        name: &str,
        icon: &str,
        participants: &[Vec<u8>],
        messages: &[Vec<u8>],
        badge: u64,
        ticket: &str,
    ) -> Vec<u8> {
        let mut conv = Vec::new();
        conv.extend(pb_str(1, cid));
        conv.extend(pb_uint(2, short_id));
        conv.extend(pb_uint(3, conv_type));
        conv.extend(pb_str(4, ticket));
        let mut page = Vec::new();
        for p in participants {
            page.extend(pb_bytes(1, p));
        }
        conv.extend(pb_bytes(6, &page));
        conv.extend(pb_uint(8, 1));
        conv.extend(pb_uint(9, 1));
        conv.extend(pb_uint(10, badge));
        if !name.is_empty() || !icon.is_empty() {
            let mut core = Vec::new();
            core.extend(pb_str(5, name));
            core.extend(pb_str(7, icon));
            conv.extend(pb_bytes(50, &core));
        }
        let mut setting = Vec::new();
        setting.extend(pb_uint(5, 100));
        setting.extend(pb_uint(8, 1));
        setting.extend(pb_uint(16, badge));
        conv.extend(pb_bytes(51, &setting));
        let mut block = Vec::new();
        block.extend(pb_bytes(1, &conv));
        for m in messages {
            block.extend(pb_bytes(2, m));
        }
        block
    }

    #[test]
    fn parses_inbox_conversations_and_previews() {
        let me = 1000u64;
        let p2p_cid = "0:1:1000:2000";
        let p2p_msgs = vec![
            message(1, 10, 1, me, 7, r#"{"text":"旧消息","aweType":700}"#, 1_700_000_000_000),
            message(2, 11, 2, 2000, 7, r#"{"text":"最新一条","aweType":700}"#, 1_700_000_005_000),
        ];
        let p2p = chat_block(
            p2p_cid,
            123456789012345678,
            1,
            "",
            "",
            &[
                participant(me, "", "sec-me"),
                participant(2000, "", "sec-peer"),
            ],
            &p2p_msgs,
            7,
            "ticket-1",
        );
        let group = chat_block(
            "9876543210",
            9876543210,
            2,
            "测试群",
            "https://example.com/icon.png",
            &[
                participant(me, "", "sec-me"),
                participant(3000, "小助手", "sec-bot"),
            ],
            &[message(3, 20, 5, 3000, 5, r#"{"aweType":501,"display_name":"早上好"}"#, 1_700_000_010_000)],
            0,
            "ticket-2",
        );
        let mut body = Vec::new();
        body.extend(pb_bytes(1, &p2p));
        body.extend(pb_bytes(1, &group));
        body.extend(pb_uint(2, 1));
        body.extend(pb_uint(3, 424242));

        let page = parse_init_page(&body, Some(me)).unwrap();
        assert!(page.has_more);
        assert_eq!(page.next_cursor, Some(424242));
        assert_eq!(page.chats.len(), 2);

        let direct = page
            .chats
            .iter()
            .find(|c| c.conversation_id == p2p_cid)
            .unwrap();
        assert!(!direct.is_group);
        assert_eq!(direct.conversation_type, 1);
        assert_eq!(direct.conversation_short_id, "123456789012345678");
        assert_eq!(direct.peer_uid.as_deref(), Some("2000"));
        assert_eq!(direct.peer_sec_uid.as_deref(), Some("sec-peer"));
        assert_eq!(direct.name, "抖音好友");
        assert_eq!(direct.last_message.as_deref(), Some("最新一条"));
        assert_eq!(direct.last_message_time, 1_700_000_005_000);
        assert_eq!(direct.last_message_index.as_deref(), Some("11"));
        assert_eq!(direct.unread_count, 7);
        assert_eq!(direct.ticket.as_deref(), Some("ticket-1"));

        let group_chat = page
            .chats
            .iter()
            .find(|c| c.conversation_id == "9876543210")
            .unwrap();
        assert!(group_chat.is_group);
        assert_eq!(group_chat.name, "测试群");
        assert_eq!(group_chat.avatar.as_deref(), Some("https://example.com/icon.png"));
        assert_eq!(group_chat.last_message.as_deref(), Some("[表情] 早上好"));
        assert!(group_chat.peer_uid.is_none());
    }

    #[test]
    fn parses_message_history_page_sorted() {
        let mut body = Vec::new();
        body.extend(pb_bytes(
            1,
            &message(9, 31, 8, 2000, 7, r#"{"text":"b"}"#, 1_700_000_002_000),
        ));
        body.extend(pb_bytes(
            1,
            &message(8, 30, 7, 1000, 7, r#"{"text":"a"}"#, 1_700_000_001_000),
        ));
        body.extend(pb_uint(2, 30));
        body.extend(pb_uint(3, 1));

        let envelope = reply_envelope(301, 0, "OK", 1000, &body);
        let (status, _, uid, inner) = decode_reply(&envelope, 301).unwrap();
        assert_eq!(status, 0);
        assert_eq!(uid, Some(1000));
        let fields = pb_parse(&inner).unwrap();
        assert_eq!(pb_get_uint(&fields, 2), Some(30));
        assert_eq!(pb_get_uint(&fields, 3), Some(1));
        assert_eq!(pb_get_all_bytes(&fields, 1).len(), 2);

        let mut rows: Vec<_> = pb_get_all_bytes(&fields, 1)
            .into_iter()
            .filter_map(|raw| decode_message(raw, uid))
            .map(|m| (m.view.time, m.view))
            .collect();
        rows.sort_by_key(|(t, _)| *t);
        assert_eq!(rows[0].1.text, "a");
        assert!(rows[0].1.is_mine);
        assert!(!rows[1].1.is_mine);
        assert_eq!(rows[1].1.index, "31");
    }

    #[test]
    fn decodes_status_errors_and_session_expiry() {
        let expired = reply_envelope(2043, 8, "not login", 0, &[]);
        let (status, message, _, _) = decode_reply(&expired, 2043).unwrap();
        assert_eq!(status, 8);
        assert_eq!(message, "not login");

        let rejected = reply_envelope(301, 4, "INVALID_REQUEST", 0, &[]);
        let (status, message, _, _) = decode_reply(&rejected, 301).unwrap();
        assert_eq!(status, 4);
        assert_eq!(message, "INVALID_REQUEST");
    }

    #[test]
    fn summarizes_message_content_kinds() {
        assert_eq!(
            summarize_content(r#"{"text":"你好","aweType":700}"#, 7),
            "你好"
        );
        assert_eq!(
            summarize_content(
                r#"{"tips":"对方回复前只能发一条，请遵守{{0}}","template":[{"key":"0","name":"自律公约"}]}"#,
                1
            ),
            "对方回复前只能发一条，请遵守自律公约"
        );
        assert_eq!(
            summarize_content(r#"{"aweType":800,"content_name":"大海的尽头"}"#, 8),
            "[分享] 大海的尽头"
        );
        assert_eq!(
            summarize_content(r#"{"aweType":501,"display_name":"早上好"}"#, 5),
            "[表情] 早上好"
        );
        assert_eq!(summarize_content(r#"{"resource_url":{"uri":"x"}}"#, 27), "[图片]");
        assert_eq!(summarize_content(r#"{"description":"群公告"}"#, 110), "群公告");
        assert_eq!(summarize_content(r#"{"unknown":true}"#, 99), "[分享或卡片]");
        assert_eq!(summarize_content("plain text", 7), "plain text");
    }

    #[test]
    fn rejects_non_participant_conversations() {
        let mut conv = Vec::new();
        conv.extend(pb_str(1, "0:1:1:2"));
        conv.extend(pb_uint(2, 5));
        conv.extend(pb_uint(3, 1));
        conv.extend(pb_uint(8, 0));
        let mut block = Vec::new();
        block.extend(pb_bytes(1, &conv));
        assert!(decode_chat_block(&block, Some(1)).is_none());
    }

    #[test]
    fn streak_reads_active_days_and_hides_lapsed_ones() {
        let now = 1_798_090_000_000_i64;
        let mut ext = BTreeMap::new();
        ext.insert(
            "a:consecutive_chat".to_string(),
            "121:1798041963:1798214400:1:1".to_string(),
        );
        // `end` (1798214400 s) is after `now`, so the streak is alive.
        assert_eq!(parse_streak(&ext, now), (121, Some(1_798_214_400_000)));

        // Same value, but the lapse moment has passed: reads as 0.
        assert_eq!(parse_streak(&ext, 1_798_300_000_000), (0, None));

        ext.insert("a:consecutive_chat".to_string(), "garbage".to_string());
        assert_eq!(parse_streak(&ext, now), (0, None));

        ext.clear();
        assert_eq!(parse_streak(&ext, now), (0, None));
    }
}
