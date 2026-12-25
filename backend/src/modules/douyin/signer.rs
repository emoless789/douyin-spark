//! Client for the local Node signature sidecar (`signature/`).

use anyhow::{Context, Result, bail};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::time::Duration;

#[derive(Clone)]
pub struct Signer {
    base: String,
    token: Option<String>,
    http: reqwest::Client,
}

#[derive(Deserialize, Clone, Debug)]
pub struct Health {
    pub ok: bool,
    #[serde(default)]
    pub service: Option<String>,
    pub ua: String,
    pub bdms: String,
}

#[derive(Deserialize)]
struct SWebId {
    s_v_web_id: String,
}

#[derive(Deserialize)]
pub struct CheckQrRequest {
    pub url: String,
    pub body: String,
}

#[derive(Deserialize)]
pub struct IdentityTokenRequest {
    pub url: String,
    pub biz_trace_id: String,
    #[serde(default)]
    pub headers: HashMap<String, String>,
}

#[derive(Deserialize)]
pub struct TicketGuardCookies {
    #[serde(default)]
    pub cookies: HashMap<String, String>,
}

#[derive(Deserialize)]
pub struct PasswordLoginReply {
    pub url: String,
    pub body: String,
    #[serde(default)]
    pub headers: HashMap<String, String>,
}

#[derive(Deserialize)]
pub struct ImSendReply {
    pub url: String,
    #[serde(default)]
    pub headers: HashMap<String, String>,
    #[serde(default)]
    pub cookies: HashMap<String, String>,
}

#[derive(Deserialize)]
pub struct ImReportReply {
    pub url: String,
    pub body: String,
}

/// Inputs of the pre-send consistency action report; the sidecar encrypts
/// the action payload and signs the www.douyin.com report URL.
pub struct ImReportRequest<'a> {
    pub base: &'a str,
    pub fp: &'a str,
    pub uid: u64,
    pub conversation_id: &'a str,
    pub conversation_short_id: u64,
    pub client_message_id: &'a str,
    pub content: &'a str,
    pub message_type: u64,
    pub action_time_ms: u64,
    pub access_key: Option<&'a str>,
    pub cookie: Option<&'a str>,
}

#[derive(Deserialize)]
pub struct SignedRequest {
    pub url: String,
    #[serde(default)]
    pub a_bogus: String,
}

#[derive(Deserialize)]
struct MsToken {
    ms_token: String,
}

impl Signer {
    pub fn new(base: &str, token: Option<String>) -> Self {
        let http = reqwest::Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(15))
            .build()
            .expect("build signer HTTP client");
        Self {
            base: base.trim_end_matches('/').to_string(),
            token,
            http,
        }
    }

    fn apply_auth(&self, req: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        match &self.token {
            Some(token) => req.header("authorization", format!("Bearer {token}")),
            None => req,
        }
    }

    pub async fn health(&self) -> Result<Health> {
        let url = format!("{}/healthz", self.base);
        let resp = self
            .http
            .get(&url)
            .timeout(Duration::from_millis(1500))
            .send()
            .await
            .with_context(|| format!("signer not reachable at {url}"))?;
        let status = resp.status();
        let text = resp.text().await?;
        if !status.is_success() {
            bail!("signer /healthz returned http {status}: {text}");
        }
        let health: Health = serde_json::from_str(&text)
            .with_context(|| format!("signer /healthz invalid json: {text}"))?;
        if !health.ok {
            bail!("signer reported unhealthy");
        }
        Ok(health)
    }

    /// Checks that the sidecar accepts our token without signing anything.
    /// The auth gate runs before any route, and the empty body then fails
    /// field validation, so 401/403 means the token is wrong and any other
    /// non-5xx answer means it was accepted.
    pub async fn verify_token(&self) -> Result<()> {
        let url = format!("{}/passport/check_qrconnect", self.base);
        let resp = self
            .apply_auth(self.http.post(&url).json(&json!({})))
            .timeout(Duration::from_millis(1500))
            .send()
            .await
            .with_context(|| format!("signer not reachable at {url}"))?;
        let status = resp.status();
        if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
            bail!("signer rejected the token (http {status}); signer.token must match the sidecar's token");
        }
        if status.is_server_error() {
            bail!("signer token check returned http {status}");
        }
        Ok(())
    }

    async fn get_json<T: serde::de::DeserializeOwned>(&self, path: &str) -> Result<T> {
        let url = format!("{}{}", self.base, path);
        let resp = self
            .apply_auth(self.http.get(&url))
            .send()
            .await
            .with_context(|| format!("call signer {path}"))?;
        let status = resp.status();
        let text = resp.text().await?;
        if !status.is_success() {
            bail!("signer {path} returned http {status}: {text}");
        }
        serde_json::from_str(&text)
            .with_context(|| format!("signer {path} returned invalid json: {text}"))
    }

    async fn post_json<T: serde::de::DeserializeOwned>(
        &self,
        path: &str,
        payload: &Value,
    ) -> Result<T> {
        let url = format!("{}{}", self.base, path);
        let resp = self
            .apply_auth(self.http.post(&url))
            .json(payload)
            .send()
            .await
            .with_context(|| format!("call signer {path}"))?;
        let status = resp.status();
        let text = resp.text().await?;
        if !status.is_success() {
            bail!("signer {path} returned http {status}: {text}");
        }
        serde_json::from_str(&text)
            .with_context(|| format!("signer {path} returned invalid json: {text}"))
    }

    pub async fn new_s_v_web_id(&self) -> Result<String> {
        let v: SWebId = self.get_json("/s_v_web_id").await?;
        Ok(v.s_v_web_id)
    }

    pub async fn check_qrconnect(&self, fp: &str, token: &str) -> Result<CheckQrRequest> {
        self.post_json(
            "/passport/check_qrconnect",
            &json!({ "fp": fp, "token": token }),
        )
        .await
    }

    pub async fn identity_token(
        &self,
        cookie: Option<&str>,
        timestamp: Option<u64>,
    ) -> Result<IdentityTokenRequest> {
        let mut payload = json!({});
        if let Some(c) = cookie {
            payload["cookie"] = Value::String(c.to_string());
        }
        if let Some(ts) = timestamp {
            payload["timestamp"] = json!(ts);
        }
        self.post_json("/passport/identity_token", &payload).await
    }

    pub async fn password_login(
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

    pub async fn ticket_guard_cookies(&self) -> Result<TicketGuardCookies> {
        self.get_json("/ticket_guard").await
    }

    /// The browser-session `msToken` the sidecar stamps into signed web requests.
    pub async fn ms_token(&self) -> Result<String> {
        let v: MsToken = self.get_json("/ms_token").await?;
        if v.ms_token.is_empty() {
            bail!("signer returned an empty ms_token");
        }
        Ok(v.ms_token)
    }

    /// Signs an arbitrary douyin.com web request with `a_bogus`; returns the
    /// full URL (with `a_bogus` appended) to send.
    pub async fn sign_request(
        &self,
        url: &str,
        method: &str,
        body: Option<&str>,
        headers: &HashMap<String, String>,
        cookie: Option<&str>,
    ) -> Result<SignedRequest> {
        let mut payload = json!({
            "url": url,
            "method": method,
            "headers": headers,
        });
        if let Some(b) = body {
            payload["body"] = Value::String(b.to_string());
        }
        if let Some(c) = cookie {
            payload["cookie"] = Value::String(c.to_string());
        }
        self.post_json("/sign", &payload).await
    }

    pub async fn im_send(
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

    /// Builds and signs the pre-send consistency action report. The returned
    /// body must be posted verbatim to the returned URL before `message/send`.
    pub async fn im_report(&self, req: &ImReportRequest<'_>) -> Result<ImReportReply> {
        let mut payload = json!({
            "base": req.base,
            "fp": req.fp,
            "uid": req.uid.to_string(),
            "conversation_id": req.conversation_id,
            "conversation_short_id": req.conversation_short_id.to_string(),
            "client_message_id": req.client_message_id,
            "content": req.content,
            "message_type": req.message_type,
            "action_time_ms": req.action_time_ms,
        });
        if let Some(key) = req.access_key.filter(|k| !k.trim().is_empty()) {
            payload["access_key"] = Value::String(key.trim().to_string());
        }
        if let Some(c) = req.cookie {
            payload["cookie"] = Value::String(c.to_string());
        }
        self.post_json("/im/report", &payload).await
    }
}
