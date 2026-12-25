use anyhow::{Context, Result, anyhow, bail};
use base64::Engine;
use rand::Rng;
use reqwest::cookie::{CookieStore, Jar};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::fs;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

const NEXT: &str = "https://www.douyin.com";
const QR_URL: &str = "https://www.douyin.com/passport/web/get_qrcode/";
const REFERER: &str = "https://www.douyin.com/login_page";
const PROBE_DIR: &str = ".probe";
const QR_FILE: &str = ".probe/qr.png";
const QR_META: &str = ".probe/qr.json";
const STATUS_FILE: &str = ".probe/status.json";
const SESSION_FILE: &str = ".probe/session.json";
const DEVICE_FILE: &str = ".probe/device.json";
const UI_HTML: &str = include_str!("../qr_ui.html");
const POLL_TIMEOUT_SECS: u64 = 600;
const POLL_INTERVAL_SECS: u64 = 3;

/// Query parameters the passport endpoints accept without extra device state.
/// Kept minimal for get_qrcode (verified 2026-12-23: it needs neither cookies
/// nor a signature). check_qrconnect (full browser-shaped query + a_bogus) is
/// built and signed by the Node sidecar; see `signature/`.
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

/// `need_short_url=true` makes get_qrcode return a QR that encodes a
/// `https://v.douyin.com/...` short link, which is what the Douyin app expects.
/// Without it the QR points at an api.amemv.com H5 page and scanning it fails.
fn qr_query() -> String {
    let mut q = url::form_urlencoded::Serializer::new(String::new());
    q.append_pair("need_short_url", "true");
    format!("{}&{}", base_query(), q.finish())
}

// ---------------------------------------------------------------------------
// passport signing & device identity
// ---------------------------------------------------------------------------

fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn now_millis() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

fn hex_lower(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

fn random_chars(n: usize, charset: &[u8]) -> String {
    let mut rng = rand::rng();
    (0..n).map(|_| charset[rng.random_range(0..charset.len())] as char).collect()
}

fn random_hex(n_bytes: usize) -> String {
    const HEX: &[u8] = b"0123456789abcdef";
    random_chars(n_bytes * 2, HEX)
}

// ---------------------------------------------------------------------------
// device identity
// ---------------------------------------------------------------------------

#[derive(Serialize, Deserialize, Clone)]
struct Device {
    s_v_web_id: String,
    #[serde(default)]
    ttwid: Option<String>,
}

fn seed_cookie(jar: &Jar, name: &str, value: &str) -> Result<()> {
    seed_cookie_domain(jar, name, value, None)
}

/// Seed a cookie with optional browser domain metadata: cookies captured as
/// host-only on `www.douyin.com` must not be sent to `imapi.douyin.com` (the
/// browser doesn't send them there either).
fn seed_cookie_domain(jar: &Jar, name: &str, value: &str, domain: Option<&str>) -> Result<()> {
    let (url, header) = match domain {
        Some("www.douyin.com") => (
            url::Url::parse("https://www.douyin.com/")?,
            reqwest::header::HeaderValue::from_str(&format!("{name}={value}; Path=/"))?,
        ),
        _ => (
            url::Url::parse("https://www.douyin.com/")?,
            reqwest::header::HeaderValue::from_str(&format!("{name}={value}; Path=/; Domain=douyin.com"))?,
        ),
    };
    let mut it = std::iter::once(&header);
    jar.set_cookies(&mut it, &url);
    Ok(())
}

fn jar_cookie(jar: &Jar, name: &str) -> Option<String> {
    let url = url::Url::parse("https://www.douyin.com/").ok()?;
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

/// Load or create the per-install device identity and put its cookies in the jar.
async fn ensure_device(http: &reqwest::Client, signer: &Signer, jar: &Jar) -> Result<Device> {
    let mut dev: Device = match fs::read_to_string(DEVICE_FILE)
        .ok()
        .and_then(|s| serde_json::from_str::<Device>(&s).ok())
    {
        Some(d) if d.s_v_web_id.starts_with("verify_") => d,
        _ => Device { s_v_web_id: signer.new_s_v_web_id().await?, ttwid: None },
    };
    if dev.ttwid.is_none() {
        dev.ttwid = fetch_ttwid(http).await.ok();
    }
    fs::create_dir_all(PROBE_DIR)?;
    fs::write(DEVICE_FILE, serde_json::to_vec_pretty(&dev)?)?;
    // s_v_web_id is a host-only www.douyin.com cookie in Chrome; keeping it
    // host-only prevents it being sent to imapi.douyin.com (browser doesn't).
    seed_cookie_domain(jar, "s_v_web_id", &dev.s_v_web_id, Some("www.douyin.com"))?;
    if let Some(t) = &dev.ttwid {
        seed_cookie(jar, "ttwid", t)?;
    }
    Ok(dev)
}

// ---------------------------------------------------------------------------
// HTTP clients
// ---------------------------------------------------------------------------

/// Client for the local Node signer sidecar (see ../../../signature).
/// The sidecar's UA is fingerprinted into a_bogus, so the Douyin client reuses it.
struct Signer {
    base: String,
    http: reqwest::Client,
    ua: String,
    bdms: String,
}

#[derive(Deserialize)]
struct Health {
    ok: bool,
    ua: String,
    bdms: String,
}

#[derive(Deserialize)]
struct SWebId {
    s_v_web_id: String,
}

#[derive(Deserialize)]
struct CheckQrRequest {
    url: String,
    body: String,
}

#[derive(Deserialize)]
struct IdentityTokenRequest {
    url: String,
    biz_trace_id: String,
    /// Security-SDK headers (bd-ticket-guard-*, dtrait bound to this path).
    #[serde(default)]
    headers: std::collections::HashMap<String, String>,
}

#[derive(Deserialize)]
struct TicketGuardCookies {
    #[serde(default)]
    cookies: std::collections::HashMap<String, String>,
}

#[derive(Deserialize)]
struct PasswordLoginReply {
    url: String,
    body: String,
    #[serde(default)]
    headers: std::collections::HashMap<String, String>,
}

#[derive(Deserialize)]
struct ImSendReply {
    url: String,
    /// Security-SDK headers (bd-ticket-guard-*, x-tt-session-dtrait).
    #[serde(default)]
    headers: std::collections::HashMap<String, String>,
    /// bd_ticket_guard_client_data / web_domain cookies for the request.
    #[serde(default)]
    cookies: std::collections::HashMap<String, String>,
}

#[derive(Deserialize)]
struct ImReportReply {
    url: String,
    body: String,
}

impl Signer {
    async fn connect() -> Result<Self> {
        let base = douyin_fire_backend::config::load_file()?
            .signer
            .url
            .map(|u| u.trim().trim_end_matches('/').to_string())
            .filter(|u| !u.is_empty())
            .unwrap_or_else(|| "http://127.0.0.1:8790".to_string());
        let http = reqwest::Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(10))
            .build()
            .context("build signer client")?;
        let url = format!("{base}/healthz");
        let resp = http
            .get(&url)
            .send()
            .await
            .with_context(|| format!("signer not reachable at {url}; start the signature sidecar first"))?;
        let health: Health = resp.json().await.context("parse /healthz")?;
        if !health.ok {
            bail!("signer reported unhealthy");
        }
        Ok(Self { base, http, ua: health.ua, bdms: health.bdms })
    }

    async fn get_json<T: serde::de::DeserializeOwned>(&self, path: &str) -> Result<T> {
        let url = format!("{}{}", self.base, path);
        let resp = self
            .http
            .get(&url)
            .send()
            .await
            .with_context(|| format!("call signer {path}"))?;
        let status = resp.status();
        let text = resp.text().await?;
        if !status.is_success() {
            bail!("signer {path} returned http {status}: {text}");
        }
        serde_json::from_str(&text).with_context(|| format!("signer {path} returned invalid json: {text}"))
    }

    async fn post_json<T: serde::de::DeserializeOwned>(&self, path: &str, payload: &Value) -> Result<T> {
        let url = format!("{}{}", self.base, path);
        let resp = self
            .http
            .post(&url)
            .json(payload)
            .send()
            .await
            .with_context(|| format!("call signer {path}"))?;
        let status = resp.status();
        let text = resp.text().await?;
        if !status.is_success() {
            bail!("signer {path} returned http {status}: {text}");
        }
        serde_json::from_str(&text).with_context(|| format!("signer {path} returned invalid json: {text}"))
    }

    async fn new_s_v_web_id(&self) -> Result<String> {
        let v: SWebId = self.get_json("/s_v_web_id").await?;
        Ok(v.s_v_web_id)
    }

    /// Signed `check_qrconnect` request (full browser-shaped query + a_bogus).
    async fn check_qrconnect(&self, fp: &str, token: &str) -> Result<CheckQrRequest> {
        self.post_json("/passport/check_qrconnect", &json!({ "fp": fp, "token": token })).await
    }

    /// Signed `get_identity_security_token` URL; `biz_trace_id` is echoed back
    /// so the caller can send it as `x-tt-passport-trace-id`. `timestamp`
    /// (Unix seconds, server-calibrated) goes into the ticket-guard signature.
    async fn identity_token(&self, cookie: Option<&str>, timestamp: Option<u64>) -> Result<IdentityTokenRequest> {
        let mut payload = json!({});
        if let Some(c) = cookie {
            payload["cookie"] = Value::String(c.to_string());
        }
        if let Some(ts) = timestamp {
            payload["timestamp"] = json!(ts);
        }
        self.post_json("/passport/identity_token", &payload).await
    }

    /// Signed password-login URL/form body plus security-SDK headers.
    async fn password_login(
        &self,
        account: &str,
        password: &str,
        fp: &str,
        cookie: Option<&str>,
    ) -> Result<PasswordLoginReply> {
        let mut payload = json!({ "account": account, "password": password, "fp": fp });
        if let Some(c) = cookie {
            payload["cookie"] = Value::String(c.to_string());
        }
        self.post_json("/passport/password_login", &payload).await
    }

    /// Cookies binding this client's P-256 ticket-guard key; seed them before
    /// login so the session and later send headers share one public key.
    async fn ticket_guard_cookies(&self) -> Result<TicketGuardCookies> {
        self.get_json("/ticket_guard").await
    }

    /// Signed `v1/message/send` URL plus the browser's security-SDK headers;
    /// the protobuf body is signed as base64.
    async fn im_send(
        &self,
        fp: &str,
        body_b64: &str,
        cookie: Option<&str>,
        timestamp: Option<u64>,
    ) -> Result<ImSendReply> {
        let mut payload = json!({ "fp": fp, "body_b64": body_b64 });
        if let Some(c) = cookie {
            payload["cookie"] = Value::String(c.to_string());
        }
        if let Some(ts) = timestamp {
            payload["timestamp"] = json!(ts);
        }
        self.post_json("/im/send", &payload).await
    }

    /// Encrypted body and signed URL of the pre-send consistency action
    /// report (`im/consistency/action/report`); the returned body must be
    /// posted verbatim to the returned URL before `message/send`.
    async fn im_report(&self, payload: &Value) -> Result<ImReportReply> {
        self.post_json("/im/report", payload).await
    }
}

/// Chromium client hints matching the User-Agent the signer fingerprints into
/// a_bogus. Deriving the major version from the UA prevents the header from
/// contradicting the UA (e.g. UA Chrome/138 with sec-ch-ua v159).
fn sec_ch_ua(ua: &str) -> String {
    let major = ua
        .split("Chrome/")
        .nth(1)
        .and_then(|s| s.split('.').next())
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(138);
    format!("\"Google Chrome\";v=\"{major}\", \"Not/A)Brand\";v=\"8\", \"Chromium\";v=\"{major}\"")
}

/// Douyin HTTP client with a cookie jar shared across the login flow.
fn dy_client(ua: &str, jar: Arc<Jar>) -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .user_agent(ua)
        .cookie_provider(jar)
        .timeout(Duration::from_secs(20))
        .build()
        .context("build douyin client")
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

// ---------------------------------------------------------------------------
// QR login flow
// ---------------------------------------------------------------------------

#[derive(Serialize, Deserialize, Clone)]
struct QrSession {
    token: String,
    expire_time: u64,
    is_frontier: bool,
    /// Changes every time a new QR image is written; the status page uses it
    /// to decide when to reload qr.png.
    #[serde(default)]
    qr_serial: u64,
}

fn write_status(status: &str, description: &str, expires_at: u64, qr_serial: u64) {
    let _ = fs::create_dir_all(PROBE_DIR);
    let doc = json!({
        "status": status,
        "description": description,
        "expires_at": expires_at,
        "qr_serial": qr_serial,
        "updated_at": now_secs(),
    });
    let _ = fs::write(STATUS_FILE, doc.to_string());
}

async fn fetch_qrcode(dy: &reqwest::Client) -> Result<QrSession> {
    let url = format!("{QR_URL}?{}", qr_query());
    let resp = dy
        .get(&url)
        .header("accept", "application/json, text/plain, */*")
        .header("referer", REFERER)
        .send()
        .await
        .context("request get_qrcode")?;
    let text = resp.text().await?;
    let v: Value = serde_json::from_str(&text).with_context(|| format!("non-json: {text}"))?;
    if let Some(err) = api_error(&v) {
        bail!("get_qrcode rejected: {err}");
    }
    let d = &v["data"];
    let token = d["token"].as_str().ok_or_else(|| anyhow!("no token in {text}"))?;
    let b64 = d["qrcode"].as_str().ok_or_else(|| anyhow!("no qrcode in response"))?;
    let png = base64::engine::general_purpose::STANDARD
        .decode(b64)
        .context("decode qrcode png")?;
    fs::create_dir_all(PROBE_DIR)?;
    fs::write(QR_FILE, &png)?;
    let session = QrSession {
        token: token.to_string(),
        expire_time: d["expire_time"].as_u64().unwrap_or(0),
        is_frontier: d["is_frontier"].as_bool().unwrap_or(false),
        qr_serial: now_millis(),
    };
    fs::write(QR_META, serde_json::to_vec_pretty(&session)?)?;
    write_status("new", "", session.expire_time, session.qr_serial);
    println!("qrcode saved: {QR_FILE} ({} bytes)", png.len());
    println!("token: {token}");
    println!(
        "expires in: {}s (is_frontier={})",
        session.expire_time.saturating_sub(now_secs()),
        session.is_frontier
    );
    Ok(session)
}

fn load_qr() -> Result<QrSession> {
    let raw = fs::read_to_string(QR_META).with_context(|| format!("no {QR_META}; run `probe qrcode` first"))?;
    Ok(serde_json::from_str(&raw)?)
}

struct CheckOutcome {
    error_code: i64,
    status: String,
    description: String,
    redirect_url: Option<String>,
}

async fn check_once(
    dy: &reqwest::Client,
    signer: &Signer,
    jar: &Jar,
    device: &Device,
    token: &str,
) -> Result<CheckOutcome> {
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
    let resp = req.body(signed.body).send().await.context("request check_qrconnect")?;
    let http_status = resp.status();
    let text = resp.text().await?;
    let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    let d = &v["data"];
    if d.is_null() {
        bail!("check_qrconnect http {http_status} non-json/empty: {}", &text[..text.len().min(300)]);
    }
    Ok(CheckOutcome {
        error_code: d["error_code"].as_i64().unwrap_or(-1),
        status: d["status"].as_str().unwrap_or("").to_string(),
        description: d["description"].as_str().unwrap_or("").to_string(),
        redirect_url: d["redirect_url"].as_str().map(str::to_string),
    })
}

fn host_of(raw: &str) -> String {
    url::Url::parse(raw).map(|u| u.host_str().unwrap_or("").to_string()).unwrap_or_default()
}

fn path_of(raw: &str) -> String {
    url::Url::parse(raw).map(|u| u.path().to_string()).unwrap_or_default()
}

async fn cmd_qrcode(dy: &reqwest::Client) -> Result<()> {
    fetch_qrcode(dy).await?;
    Ok(())
}

async fn cmd_check(
    dy: &reqwest::Client,
    signer: &Signer,
    jar: &Jar,
    device: &Device,
    token: Option<&str>,
) -> Result<()> {
    let token = match token {
        Some(t) => t.to_string(),
        None => load_qr()?.token,
    };
    let out = check_once(dy, signer, jar, device, &token).await?;
    println!(
        "error_code={} status={:?} description={:?}",
        out.error_code, out.status, out.description
    );
    if let Some(u) = &out.redirect_url {
        println!("redirect_url host={} path={}", host_of(u), path_of(u));
    }
    Ok(())
}

/// Tiny local HTTP server for the QR page: `/`, `/qr.png`, `/status.json`.
/// Serves files from `.probe/`, so the page always shows the newest QR.
async fn start_ui() -> Result<std::net::SocketAddr> {
    let listener = TcpListener::bind("127.0.0.1:0").await.context("bind QR status page")?;
    let addr = listener.local_addr()?;
    tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else { break };
            tokio::spawn(async move {
                let mut buf = [0u8; 2048];
                let n = stream.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let target = req.lines().next().and_then(|l| l.split_whitespace().nth(1)).unwrap_or("/");
                let path = target.split('?').next().unwrap_or("/");
                let (ctype, body): (&str, Vec<u8>) = match path {
                    "/" => ("text/html; charset=utf-8", UI_HTML.as_bytes().to_vec()),
                    "/qr.png" => ("image/png", fs::read(QR_FILE).unwrap_or_default()),
                    "/status.json" => (
                        "application/json; charset=utf-8",
                        fs::read(STATUS_FILE).unwrap_or_else(|_| br#"{"status":"starting"}"#.to_vec()),
                    ),
                    _ => ("text/plain; charset=utf-8", b"not found".to_vec()),
                };
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes()).await;
                let _ = stream.write_all(&body).await;
                let _ = stream.shutdown().await;
            });
        }
    });
    Ok(addr)
}

async fn cmd_poll(dy: &reqwest::Client, signer: &Signer, jar: &Arc<Jar>, device: &Device) -> Result<()> {
    fs::create_dir_all(PROBE_DIR)?;
    let ui = start_ui().await?;
    println!("QR page: http://{ui}/  (open in a browser; QR and status refresh automatically)");

    let mut current = match load_qr() {
        Ok(q) if q.expire_time > now_secs() + 5 => q,
        _ => fetch_qrcode(dy).await?,
    };
    write_status("new", "", current.expire_time, current.qr_serial);

    let deadline = tokio::time::Instant::now() + Duration::from_secs(POLL_TIMEOUT_SECS);
    let mut last_status = String::new();
    loop {
        if tokio::time::Instant::now() >= deadline {
            write_status("timeout", "等待扫码超时", current.expire_time, current.qr_serial);
            bail!("timed out after {POLL_TIMEOUT_SECS}s waiting for scan");
        }
        match check_once(dy, signer, jar, device, &current.token).await {
            Ok(out) if out.error_code == 0 => {
                if out.status != last_status {
                    println!(
                        "status: {} (expires in {}s)",
                        out.status,
                        current.expire_time.saturating_sub(now_secs())
                    );
                    write_status(&out.status, &out.description, current.expire_time, current.qr_serial);
                    last_status = out.status.clone();
                }
                match out.status.as_str() {
                    "new" | "scanned" => {}
                    "confirmed" => {
                        println!("confirmed!");
                        match out.redirect_url {
                            Some(u) => {
                                follow_redirect(dy, jar, &u).await?;
                                write_status("done", "", current.expire_time, current.qr_serial);
                            }
                            None => {
                                write_status("error", "confirmed 但没有 redirect_url", current.expire_time, current.qr_serial);
                                bail!("confirmed but no redirect_url in response");
                            }
                        }
                        return Ok(());
                    }
                    "expired" => {
                        current = fetch_qrcode(dy).await?;
                        last_status.clear();
                    }
                    other => println!("unhandled status {other:?}"),
                }
            }
            Ok(out) if out.status == "expired" || out.description.contains("过期") => {
                current = fetch_qrcode(dy).await?;
                last_status.clear();
            }
            // 2156/2046: the scanned token went stale (e.g. the phone did not
            // confirm before the ~60s QR lifetime ran out). Get a new QR.
            Ok(out) if out.error_code == 2156 || out.error_code == 2046 => {
                println!(
                    "check_qrconnect error_code={} ({}), refreshing QR",
                    out.error_code, out.description
                );
                current = fetch_qrcode(dy).await?;
                last_status.clear();
            }
            // 7: polling too fast; back off instead of failing.
            Ok(out) if out.error_code == 7 => {
                println!("check_qrconnect rate limited (error_code=7), slowing down");
                tokio::time::sleep(Duration::from_secs(3)).await;
            }
            Ok(out) => {
                let msg = format!("error_code={} description={}", out.error_code, out.description);
                write_status("error", &msg, current.expire_time, current.qr_serial);
                bail!("check_qrconnect rejected: {msg}");
            }
            Err(e) => println!("poll error (will retry): {e:#}"),
        }
        tokio::time::sleep(Duration::from_secs(POLL_INTERVAL_SECS)).await;
    }
}

/// Follow the redirect chain after confirmation with the shared cookie jar and
/// persist whatever cookies Douyin set. Never prints cookie values.
async fn follow_redirect(dy: &reqwest::Client, jar: &Arc<Jar>, first: &str) -> Result<()> {
    let mut next = if first.starts_with("http") {
        first.to_string()
    } else {
        url::Url::parse("https://www.douyin.com/")?.join(first)?.to_string()
    };
    let mut seen_names: Vec<String> = Vec::new();
    for hop in 0..8 {
        let host = host_of(&next);
        if !(host == "douyin.com" || host.ends_with(".douyin.com")) {
            bail!("refusing to follow redirect to non-douyin host: {host}");
        }
        println!("hop {hop}: {host}{}", path_of(&next));
        let resp = dy
            .get(&next)
            .header("accept", "text/html,application/xhtml+xml,application/json;q=0.9,*/*;q=0.8")
            .header("referer", REFERER)
            .send()
            .await
            .context("follow redirect")?;
        let status = resp.status();
        for v in resp.headers().get_all("set-cookie") {
            if let Ok(s) = v.to_str() {
                if let Some((name, _)) = s.split_once('=') {
                    if !seen_names.iter().any(|n| n == name) {
                        seen_names.push(name.to_string());
                    }
                }
            }
        }
        let location = resp
            .headers()
            .get("location")
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        let _ = resp.bytes().await?;
        println!(
            "  -> http {status}, next: {}",
            location
                .as_deref()
                .map(|l| format!("{}{}", host_of(l), path_of(l)))
                .unwrap_or_else(|| "-".into())
        );
        match location {
            Some(loc) if (300..400).contains(&status.as_u16()) => {
                next = if loc.starts_with("http") {
                    loc
                } else {
                    url::Url::parse(&next)?.join(&loc)?.to_string()
                };
            }
            _ => break,
        }
    }
    println!("set-cookie names seen: {seen_names:?}");
    save_session(jar, &seen_names)
}

fn save_session(jar: &Arc<Jar>, seen: &[String]) -> Result<()> {
    let url = url::Url::parse("https://www.douyin.com/")?;
    let mut cookies = serde_json::Map::new();
    if let Some(header) = jar.cookies(&url) {
        if let Ok(raw) = header.to_str() {
            for pair in raw.split(';') {
                if let Some((k, v)) = pair.trim().split_once('=') {
                    cookies.insert(k.to_string(), Value::String(v.to_string()));
                }
            }
        }
    }
    let names: Vec<String> = cookies.keys().cloned().collect();
    let count = names.len();
    fs::create_dir_all(PROBE_DIR)?;
    let doc = json!({ "saved_at": now_secs(), "cookies": Value::Object(cookies) });
    fs::write(SESSION_FILE, serde_json::to_vec_pretty(&doc)?)?;
    println!(
        "session saved to {SESSION_FILE} ({count} cookies for www.douyin.com: {names:?}; set-cookie seen: {seen:?})"
    );
    Ok(())
}

/// Load `.probe/session.json` into the jar and call a login-required endpoint,
/// proving the saved session is still valid in a brand-new process.
async fn cmd_whoami(dy: &reqwest::Client, jar: &Jar) -> Result<()> {
    load_session_cookies(jar)?;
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
    match d.as_object() {
        Some(obj) => {
            println!("http {status} logged in; account fields: {}", obj.keys().cloned().collect::<Vec<_>>().join(", "));
            for k in ["user_id", "nickname", "unique_id", "short_id", "avatar_url", "is_visitor_account", "screen_name", "name"] {
                if let Some(x) = d.get(k) {
                    if !x.is_null() {
                        println!("{k}: {x}");
                    }
                }
            }
        }
        None => println!("http {status} not logged in; raw: {}", &text[..text.len().min(300)]),
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Protobuf wire helpers & Douyin IM (imapi.douyin.com)
// ---------------------------------------------------------------------------

const IMAPI: &str = "https://imapi.douyin.com";
/// Chrome sends cookies in creation order; replay that wire order so the
/// Cookie header looks identical to the browser's (seen in live captures).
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
fn ordered_cookie_header(raw: &str) -> String {
    let pairs: Vec<(&str, &str)> = raw
        .split(';')
        .filter_map(|part| {
            let p = part.trim();
            if p.is_empty() { return None; }
            match p.split_once('=') {
                Some((k, v)) => Some((k.trim(), v)),
                None => Some((p, "")),
            }
        })
        .collect();
    let rank = |name: &str| -> usize {
        BROWSER_COOKIE_ORDER.iter().position(|n| *n == name).unwrap_or(usize::MAX)
    };
    let mut indexed: Vec<(usize, usize, (&str, &str))> = pairs
        .into_iter()
        .enumerate()
        .map(|(i, (k, v))| (rank(k), i, (k, v)))
        .collect();
    indexed.sort_by_key(|(r, i, _)| (*r, *i));
    indexed
        .into_iter()
        .map(|(_, _, (k, v))| if v.is_empty() { k.to_string() } else { format!("{k}={v}") })
        .collect::<Vec<_>>()
        .join("; ")
}
/// Like a fresh page load of the official SDK: request ids start around 10001
/// and increase by one per packet.
static IM_SEQ: AtomicU64 = AtomicU64::new(10000);
fn next_seq() -> u64 {
    IM_SEQ.fetch_add(1, Ordering::Relaxed) + 1
}

fn pb_varint(mut n: u64) -> Vec<u8> {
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

fn pb_uint(field: u64, n: u64) -> Vec<u8> {
    let mut out = pb_varint((field << 3) | 0);
    out.extend(pb_varint(n));
    out
}

fn pb_bytes(field: u64, bytes: &[u8]) -> Vec<u8> {
    let mut out = pb_varint((field << 3) | 2);
    out.extend(pb_varint(bytes.len() as u64));
    out.extend_from_slice(bytes);
    out
}

fn pb_str(field: u64, s: &str) -> Vec<u8> {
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

#[derive(Clone, Copy)]
enum PbVal<'a> {
    Varint(u64),
    Bytes(&'a [u8]),
}

fn pb_parse(buf: &[u8]) -> Option<Vec<(u64, PbVal<'_>)>> {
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
    fields.iter().find(|(f, _)| *f == num).map(|(_, v)| *v)
}

fn pb_get_bytes<'a>(fields: &[(u64, PbVal<'a>)], num: u64) -> Option<&'a [u8]> {
    match pb_get(fields, num) {
        Some(PbVal::Bytes(b)) => Some(b),
        _ => None,
    }
}

fn pb_get_uint(fields: &[(u64, PbVal<'_>)], num: u64) -> Option<u64> {
    match pb_get(fields, num) {
        Some(PbVal::Varint(v)) => Some(v),
        _ => None,
    }
}

fn gen_uuid() -> String {
    let mut h: Vec<char> = random_hex(16).chars().collect();
    h[12] = '4';
    h[16] = ['8', '9', 'a', 'b'][rand::rng().random_range(0..4)];
    let s: String = h.into_iter().collect();
    format!("{}-{}-{}-{}-{}", &s[0..8], &s[8..12], &s[12..16], &s[16..20], &s[20..32])
}

fn load_session_cookies(jar: &Jar) -> Result<()> {
    let raw = fs::read_to_string(SESSION_FILE).with_context(|| format!("no {SESSION_FILE}; run `probe poll` first"))?;
    let v: Value = serde_json::from_str(&raw)?;
    let domains = v["cookie_domains"].as_object();
    let mut skipped = 0usize;
    if let Some(map) = v["cookies"].as_object() {
        for (k, val) in map {
            if k.is_empty() {
                skipped += 1;
                continue;
            }
            if let Some(s) = val.as_str() {
                let domain = domains.and_then(|d| d.get(k)).and_then(Value::as_str);
                // Browser exports can contain cookies our simple jar rejects;
                // skip those instead of failing the whole send.
                if seed_cookie_domain(jar, k, s, domain).is_err() {
                    skipped += 1;
                }
            }
        }
    }
    if skipped > 0 {
        println!("session cookies: skipped {skipped} unusable entries");
    }
    Ok(())
}

/// Outer request envelope of the current web IM SDK (protobuf, not JSON).
/// Mirrors the 2026-12 browser capture: empty SDK version/channel, `flow-tag:
/// new` headers, and zero-length fields 10/12/13 (field 14 is "0").
#[allow(clippy::too_many_arguments)]
fn im_envelope(cmd: u64, seq: u64, body_field: u64, body: &[u8], identity: Option<&(String, String)>, f6: u64, ua: &str) -> Vec<u8> {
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
        headers.push(("identity_security_token", json!({ "token": token }).to_string()));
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

/// The SDK asks passport for a short-lived token that must accompany sends.
fn jar_cookie_header(jar: &Jar, url: &str) -> Option<String> {
    let u = url::Url::parse(url).ok()?;
    jar.cookies(&u).and_then(|h| h.to_str().ok().map(str::to_string))
}

async fn fetch_identity_token(
    dy: &reqwest::Client,
    signer: &Signer,
    jar: &Jar,
    timestamp: Option<u64>,
) -> Result<Option<(String, String)>> {
    let raw_cookie = jar_cookie_header(jar, "https://www.douyin.com/");
    let cookie = raw_cookie.as_deref().map(ordered_cookie_header);
    let signed = signer.identity_token(cookie.as_deref(), timestamp).await?;
    let ch_ua = sec_ch_ua(&signer.ua);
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
    println!("identity request headers: {:?}", signed.headers.keys().collect::<Vec<_>>());
    let resp = req.send().await.context("request identity security token")?;
    let status = resp.status();
    let text = resp.text().await?;
    let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    let d = &v["data"];
    let tok = d["identity_security_token"].as_str().filter(|s| !s.is_empty());
    let dev = d["device_id"]
        .as_str()
        .map(str::to_string)
        .or_else(|| d["device_id"].as_u64().map(|x| x.to_string()))
        .unwrap_or_default();
    println!(
        "identity token: http {status} error_code={} token_len={} device_id={}",
        d["error_code"],
        tok.map(str::len).unwrap_or(0),
        dev
    );
    Ok(tok.map(|t| (t.to_string(), dev)))
}

/// Pull the conversation's short id / type / ticket from get_message_by_init.
/// `ticket` is per-session and must come from the same session that sends.
async fn im_fetch_ticket(
    dy: &reqwest::Client,
    ua: &str,
    conversation_id: &str,
) -> Result<(u64, u64)> {
    let body = im_envelope(2043, next_seq(), 2043, &pb_uint(2, 0), None, 1, ua);
    let resp = dy
        .post(format!("{IMAPI}/v1/message/get_message_by_init"))
        .header("accept", "application/x-protobuf")
        .header("content-type", "application/x-protobuf")
        .header("referer", "https://www.douyin.com/")
        .body(body)
        .send()
        .await
        .context("request get_message_by_init")?;
    let status = resp.status();
    let bytes = resp.bytes().await?;
    let top = pb_parse(&bytes)
        .ok_or_else(|| anyhow!("init response not protobuf (http {status}, {} bytes)", bytes.len()))?;
    let msg = pb_get_bytes(&top, 4)
        .map(|b| String::from_utf8_lossy(b).to_string())
        .unwrap_or_default();
    if msg != "OK" {
        bail!("get_message_by_init rejected: message={msg:?} code={:?}", pb_get_uint(&top, 5));
    }
    let resp_body = pb_get_bytes(&top, 6).ok_or_else(|| anyhow!("init response has no body"))?;
    let rb = pb_parse(resp_body).ok_or_else(|| anyhow!("bad response body"))?;
    let init = pb_get_bytes(&rb, 2043).ok_or_else(|| anyhow!("init response missing field 2043"))?;
    let blocks = pb_parse(init).ok_or_else(|| anyhow!("bad init body"))?;
    let mut count = 0usize;
    for (f, val) in &blocks {
        if *f != 1 {
            continue;
        }
        let PbVal::Bytes(block) = val else { continue };
        count += 1;
        // block = { 1: conversation info, 2: repeated messages, ... }
        let Some(bf) = pb_parse(block) else { continue };
        let Some(conv) = pb_get_bytes(&bf, 1) else { continue };
        let Some(cf) = pb_parse(conv) else { continue };
        let Some(cid) = pb_get_bytes(&cf, 1) else { continue };
        if cid != conversation_id.as_bytes() {
            continue;
        }
        let short = pb_get_uint(&cf, 2).ok_or_else(|| anyhow!("conversation has no short id"))?;
        let ctype = pb_get_uint(&cf, 3).unwrap_or(1);
        return Ok((short, ctype));
    }
    bail!("conversation {conversation_id} not found in get_message_by_init ({count} blocks)")
}

/// Fetch a fresh conversation ticket via IMCMD 610 `v2/conversation/get_info_list`.
/// The ticket in get_message_by_init's conversation info is a stale/different
/// value; the server only accepts the one returned by this call.
///
/// Also returns the clock offset (server ms - local ms) measured from the
/// response envelope's server timestamps (fields 10/11). The SDK sends
/// `s:stime` in server-calibrated time; this machine's clock runs ~1.5s fast,
/// so sending raw local time makes stime lie in the server's future and the
/// send is rejected.
async fn im_fetch_send_ticket(
    dy: &reqwest::Client,
    ua: &str,
    conversation_id: &str,
    conv_type: u64,
    short_id: u64,
) -> Result<(String, i64, Option<u64>)> {
    let mut item = Vec::new();
    item.extend(pb_str(1, conversation_id));
    item.extend(pb_uint(2, short_id));
    item.extend(pb_uint(3, conv_type));
    // RequestBody.610 = { 1: repeated conversation item }
    let body = im_envelope(610, next_seq(), 610, &pb_bytes(1, &item), None, 1, ua);
    let resp = dy
        .post(format!("{IMAPI}/v2/conversation/get_info_list"))
        .header("accept", "application/x-protobuf")
        .header("content-type", "application/x-protobuf")
        .header("referer", "https://www.douyin.com/")
        .body(body)
        .send()
        .await
        .context("request conversation/get_info_list")?;
    let status = resp.status();
    let bytes = resp.bytes().await?;
    let recv_ms = now_millis() as i64;
    let Some(top) = pb_parse(&bytes) else {
        bail!(
            "get_info_list non-protobuf http {status} {} bytes hex={} text={:?}",
            bytes.len(),
            hex_lower(&bytes[..bytes.len().min(64)]),
            String::from_utf8_lossy(&bytes[..bytes.len().min(160)])
        );
    };
    let msg = pb_get_bytes(&top, 4).map(|b| String::from_utf8_lossy(b).to_string()).unwrap_or_default();
    let code = pb_get_uint(&top, 5).unwrap_or(u64::MAX);
    if msg != "OK" {
        bail!("get_info_list rejected: message={msg:?} code={code}");
    }
    let server_ms = pb_get_uint(&top, 11)
        .or_else(|| pb_get_uint(&top, 10))
        .ok_or_else(|| anyhow!("get_info_list response has no server timestamp"))? as i64;
    let clock_offset_ms = server_ms - recv_ms;
    // The response envelope carries my_uid in field 13 (needed by the action report).
    let my_uid = pb_get_uint(&top, 13).filter(|v| *v != 0);
    let rb = pb_parse(pb_get_bytes(&top, 6).ok_or_else(|| anyhow!("get_info_list response has no body"))?)
        .ok_or_else(|| anyhow!("bad get_info_list response body"))?;
    let list = pb_get_bytes(&rb, 610).ok_or_else(|| anyhow!("get_info_list response missing field 610"))?;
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
        return Ok((ticket.to_string(), clock_offset_ms, my_uid));
    }
    bail!("conversation {conversation_id} missing from get_info_list response")
}

/// Own uid fallback for a direct conversation id laid out as
/// `0:1:<peer_uid>:<my_uid>`.
fn uid_from_conversation_id(conversation_id: &str) -> Option<u64> {
    match conversation_id.split(':').collect::<Vec<_>>().as_slice() {
        ["0", "1", _, me] => me.parse::<u64>().ok().filter(|v| *v != 0),
        _ => None,
    }
}

/// Registers the outgoing message via the web app's consistency action report
/// (`POST www.douyin.com/aweme/v1/im/consistency/action/report`) before
/// `message/send`. Without it the message fails validation (8610). In dry-run
/// mode the report request is built and printed but not posted.
#[allow(clippy::too_many_arguments)]
async fn im_send_action_report(
    dy: &reqwest::Client,
    signer: &Signer,
    jar: &Jar,
    device: &Device,
    conversation_id: &str,
    short_id: u64,
    my_uid: u64,
    cmid: &str,
    content: &str,
    message_type: u64,
    action_time_ms: u64,
) -> Result<()> {
    let fp = jar_cookie(jar, "s_v_web_id")
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| device.s_v_web_id.clone());
    let raw_cookie = jar_cookie_header(jar, "https://www.douyin.com/");
    let cookie = raw_cookie.as_deref().map(ordered_cookie_header);
    let access_key = douyin_fire_backend::config::load_file()
        .ok()
        .and_then(|f| f.douyin.im_report_access_key)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let mut payload = json!({
        "base": NEXT,
        "fp": fp,
        "uid": my_uid.to_string(),
        "conversation_id": conversation_id,
        "conversation_short_id": short_id.to_string(),
        "client_message_id": cmid,
        "content": content,
        "message_type": message_type,
        "action_time_ms": action_time_ms,
    });
    if let Some(key) = access_key {
        payload["access_key"] = Value::String(key);
    }
    if let Some(c) = cookie.as_deref() {
        payload["cookie"] = Value::String(c.to_string());
    }
    let signed = signer.im_report(&payload).await.context("build action report request")?;
    if probe_cfg().dump {
        let _ = fs::write(".probe/last_report_url.txt", &signed.url);
        let _ = fs::write(".probe/last_report_body.json", &signed.body);
    }
    if probe_cfg().dry_run {
        println!("dry-run: action report url {}", signed.url);
        println!("dry-run: action report body_len={}", signed.body.len());
        return Ok(());
    }
    let ch_ua = sec_ch_ua(&signer.ua);
    let mut req = dy
        .post(&signed.url)
        .header("accept", "*/*")
        .header("accept-language", "zh-CN")
        .header("content-type", "application/json")
        .header("origin", "https://www.douyin.com")
        .header("referer", "https://www.douyin.com/chat?isPopup=1")
        .header("priority", "u=1, i")
        .header("x-secsdk-csrf-token", "DOWNGRADE")
        .header("sec-ch-ua", ch_ua.as_str())
        .header("sec-ch-ua-mobile", "?0")
        .header("sec-ch-ua-platform", "\"Windows\"")
        .header("sec-fetch-site", "same-origin")
        .header("sec-fetch-mode", "cors")
        .header("sec-fetch-dest", "empty");
    if let Some(c) = cookie.as_deref() {
        req = req.header("cookie", c);
    }
    let resp = req
        .body(signed.body)
        .send()
        .await
        .context("request im consistency action report")?;
    let status = resp.status();
    let text = resp.text().await?;
    let preview: String = text.trim().chars().take(160).collect();
    println!("action report: http {status} response={preview:?}");
    if !status.is_success() {
        bail!("action report rejected: http {status}");
    }
    if let Ok(v) = serde_json::from_str::<Value>(&text) {
        let code = v.get("status_code").and_then(Value::as_i64).unwrap_or(0);
        if code != 0 {
            let msg = v.get("status_msg").and_then(Value::as_str).unwrap_or("").trim();
            bail!(
                "action report rejected: {}",
                if msg.is_empty() { format!("status_code={code}") } else { format!("{msg} (status_code={code})") }
            );
        }
    }
    Ok(())
}

/// Send a fixed text to a conversation (P2P id like `0:1:<uid>:<uid>` or a group id).
async fn im_send(
    dy: &reqwest::Client,
    signer: &Signer,
    jar: &Jar,
    device: &Device,
    ua: &str,
    conversation_id: &str,
    text: &str,
) -> Result<()> {
    load_session_cookies(jar)?;
    // The signer's ticket-guard key must be the one the browser registered with
    // this session; a mismatch signs client-data the server will reject (and
    // can get the session revoked), so fail before touching imapi.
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
    let (short_id, conv_type) = im_fetch_ticket(dy, ua, conversation_id).await?;
    let (ticket, clock_offset_ms, my_uid) =
        im_fetch_send_ticket(dy, ua, conversation_id, conv_type, short_id).await?;
    let calibrated_now_ms = || (now_millis() as i128 + clock_offset_ms as i128).max(0) as u64;
    println!(
        "conversation: type={conv_type} short_id={short_id} ticket_len={} clock_offset_ms={clock_offset_ms}",
        ticket.len()
    );
    let cmid = gen_uuid();
    // Client timestamps must be server time (our local clock can be seconds
    // ahead); the new SDK sends them in `im_client_send_msg_time` style ext
    // fields instead of `s:stime`.
    let send_ms = calibrated_now_ms();
    let content = format!(
        r#"{{"aweType":700,"type":0,"richTextInfos":[],"text":{}}}"#,
        serde_json::to_string(text)?
    );
    // Fetch the identity token immediately before sending, as the browser does,
    // and with the same ticket-guard/dtrait session headers as the send.
    let identity_ts_secs = calibrated_now_ms() / 1000;
    let identity: Option<(String, String)> =
        if probe_cfg().prepare_identity_only {
            let raw_cookie = jar_cookie_header(jar, "https://www.douyin.com/");
            let cookie = raw_cookie.as_deref().map(ordered_cookie_header);
            let signed = signer.identity_token(cookie.as_deref(), Some(identity_ts_secs)).await?;
            let ch_ua = sec_ch_ua(&signer.ua);
            let mut hdr_pairs: Vec<(String, String)> = vec![
                ("accept".into(), "application/json, text/javascript".into()),
                ("accept-language".into(), "zh-CN".into()),
                ("referer".into(), "https://www.douyin.com/chat".into()),
                ("sec-ch-ua".into(), ch_ua),
                ("sec-ch-ua-mobile".into(), "?0".into()),
                ("sec-ch-ua-platform".into(), "\"Windows\"".into()),
                ("priority".into(), "u=1, i".into()),
                ("sec-fetch-site".into(), "same-origin".into()),
                ("sec-fetch-mode".into(), "cors".into()),
                ("sec-fetch-dest".into(), "empty".into()),
                ("x-tt-passport-trace-id".into(), signed.biz_trace_id.clone()),
            ];
            if let Some(csrf) = jar_cookie(jar, "passport_csrf_token") {
                hdr_pairs.push(("x-tt-passport-csrf-token".into(), csrf));
            }
            for (k, v) in &signed.headers {
                hdr_pairs.push((k.clone(), v.clone()));
            }
            hdr_pairs.push(("user-agent".into(), signer.ua.clone()));
            if let Some(c) = cookie.as_deref() {
                hdr_pairs.push(("cookie".into(), c.to_string()));
            }
            let doc = json!({
                "url": signed.url,
                "method": "GET",
                "headers": hdr_pairs.iter().map(|(k, v)| json!([k, v])).collect::<Vec<_>>(),
            });
            fs::write(".probe/last_prepared_identity.json", serde_json::to_vec(&doc)?)?;
            println!("prepared identity request written to .probe/last_prepared_identity.json");
            return Ok(());
        } else {
            // Browser order: consistency action report -> identity token -> send.
            // The report registers this client_message_id first; without it
            // message/send fails message validation (8610).
            let action_uid = my_uid
                .or_else(|| uid_from_conversation_id(conversation_id))
                .ok_or_else(|| {
                    anyhow!("get_info_list returned no my_uid; cannot build the action report")
                })?;
            im_send_action_report(
                dy,
                signer,
                jar,
                device,
                conversation_id,
                short_id,
                action_uid,
                &cmid,
                &content,
                7,
                send_ms,
            )
            .await?;
            if let Some(path) = probe_cfg().identity_token_file.clone().filter(|p| !p.trim().is_empty()) {
                let v: Value = serde_json::from_str(&fs::read_to_string(&path)?)?;
                let tok = v["identity_security_token"].as_str().unwrap_or_default().to_string();
                let dev = v["device_id"].as_str().unwrap_or_default().to_string();
                println!("identity token loaded from {path} (len {})", tok.len());
                Some((tok, dev))
            } else {
                fetch_identity_token(dy, signer, jar, Some(identity_ts_secs)).await?
            }
        };

    let send_ts_secs = send_ms / 1000;
    let send_ms_str = send_ms.to_string();
    let sdk_ms_str = (send_ms + 44).to_string();
    // Captured from this account's web client. A random id is rejected by the
    // server; in production read it from the user's IM config instead.
    let bubble_id = 7668630276347528713u64;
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
    // Message-level flags the current web SDK attaches as repeated field 12.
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
    // fp/verifyFp must equal the session's s_v_web_id cookie. For a session
    // created in a real browser that value differs from .probe/device.json.
    let fp = jar_cookie(jar, "s_v_web_id")
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| device.s_v_web_id.clone());
    if fp != device.s_v_web_id {
        println!("fp from session cookie (differs from device.json)");
    }
    let signed = signer.im_send(&fp, &body_b64, cookie.as_deref(), Some(send_ts_secs)).await?;
    // Security-SDK cookies/headers the browser attaches to message/send only.
    // The current browser SDK does not set a `bd_ticket_guard_client_data`
    // cookie (the client key travels in localStorage and the request header),
    // so don't inject a synthetic one.
    for (k, v) in &signed.cookies {
        if k == "bd_ticket_guard_client_data" {
            continue;
        }
        seed_cookie_domain(jar, k, v, None)?;
    }
    if probe_cfg().dump {
        let _ = fs::write(".probe/last_send_req.bin", &body);
        let _ = fs::write(".probe/last_send_url.txt", &signed.url);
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
    println!("send headers: {:?}", signed.headers.keys().collect::<Vec<_>>());
    if probe_cfg().prepare_only {
        // Write the exact prepared request (including the jar's Cookie header)
        // so an external Chrome-TLS transport can replay it for diagnosis.
        let mut hdr_pairs: Vec<(String, String)> = vec![
            ("accept".into(), "application/x-protobuf".into()),
            ("accept-language".into(), "zh-CN".into()),
            ("content-type".into(), "application/x-protobuf".into()),
            ("origin".into(), "https://www.douyin.com".into()),
            ("referer".into(), "https://www.douyin.com/".into()),
            ("sec-ch-ua".into(), ch_ua.clone()),
            ("sec-ch-ua-mobile".into(), "?0".into()),
            ("sec-ch-ua-platform".into(), "\"Windows\"".into()),
            ("priority".into(), "u=1, i".into()),
            ("sec-fetch-site".into(), "same-site".into()),
            ("sec-fetch-mode".into(), "cors".into()),
            ("sec-fetch-dest".into(), "empty".into()),
        ];
        for (k, v) in &signed.headers {
            hdr_pairs.push((k.clone(), v.clone()));
        }
        hdr_pairs.push(("user-agent".into(), ua.to_string()));
        if let Some(c) = cookie.as_deref() {
            hdr_pairs.push(("cookie".into(), c.to_string()));
        }
        if let Some((base, rest)) = signed.url.split_once("&a_bogus=") {
            let suffix = rest.find('&').map(|i| rest[i..].to_string()).unwrap_or_default();
            let sign_doc = json!({
                "base_url": base,
                "suffix": suffix,
                "body_b64": body_b64,
                "path": "/v1/message/send",
            });
            fs::write(".probe/prepare_for_browser_sign.json", serde_json::to_vec(&sign_doc)?)?;
        }
        let doc = json!({
            "url": signed.url,
            "method": "POST",
            "headers": hdr_pairs.iter().map(|(k, v)| json!([k, v])).collect::<Vec<_>>(),
            "body_b64": body_b64,
        });
        fs::write(".probe/last_prepared.json", serde_json::to_vec(&doc)?)?;
        println!("prepared request written to .probe/last_prepared.json");
        return Ok(());
    }
    if probe_cfg().dry_run {
        let names: Vec<String> = cookie
            .as_deref()
            .map(|c| c.split(';').filter_map(|p| p.trim().split_once('=').map(|(k, _)| k.to_string())).collect())
            .unwrap_or_default();
        println!("dry-run: url {}", signed.url);
        println!("dry-run: cookie_names({}) {:?}", names.len(), names);
        println!("dry-run: body_len={} headers={:?}", body.len(), signed.headers);
        return Ok(());
    }
    let resp = req
        .body(body)
        .send()
        .await
        .context("request message/send")?;
    let status = resp.status();
    let bytes = resp.bytes().await?;
    let Some(fields) = pb_parse(&bytes) else {
        bail!("send response not protobuf: http {status}, {} bytes, head {}", bytes.len(), hex_lower(&bytes[..bytes.len().min(24)]));
    };
    let cmd = pb_get_uint(&fields, 1).unwrap_or(0);
    let message = pb_get_bytes(&fields, 4).map(|b| String::from_utf8_lossy(b).to_string()).unwrap_or_default();
    let code = pb_get_uint(&fields, 5).unwrap_or(u64::MAX);
    let log_id = pb_get_bytes(&fields, 7).map(|b| String::from_utf8_lossy(b).to_string()).unwrap_or_default();
    println!("send: http {status} cmd={cmd} message={message:?} code={code} log_id={log_id}");
    if message != "OK" {
        if let Some(b) = pb_get_bytes(&fields, 6) {
            println!("  body: {}", hex_lower(&b[..b.len().min(64)]));
        }
        bail!("send rejected");
    }
    Ok(())
}

async fn cmd_send(
    dy: &reqwest::Client,
    signer: &Signer,
    jar: &Jar,
    device: &Device,
    args: &[String],
) -> Result<()> {
    let conversation_id = args.first().ok_or_else(|| anyhow!("usage: probe send <conversation_id> <text>"))?;
    let text = args[1..].join(" ");
    if text.trim().is_empty() {
        bail!("usage: probe send <conversation_id> <text>");
    }
    im_send(dy, signer, jar, device, &signer.ua, conversation_id, &text).await
}


/// Password login using credentials from `.probe/credentials.json`.
/// The file format is {"account": "<phone/email/username>", "password": "..."}.
/// Values are never printed.
async fn cmd_password_login(
    dy: &reqwest::Client,
    signer: &Signer,
    jar: &Arc<Jar>,
    device: &Device,
) -> Result<()> {
    let raw = fs::read_to_string(".probe/credentials.json")
        .context("missing .probe/credentials.json with {\"account\":...,\"password\":...}")?;
    let cred: Value = serde_json::from_str(&raw).context("parse .probe/credentials.json")?;
    let account = cred["account"].as_str().filter(|s| !s.is_empty()).ok_or_else(|| anyhow!("credentials.account missing"))?;
    let password = cred["password"].as_str().filter(|s| !s.is_empty()).ok_or_else(|| anyhow!("credentials.password missing"))?;

    let cookie = jar_cookie_header(jar, "https://www.douyin.com/");
    let req = signer
        .password_login(account, password, &device.s_v_web_id, cookie.as_deref())
        .await?;
    println!("password login request prepared (account len {}, password len {})", account.len(), password.len());

    let mut r = dy
        .post(&req.url)
        .header("accept", "application/json, text/javascript")
        .header("content-type", "application/x-www-form-urlencoded")
        .header("referer", "https://www.douyin.com/");
    for (k, v) in &req.headers {
        r = r.header(k.as_str(), v.as_str());
    }
    if let Some(csrf) = jar_cookie(jar, "passport_csrf_token") {
        r = r.header("x-tt-passport-csrf-token", csrf);
    }
    let resp = r.body(req.body).send().await.context("request password login")?;
    let status = resp.status();
    let text = resp.text().await?;
    let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    let d = &v["data"];
    println!(
        "password login: http {status} message={:?} error_code={} description={:?}",
        v["message"].as_str(),
        d["error_code"],
        d["description"].as_str().unwrap_or("")
    );
    if d["error_code"].as_i64() == Some(0) {
        let redirect = d["redirect_url"].as_str().or_else(|| v["redirect_url"].as_str());
        if let Some(u) = redirect {
            follow_redirect(dy, jar, u).await?;
        } else {
            save_session(jar, &[])?;
        }
        cmd_whoami(dy, jar).await?;
    } else if let Some(obj) = d.as_object() {
        let _ = fs::write(".probe/last_pwd_login.json", &text);
        let keys: Vec<&str> = obj.keys().map(String::as_str).collect();
        println!("response data keys: {keys:?}");
        for k in ["verify_ways", "pack_verify_way", "schema", "passport_scene", "verify_scene_desc", "desc_url", "account_flow"] {
            if let Some(val) = d.get(k) {
                let text = val.to_string();
                println!("  {k}: {}", &text[..text.len().min(600)]);
            }
        }
        if let Some(u) = d.get("url").and_then(Value::as_str) {
            println!("  url host/path: {} {}", host_of(u), path_of(u));
        }
        if let Some(cap) = d.get("captcha").and_then(Value::as_str) {
            println!("  captcha len: {}", cap.len());
        }
    } else {
        println!("raw: {}", &text[..text.len().min(300)]);
    }
    Ok(())
}

/// Debug switches from the `probe` section of `config.yml`, read once.
fn probe_cfg() -> &'static douyin_fire_backend::config::ProbeSection {
    static CFG: std::sync::OnceLock<douyin_fire_backend::config::ProbeSection> =
        std::sync::OnceLock::new();
    CFG.get_or_init(|| {
        douyin_fire_backend::config::load_file()
            .expect("read config.yml")
            .probe
    })
}

#[tokio::main]
async fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let signer = Signer::connect().await?;
    println!("signer: bdms={} ua={}...", signer.bdms, &signer.ua[..signer.ua.len().min(40)]);
    let jar = Arc::new(Jar::default());
    let dy = dy_client(&signer.ua, jar.clone())?;
    let device = ensure_device(&dy, &signer, &jar).await?;
    match signer.ticket_guard_cookies().await {
        Ok(tg) => {
            for (k, v) in &tg.cookies {
                // Keep client_data out of the cookie jar: current browser
                // sessions don't carry this cookie (only the header).
                if k == "bd_ticket_guard_client_data" {
                    continue;
                }
                seed_cookie_domain(&jar, k, v, None)?;
            }
            println!("ticket guard cookies: {:?}", tg.cookies.keys().collect::<Vec<_>>());
        }
        Err(e) => println!("ticket guard cookies unavailable: {e:#}"),
    }
    println!(
        "device: s_v_web_id={} ttwid={}",
        device.s_v_web_id,
        if device.ttwid.is_some() { "yes" } else { "no" }
    );
    match args.first().map(String::as_str) {
        Some("qrcode") => cmd_qrcode(&dy).await,
        Some("check") => cmd_check(&dy, &signer, &jar, &device, args.get(1).map(String::as_str)).await,
        Some("poll") => cmd_poll(&dy, &signer, &jar, &device).await,
        Some("whoami") => cmd_whoami(&dy, &jar).await,
        Some("send") => cmd_send(&dy, &signer, &jar, &device, &args[1..]).await,
        Some("pwd-login") => cmd_password_login(&dy, &signer, &jar, &device).await,
        _ => {
            eprintln!("usage: probe qrcode | probe check [token] | probe poll | probe whoami | probe send <conversation_id> <text>");
            Ok(())
        }
    }
}
