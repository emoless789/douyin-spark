//! Email verification codes: provider settings and delivery over HTTP or SMTP.
//!
//! Settings live in `app_settings` (key `email_settings`) so the admin console
//! can edit them. Secret values are masked on read and kept on write when the
//! client sends the mask back unchanged.

use crate::common::error::ApiError;
use crate::common::util::now_ms;
use crate::app::state::AppState;
use lettre::message::{Mailbox, MultiPart};
use lettre::transport::smtp::authentication::Credentials;
use lettre::{AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor};
use rand::Rng;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::time::Duration;

pub const SETTINGS_KEY: &str = "email_settings";
pub const SECRET_MASK: &str = "••••••••";
pub const PURPOSE_REGISTER: &str = "register";
pub const PURPOSE_CHANGE_EMAIL: &str = "email_change";
pub const PURPOSE_TEST: &str = "test";

/// Bundled HTML template for the verification email. Placeholders: `{{subject}}`,
/// `{{to}}`, `{{code}}`, `{{ttl}}`; values are HTML-escaped before substitution.
const VERIFICATION_HTML: &str = include_str!("email_templates/verification_code.html");

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct EmailSettings {
    /// Codes can be sent (provider configured and switched on). Registration
    /// always requires a valid code, so turning this off also stops sign-ups.
    pub enabled: bool,
    /// `http` or `smtp`.
    pub provider: String,
    pub code_ttl_minutes: i64,
    pub subject: String,
    pub http: HttpProvider,
    pub smtp: SmtpProvider,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct HttpProvider {
    pub method: String,
    pub url: String,
    pub headers: BTreeMap<String, String>,
    /// Request body template. Placeholders: `{{to}}`, `{{code}}`, `{{ttl}}`, `{{subject}}`,
    /// `{{html}}` (raw HTML email), `{{html_json}}` (HTML escaped for use inside a JSON string).
    pub body: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct SmtpProvider {
    pub host: String,
    pub port: u16,
    /// `tls` (implicit TLS), `starttls`, or `none`.
    pub tls: String,
    pub username: String,
    pub password: String,
    pub from: String,
}

impl Default for EmailSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            provider: "http".to_string(),
            code_ttl_minutes: 10,
            subject: "验证码".to_string(),
            http: HttpProvider {
                method: "POST".to_string(),
                url: String::new(),
                headers: BTreeMap::from([(
                    "Content-Type".to_string(),
                    "application/json".to_string(),
                )]),
                body: "{\"to\":\"{{to}}\",\"subject\":\"{{subject}}\",\"text\":\"您的验证码是 {{code}}，{{ttl}} 分钟内有效。\",\"html\":\"{{html_json}}\"}".to_string(),
            },
            smtp: SmtpProvider {
                host: String::new(),
                port: 465,
                tls: "tls".to_string(),
                username: String::new(),
                password: String::new(),
                from: String::new(),
            },
        }
    }
}

pub async fn load_settings(state: &AppState) -> Result<EmailSettings, ApiError> {
    match state.db.get_setting(SETTINGS_KEY).await? {
        Some(raw) => serde_json::from_str(&raw)
            .map_err(|e| ApiError::Internal(anyhow::anyhow!("corrupt email settings: {e}"))),
        None => Ok(EmailSettings::default()),
    }
}

fn is_secret_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    ["authorization", "key", "token", "secret", "password"]
        .iter()
        .any(|needle| lower.contains(needle))
}

/// Replaces secret values with the mask before they leave the server.
pub fn mask_secrets(mut settings: EmailSettings) -> EmailSettings {
    for (name, value) in settings.http.headers.iter_mut() {
        if is_secret_name(name) && !value.is_empty() {
            *value = SECRET_MASK.to_string();
        }
    }
    if !settings.smtp.password.is_empty() {
        settings.smtp.password = SECRET_MASK.to_string();
    }
    settings
}

/// Restores stored secrets where the client echoed back the mask.
pub fn restore_masked_secrets(incoming: &mut EmailSettings, stored: &EmailSettings) {
    for (name, value) in incoming.http.headers.iter_mut() {
        if value == SECRET_MASK {
            if let Some(old) = stored.http.headers.get(name) {
                *value = old.clone();
            }
        }
    }
    if incoming.smtp.password == SECRET_MASK {
        incoming.smtp.password = stored.smtp.password.clone();
    }
}

impl EmailSettings {
    /// Checks the fields needed by the selected provider.
    pub fn validate(&self) -> Result<(), String> {
        if !(1..=30).contains(&self.code_ttl_minutes) {
            return Err("验证码有效期需在 1–30 分钟之间".to_string());
        }
        if self.subject.trim().is_empty() {
            return Err("邮件标题不能为空".to_string());
        }
        match self.provider.as_str() {
            "http" => {
                let url = reqwest::Url::parse(self.http.url.trim())
                    .map_err(|_| "HTTP 接口地址格式不正确".to_string())?;
                if !matches!(url.scheme(), "http" | "https") {
                    return Err("HTTP 接口地址必须以 http:// 或 https:// 开头".to_string());
                }
                reqwest::Method::from_bytes(self.http.method.trim().to_uppercase().as_bytes())
                    .map_err(|_| "HTTP 方法不正确".to_string())?;
                if self.http.body.trim().is_empty() {
                    return Err("请填写请求体模板".to_string());
                }
            }
            "smtp" => {
                if self.smtp.host.trim().is_empty() {
                    return Err("SMTP 服务器地址不能为空".to_string());
                }
                if self.smtp.from.trim().parse::<Mailbox>().is_err() {
                    return Err("发件人地址格式不正确".to_string());
                }
                if !matches!(self.smtp.tls.as_str(), "tls" | "starttls" | "none") {
                    return Err("SMTP 加密方式不正确".to_string());
                }
            }
            _ => return Err("邮件通道只能是 http 或 smtp".to_string()),
        }
        Ok(())
    }
}

/// Six-digit code, zero padded.
pub fn generate_code() -> String {
    let n: u32 = rand::rng().random_range(0..1_000_000);
    format!("{n:06}")
}

/// Hash stored in `email_codes`; binds the code to its address.
pub fn code_hash(email_lower: &str, code: &str) -> String {
    crate::middleware::auth::token_hash(&format!("{email_lower}:{code}"))
}

struct Vars<'a> {
    to: &'a str,
    code: &'a str,
    ttl: i64,
    subject: &'a str,
    /// Rendered HTML email; only substituted into `{{html}}` / `{{html_json}}`.
    html: &'a str,
}

fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn render(template: &str, vars: &Vars<'_>) -> String {
    let rendered = template
        .replace("{{to}}", vars.to)
        .replace("{{code}}", vars.code)
        .replace("{{ttl}}", &vars.ttl.to_string())
        .replace("{{subject}}", vars.subject);
    // HTML goes in last so its content is never scanned for placeholders.
    let json_html = serde_json::to_string(vars.html).unwrap_or_default();
    rendered
        .replace("{{html_json}}", &json_html[1..json_html.len() - 1])
        .replace("{{html}}", vars.html)
}

/// Builds the HTML verification email from the bundled template.
fn render_html(to: &str, code: &str, ttl: i64, subject: &str) -> String {
    let escaped = Vars {
        to: &escape_html(to),
        code: &escape_html(code),
        ttl,
        subject: &escape_html(subject),
        html: "",
    };
    render(VERIFICATION_HTML, &escaped)
}

/// Sends a code using the configured provider. Errors are safe to show to the admin.
pub async fn send_code(settings: &EmailSettings, to: &str, code: &str) -> Result<(), String> {
    let html = render_html(to, code, settings.code_ttl_minutes, &settings.subject);
    let vars = Vars {
        to,
        code,
        ttl: settings.code_ttl_minutes,
        subject: &settings.subject,
        html: &html,
    };
    match settings.provider.as_str() {
        "http" => send_http(settings, &vars).await,
        "smtp" => send_smtp(settings, &vars).await,
        _ => Err("邮件通道未配置".to_string()),
    }
}

/// Writes one row to the admin send log. Logging is best effort: a database
/// error here is reported but never turns a delivered code into a failed request.
pub async fn record_attempt(
    state: &AppState,
    purpose: &str,
    to: &str,
    provider: &str,
    ip: &str,
    outcome: &Result<(), String>,
) {
    let (status, error) = match outcome {
        Ok(()) => ("sent", None),
        Err(message) => ("failed", Some(message.as_str())),
    };
    if let Err(err) = state
        .db
        .append_email_log(now_ms(), purpose, to, provider, status, error, ip)
        .await
    {
        tracing::warn!(error = %err, "failed to record email send log");
    }
}

async fn send_http(settings: &EmailSettings, vars: &Vars<'_>) -> Result<(), String> {
    let h = &settings.http;
    let url = render(h.url.trim(), vars);
    let method = reqwest::Method::from_bytes(h.method.trim().to_uppercase().as_bytes())
        .map_err(|_| "HTTP 方法不正确".to_string())?;
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|e| format!("创建 HTTP 客户端失败: {e}"))?;
    let mut req = client.request(method, url).body(render(&h.body, vars));
    let mut has_content_type = false;
    for (name, value) in &h.headers {
        let name = render(name, vars);
        if name.eq_ignore_ascii_case("content-type") {
            has_content_type = true;
        }
        req = req.header(name, render(value, vars));
    }
    if !has_content_type {
        req = req.header("content-type", "application/json");
    }
    let res = req.send().await.map_err(|e| format!("请求邮件接口失败: {e}"))?;
    let status = res.status();
    if status.is_success() {
        return Ok(());
    }
    let text = res.text().await.unwrap_or_default();
    let snippet: String = text.chars().take(200).collect();
    Err(format!("邮件接口返回 {status}: {snippet}"))
}

async fn send_smtp(settings: &EmailSettings, vars: &Vars<'_>) -> Result<(), String> {
    let s = &settings.smtp;
    let from: Mailbox = s
        .from
        .trim()
        .parse()
        .map_err(|_| "发件人地址格式不正确".to_string())?;
    let to: Mailbox = vars
        .to
        .parse()
        .map_err(|_| "收件人地址格式不正确".to_string())?;
    let text = render(
        "您的验证码是 {{code}}，{{ttl}} 分钟内有效。如非本人操作请忽略此邮件。",
        vars,
    );
    // Multipart/alternative: HTML for modern clients, plain text as fallback.
    let message = Message::builder()
        .from(from)
        .to(to)
        .subject(render(&settings.subject, vars))
        .multipart(MultiPart::alternative_plain_html(text, vars.html.to_string()))
        .map_err(|e| format!("构造邮件失败: {e}"))?;

    let mut builder = match s.tls.as_str() {
        "tls" => AsyncSmtpTransport::<Tokio1Executor>::relay(s.host.trim()),
        "starttls" => AsyncSmtpTransport::<Tokio1Executor>::starttls_relay(s.host.trim()),
        _ => Ok(AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(s.host.trim())),
    }
    .map_err(|e| format!("连接 SMTP 服务器失败: {e}"))?
    .port(s.port)
    .timeout(Some(Duration::from_secs(15)));
    if !s.username.is_empty() {
        builder = builder.credentials(Credentials::new(s.username.clone(), s.password.clone()));
    }
    builder
        .build()
        .send(message)
        .await
        .map(|_| ())
        .map_err(|e| format!("SMTP 发送失败: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_are_masked_and_restored() {
        let mut stored = EmailSettings::default();
        stored
            .http
            .headers
            .insert("Authorization".to_string(), "Bearer abc".to_string());
        stored.smtp.password = "pw".to_string();

        let masked = mask_secrets(stored.clone());
        assert_eq!(masked.http.headers["Authorization"], SECRET_MASK);
        assert_eq!(masked.smtp.password, SECRET_MASK);
        assert_eq!(masked.http.headers["Content-Type"], "application/json");

        let mut incoming = masked;
        restore_masked_secrets(&mut incoming, &stored);
        assert_eq!(incoming.http.headers["Authorization"], "Bearer abc");
        assert_eq!(incoming.smtp.password, "pw");
    }

    #[test]
    fn validate_checks_provider_fields() {
        let mut s = EmailSettings::default();
        assert!(s.validate().is_err(), "empty url must fail");
        s.http.url = "https://mail.example.com/send".to_string();
        assert!(s.validate().is_ok());
        s.provider = "smtp".to_string();
        assert!(s.validate().is_err(), "smtp needs host and from");
    }

    #[test]
    fn code_is_six_digits_and_hash_binds_address() {
        let code = generate_code();
        assert_eq!(code.len(), 6);
        assert!(code.chars().all(|c| c.is_ascii_digit()));
        assert_ne!(code_hash("a@x.com", "123456"), code_hash("b@x.com", "123456"));
    }

    #[test]
    fn html_template_fills_code_and_escapes_values() {
        let html = render_html("a@x.com", "123456", 10, "<b>验证码</b>");
        assert!(html.contains("123456"));
        assert!(html.contains("10 分钟"));
        assert!(html.contains("&lt;b&gt;验证码&lt;/b&gt;"));
        assert!(!html.contains("{{"), "all placeholders must be replaced");
    }

    #[test]
    fn default_http_body_embeds_html_as_valid_json() {
        let html = render_html("a@x.com", "654321", 10, "验证码");
        let vars = Vars {
            to: "a@x.com",
            code: "654321",
            ttl: 10,
            subject: "验证码",
            html: &html,
        };
        let body = render(&EmailSettings::default().http.body, &vars);
        let json: serde_json::Value = serde_json::from_str(&body).expect("body must stay valid JSON");
        assert_eq!(json["html"].as_str(), Some(html.as_str()));
        assert!(json["text"].as_str().unwrap().contains("654321"));
    }
}
