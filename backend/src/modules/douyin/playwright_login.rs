//! Playwright browser login helpers.
//!
//! The browser flow itself lives in [`super::DouyinCtx`]; this module holds the
//! frontend-facing snapshot type and the pure conversion of a finished worker
//! snapshot into the stored session shape used by every protocol login.

use super::signer::WorkerSnapshot;
use crate::domain::models::DouyinAccount;
use crate::infrastructure::db::StoredDouyinSession;
use anyhow::bail;
use serde::Serialize;
use std::collections::BTreeMap;

/// Snapshot returned by `POST /api/douyin/playwright` and
/// `GET /api/douyin/playwright/status`.
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct PlaywrightLoginSnapshot {
    /// `starting` | `waiting` | `done` | `error` | `cancelled` | `timeout` | `replaced`
    pub status: String,
    pub description: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account: Option<DouyinAccount>,
}

impl PlaywrightLoginSnapshot {
    pub fn new(status: impl Into<String>, description: impl Into<String>) -> Self {
        Self {
            status: status.into(),
            description: description.into(),
            account: None,
        }
    }

    pub fn done(account: DouyinAccount) -> Self {
        Self {
            status: "done".to_string(),
            description: String::new(),
            account: Some(account),
        }
    }

    pub fn from_worker(snapshot: &WorkerSnapshot) -> Self {
        let description = if snapshot.description.is_empty() && snapshot.status == "starting" {
            "正在打开浏览器…".to_string()
        } else {
            snapshot.description.clone()
        };
        Self::new(snapshot.status.clone(), description)
    }
}

/// Converts a finished worker snapshot into the stored session shape. Only
/// Douyin cookie names / values and their domain metadata are taken from the
/// worker; everything else in the snapshot is ignored.
pub fn stored_session_from_worker(
    snapshot: &WorkerSnapshot,
) -> anyhow::Result<StoredDouyinSession> {
    let mut cookies: BTreeMap<String, String> = BTreeMap::new();
    let mut domains: BTreeMap<String, String> = BTreeMap::new();
    for cookie in &snapshot.cookies {
        let name = cookie.name.trim();
        if name.is_empty() || cookie.value.is_empty() {
            continue;
        }
        cookies
            .entry(name.to_string())
            .or_insert_with(|| cookie.value.clone());
        if let Some(domain) = snapshot.cookie_domains.get(name) {
            domains.insert(name.to_string(), normalize_cookie_domain(domain));
        }
    }
    if cookies.is_empty() {
        bail!("浏览器未返回可用的抖音 Cookie");
    }
    if !cookies.contains_key("sessionid") && !cookies.contains_key("sessionid_ss") {
        bail!("浏览器登录会话缺少 sessionid");
    }
    Ok(StoredDouyinSession {
        cookies,
        cookie_domains: domains,
    })
}

/// Normalizes a cookie domain reported by the worker. Only `douyin.com` hosts
/// are accepted; anything else is clamped to the registrable domain so a
/// malformed value can never send Douyin cookies to another site.
pub fn normalize_cookie_domain(raw: &str) -> String {
    let cleaned = raw.trim().to_ascii_lowercase();
    let without_dot = cleaned.trim_start_matches('.');
    if without_dot == "douyin.com" {
        return "douyin.com".to_string();
    }
    if without_dot.ends_with(".douyin.com") && without_dot.len() > ".douyin.com".len() {
        return without_dot.to_string();
    }
    "douyin.com".to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::douyin::signer::WorkerCookie;

    fn snapshot(cookies: Vec<(&str, &str)>, domains: Vec<(&str, &str)>) -> WorkerSnapshot {
        WorkerSnapshot {
            status: "done".into(),
            description: String::new(),
            started_at: Some(1),
            finished_at: Some(2),
            cookies: cookies
                .into_iter()
                .map(|(name, value)| WorkerCookie {
                    name: name.into(),
                    value: value.into(),
                })
                .collect(),
            cookie_domains: domains
                .into_iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            account: None,
        }
    }

    #[test]
    fn worker_snapshot_maps_to_stored_session_with_domains() {
        let snap = snapshot(
            vec![
                ("sessionid", "sid"),
                ("sessionid_ss", "sid-ss"),
                ("ttwid", "tt"),
                ("empty", ""),
            ],
            vec![
                ("sessionid", ".douyin.com"),
                ("sessionid_ss", ".douyin.com"),
                ("ttwid", "www.douyin.com"),
            ],
        );
        let session = stored_session_from_worker(&snap).unwrap();
        assert_eq!(session.cookies.len(), 3);
        assert_eq!(session.cookies["sessionid"], "sid");
        assert!(!session.cookies.contains_key("empty"));
        assert_eq!(session.cookie_domains["sessionid"], "douyin.com");
        assert_eq!(session.cookie_domains["ttwid"], "www.douyin.com");
    }

    #[test]
    fn worker_snapshot_without_login_session_is_rejected() {
        let snap = snapshot(vec![("ttwid", "tt")], vec![]);
        assert!(stored_session_from_worker(&snap).is_err());
        let empty = snapshot(vec![], vec![]);
        assert!(stored_session_from_worker(&empty).is_err());
    }

    #[test]
    fn cookie_domains_are_clamped_to_douyin() {
        assert_eq!(normalize_cookie_domain(".douyin.com"), "douyin.com");
        assert_eq!(normalize_cookie_domain("www.douyin.com"), "www.douyin.com");
        assert_eq!(normalize_cookie_domain("sso.douyin.com"), "sso.douyin.com");
        assert_eq!(normalize_cookie_domain("evil.example.com"), "douyin.com");
        assert_eq!(normalize_cookie_domain("notdouyin.com"), "douyin.com");
        assert_eq!(normalize_cookie_domain(""), "douyin.com");
    }

    #[test]
    fn finished_snapshot_hides_cookies_from_the_frontend_payload() {
        let snap = snapshot(vec![("sessionid", "sid")], vec![("sessionid", "douyin.com")]);
        let payload = PlaywrightLoginSnapshot::from_worker(&snap);
        assert_eq!(payload.status, "done");
        let text = serde_json::to_string(&payload).unwrap();
        assert!(!text.contains("sid"));
        assert!(!text.contains("cookie"));
    }
}
