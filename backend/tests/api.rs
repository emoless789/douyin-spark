use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode, header};
use chrono::{Local, TimeZone};
use douyin_fire_backend::config::Config;
use douyin_fire_backend::domain::models::DouyinAccount;
use douyin_fire_backend::infrastructure::db::Db;
use douyin_fire_backend::infrastructure::email::{EmailSettings, PURPOSE_REGISTER, SETTINGS_KEY, code_hash};
use douyin_fire_backend::app::scheduler;
use douyin_fire_backend::app::state::AppState;
use douyin_fire_backend::app::api;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;
use uuid::Uuid;

fn test_cfg() -> Config {
    Config {
        bind_addr: "127.0.0.1:0".to_string(),
        database_url: "postgres://unused".to_string(),
        signer_url: "http://127.0.0.1:9".to_string(),
        signer_token: None,
        douyin_web_base: "https://www.douyin.com".to_string(),
        douyin_imapi_base: "https://imapi.douyin.com".to_string(),
        douyin_im_report_access_key: None,
        cors_origins: vec![
            "http://localhost:5173".to_string(),
            "http://127.0.0.1:5173".to_string(),
        ],
        cookie_secure: false,
        device_path: std::env::temp_dir().join(format!("spark-test-device-{}.json", Uuid::new_v4())),
        scheduler_enabled: false,
        scheduler_interval_secs: 15,
        session_ttl_secs: 3600,
        playwright_url: "http://127.0.0.1:9".to_string(),
        playwright_token: None,
        playwright_auto_start: false,
        playwright_command: "node".to_string(),
        playwright_worker_dir: std::env::temp_dir(),
        playwright_executable: String::new(),
        playwright_headless: false,
        playwright_timeout_minutes: 10,
    }
}

fn test_database_url() -> String {
    douyin_fire_backend::config::test_database_url()
}

async fn test_state() -> (AppState, Router) {
    let cfg = test_cfg();
    let db = Db::connect_isolated(&test_database_url())
        .await
        .expect("connect test database");
    let state = AppState::new(cfg, db);
    enable_email_codes(&state).await;
    let app = api::app(state.clone());
    (state, app)
}

/// Sign-up always needs a verification code. Tests switch the channel on and
/// seed a known code for each address instead of calling a mail provider.
const TEST_CODE: &str = "123456";

async fn enable_email_codes(state: &AppState) {
    let settings = EmailSettings {
        enabled: true,
        ..Default::default()
    };
    state
        .db
        .put_setting(SETTINGS_KEY, &serde_json::to_string(&settings).unwrap())
        .await
        .expect("enable email codes");
}

async fn register_req(state: &AppState, mut body: Value) -> Request<Body> {
    let email = body["email"].as_str().expect("email").to_lowercase();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_millis() as i64;
    state
        .db
        .save_email_code(&email, PURPOSE_REGISTER, &code_hash(&email, TEST_CODE), now, now + 600_000)
        .await
        .expect("seed code");
    body["code"] = json!(TEST_CODE);
    json_req("POST", "/api/auth/register", body, None)
}

async fn send(app: &Router, req: Request<Body>) -> (StatusCode, HeaderMap, Value) {
    let res = app.clone().oneshot(req).await.expect("request");
    let status = res.status();
    let headers = res.headers().clone();
    let bytes = res.into_body().collect().await.expect("body").to_bytes();
    let value = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap_or(Value::Null)
    };
    (status, headers, value)
}

fn get_req(path: &str, cookie: Option<&str>) -> Request<Body> {
    let mut builder = Request::builder().method("GET").uri(path);
    if let Some(cookie) = cookie {
        builder = builder.header(header::COOKIE, cookie);
    }
    builder.body(Body::empty()).unwrap()
}

fn json_req(method: &str, path: &str, body: Value, cookie: Option<&str>) -> Request<Body> {
    let mut builder = Request::builder()
        .method(method)
        .uri(path)
        .header(header::CONTENT_TYPE, "application/json");
    if let Some(cookie) = cookie {
        builder = builder.header(header::COOKIE, cookie);
    }
    builder
        .body(Body::from(body.to_string()))
        .unwrap()
}

fn cookie_from(headers: &HeaderMap) -> Option<String> {
    headers
        .get(header::SET_COOKIE)
        .and_then(|v| v.to_str().ok())
        .and_then(|raw| raw.split(';').next())
        .map(str::to_string)
        .filter(|c| !c.ends_with('='))
}

/// Registers a real account through the public sign-up endpoint and returns
/// its session cookie. Each call uses a fresh address, so it can be repeated.
async fn register_user(state: &AppState, app: &Router, name: &str) -> String {
    register_user_with_email(state, app, name).await.0
}

/// Registers an account that already has a Douyin connection record. Friends
/// can only be added to a connected account; it has no session, so sends fail.
async fn register_connected_user(state: &AppState, app: &Router, name: &str) -> String {
    let (cookie, email) = register_user_with_email(state, app, name).await;
    let user_id = state
        .db
        .find_user_by_email(&email.to_lowercase())
        .await
        .unwrap()
        .expect("registered user")
        .id;
    state
        .db
        .attach_real_account(
            &user_id,
            DouyinAccount {
                nickname: "测试抖音".to_string(),
                douyin_id: "dy_test_acct".to_string(),
                method: "qr".to_string(),
                connected_at: 0,
                avatar: None,
            },
        )
        .await
        .unwrap();
    cookie
}

/// Like `register_user`, also returning the address the account was created with.
async fn register_user_with_email(state: &AppState, app: &Router, name: &str) -> (String, String) {
    let email = format!("{}@example.com", Uuid::new_v4().simple());
    let lower = email.to_lowercase();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_millis() as i64;
    state
        .db
        .save_email_code(&lower, PURPOSE_REGISTER, &code_hash(&lower, TEST_CODE), now, now + 600_000)
        .await
        .expect("seed code");
    let (status, headers, _) = send(
        app,
        json_req(
            "POST",
            "/api/auth/register",
            json!({ "name": name, "email": email, "password": "secret123", "code": TEST_CODE }),
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    (cookie_from(&headers).expect("user session cookie"), email)
}

#[tokio::test]
async fn register_login_logout_flow() {
    let (state, app) = test_state().await;

    let (status, _, _) = send(&app, get_req("/api/state", None)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, _, body) = send(
        &app,
        register_req(
            &state,
            json!({"name": " Alice ", "email": "Alice@Example.com", "password": "secret123"}),
        )
        .await,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(body["user"]["name"], "Alice");
    assert_eq!(body["user"]["email"], "Alice@Example.com");
    assert!(body["douyin"].is_null());
    assert_eq!(body["sparks"].as_array().unwrap().len(), 0);
    assert_eq!(body["schedules"].as_array().unwrap().len(), 0);
    assert_eq!(body["prefs"]["notifyFailure"], true);
    assert!(body["startedAt"].as_i64().unwrap() > 0);

    // The first request response also sets a cookie.
    let (_, headers, _) = send(
        &app,
        register_req(
            &state,
            json!({"name": "Bob", "email": "bob@example.com", "password": "secret123"}),
        )
        .await,
    )
    .await;
    let bob_cookie = cookie_from(&headers).expect("bob cookie");
    assert!(bob_cookie.starts_with("hz_session="));

    let (status, _, body) = send(
        &app,
        register_req(
            &state,
            json!({"name": "Alice 2", "email": "alice@example.com", "password": "secret123"}),
        )
        .await,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(body["error"].as_str().is_some());

    let (status, _, _) = send(
        &app,
        register_req(
            &state,
            json!({"name": "X", "email": "not-an-email", "password": "secret123"}),
        )
        .await,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, _, _) = send(
        &app,
        register_req(
            &state,
            json!({"name": "X", "email": "x@example.com", "password": "123"}),
        )
        .await,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, _, _) = send(
        &app,
        json_req("POST", "/api/auth/login", json!({"email": "alice@example.com", "password": "wrong-pass"}), None),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, headers, body) = send(
        &app,
        json_req("POST", "/api/auth/login", json!({"email": "alice@example.com", "password": "secret123"}), None),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["user"]["name"], "Alice");
    let alice_cookie = cookie_from(&headers).expect("alice cookie");

    let (status, _, body) = send(&app, get_req("/api/state", Some(&alice_cookie))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["user"]["email"], "Alice@Example.com");

    let (status, headers, _) = send(
        &app,
        json_req("POST", "/api/auth/logout", json!({}), Some(&alice_cookie)),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let cleared = headers
        .get(header::SET_COOKIE)
        .and_then(|v| v.to_str().ok())
        .unwrap();
    assert!(cleared.contains("Max-Age=0"), "logout clears cookie: {cleared}");

    let (status, _, _) = send(&app, get_req("/api/state", Some(&alice_cookie))).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    // Bob's session is unaffected by Alice's logout.
    let (status, _, _) = send(&app, get_req("/api/state", Some(&bob_cookie))).await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn change_password_and_delete_account_flow() {
    let (state, app) = test_state().await;

    let (status, headers, _) = send(
        &app,
        register_req(
            &state,
            json!({"name": "Carol", "email": "carol@example.com", "password": "secret123"}),
        )
        .await,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let first_cookie = cookie_from(&headers).expect("register cookie");

    let (status, headers, _) = send(
        &app,
        json_req("POST", "/api/auth/login", json!({"email": "carol@example.com", "password": "secret123"}), None),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let laptop_cookie = cookie_from(&headers).expect("laptop cookie");

    // Wrong current password is rejected and does not change anything.
    let (status, _, body) = send(
        &app,
        json_req(
            "POST",
            "/api/auth/password",
            json!({"currentPassword": "not-it", "newPassword": "newpass456"}),
            Some(&first_cookie),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], "当前密码不正确");

    // Too-short new password fails validation.
    let (status, _, _) = send(
        &app,
        json_req(
            "POST",
            "/api/auth/password",
            json!({"currentPassword": "secret123", "newPassword": "123"}),
            Some(&first_cookie),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, _, _) = send(
        &app,
        json_req(
            "POST",
            "/api/auth/password",
            json!({"currentPassword": "secret123", "newPassword": "newpass456"}),
            Some(&first_cookie),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // The session that changed the password survives; the other is revoked.
    let (status, _, _) = send(&app, get_req("/api/state", Some(&first_cookie))).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _, _) = send(&app, get_req("/api/state", Some(&laptop_cookie))).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, _, _) = send(
        &app,
        json_req("POST", "/api/auth/login", json!({"email": "carol@example.com", "password": "secret123"}), None),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _, _) = send(
        &app,
        json_req("POST", "/api/auth/login", json!({"email": "carol@example.com", "password": "newpass456"}), None),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // Deleting needs the correct password.
    let (status, _, _) = send(
        &app,
        json_req("DELETE", "/api/auth/account", json!({"password": "wrong-pass"}), Some(&first_cookie)),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _, _) = send(&app, get_req("/api/state", Some(&first_cookie))).await;
    assert_eq!(status, StatusCode::OK);

    let (status, headers, _) = send(
        &app,
        json_req("DELETE", "/api/auth/account", json!({"password": "newpass456"}), Some(&first_cookie)),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let cleared = headers
        .get(header::SET_COOKIE)
        .and_then(|v| v.to_str().ok())
        .unwrap();
    assert!(cleared.contains("Max-Age=0"), "delete clears cookie: {cleared}");

    let (status, _, _) = send(&app, get_req("/api/state", Some(&first_cookie))).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _, _) = send(
        &app,
        json_req("POST", "/api/auth/login", json!({"email": "carol@example.com", "password": "newpass456"}), None),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    // The email is free again once the account is gone.
    let (status, _, _) = send(
        &app,
        register_req(
            &state,
            json!({"name": "Carol", "email": "carol@example.com", "password": "secret123"}),
        )
        .await,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
}

#[tokio::test]
async fn state_mutations_on_a_new_account() {
    let (state, app) = test_state().await;
    let cookie = register_connected_user(&state, &app, "林夏").await;

    // A new account starts with no friends, plans, or history; the Douyin connection is bound by the helper.
    let (status, _, ws) = send(&app, get_req("/api/state", Some(&cookie))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(ws["user"]["name"], "林夏");
    assert_eq!(ws["douyin"]["nickname"], "测试抖音");
    assert_eq!(ws["sparks"].as_array().unwrap().len(), 0);
    assert_eq!(ws["schedules"].as_array().unwrap().len(), 0);
    assert_eq!(ws["history"].as_array().unwrap().len(), 0);

    // Add a friend and a plan, which the mutation checks below depend on.
    let (status, _, ws) = send(
        &app,
        json_req(
            "POST",
            "/api/sparks/batch", json!({ "sparks": [json!({"name": "Only A", "douyinId": "dy_only_a", "tone": "moss", "time": "07:00", "message": "hi"})] }),
            Some(&cookie),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(ws["sparks"].as_array().unwrap().len(), 1);
    assert_eq!(ws["schedules"].as_array().unwrap().len(), 1);
    let schedule_id = ws["schedules"][0]["id"].as_str().unwrap().to_string();
    let schedule_path = format!("/api/schedules/{schedule_id}");
    let toggle_path = format!("/api/schedules/{schedule_id}/toggle");
    let spark_id = ws["sparks"][0]["id"].as_str().unwrap().to_string();
    let original_created_at = ws["schedules"][0]["createdAt"].clone();

    // Profile update: the display name alone saves without a code.
    let current_email = ws["user"]["email"].as_str().unwrap().to_string();
    let (status, _, ws) = send(
        &app,
        json_req(
            "PATCH",
            "/api/state/profile",
            json!({"name": " 新名字 ", "email": current_email}),
            Some(&cookie),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(ws["user"]["name"], "新名字");
    // Switching the email needs a code sent to the new address.
    let (status, _, _) = send(
        &app,
        json_req(
            "PATCH",
            "/api/state/profile",
            json!({"name": "新名字", "email": "new@example.com"}),
            Some(&cookie),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (_, _, ws) = send(&app, get_req("/api/state", Some(&cookie))).await;
    assert_eq!(ws["user"]["email"], current_email.as_str());

    // Prefs update
    let (status, _, ws) = send(
        &app,
        json_req(
            "PATCH",
            "/api/state/prefs",
            json!({"notifyFailure": false}),
            Some(&cookie),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(ws["prefs"]["notifyFailure"], false);
    assert_eq!(ws["prefs"]["notifySummary"], true);

    // Save schedule
    let (status, _, ws) = send(
        &app,
        json_req(
            "PUT",
            schedule_path.as_str(),
            json!({
                "id": schedule_id,
                "sparkId": spark_id,
                "time": "09:15",
                "message": " 第一条 ",
                "enabled": true,
                "createdAt": 1,
                "enabledAt": 1
            }),
            Some(&cookie),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let saved = ws["schedules"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"] == schedule_id.as_str())
        .unwrap();
    assert_eq!(saved["time"], "09:15");
    assert_eq!(saved["message"], "第一条");
    assert!(saved.get("messages").is_none());
    assert!(saved.get("nextIndex").is_none());
    assert_eq!(saved["createdAt"], original_created_at);
    assert!(saved["enabledAt"].as_i64().unwrap() > 1);

    let (status, _, _) = send(
        &app,
        json_req(
            "PUT",
            schedule_path.as_str(),
            json!({"time": "25:00", "message": "x", "enabled": true}),
            Some(&cookie),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, _, _) = send(
        &app,
        json_req("PUT", "/api/schedules/no-such-id", json!({"time": "09:00", "message": "x", "enabled": true}), Some(&cookie)),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Toggle schedule
    let (status, _, ws) = send(
        &app,
        json_req("POST", toggle_path.as_str(), json!({}), Some(&cookie)),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let toggled = ws["schedules"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"] == schedule_id.as_str())
        .unwrap();
    assert_eq!(toggled["enabled"], false);

    // Add spark
    let (status, _, ws) = send(
        &app,
        json_req(
            "POST",
            "/api/sparks/batch", json!({ "sparks": [json!({
                "name": "新朋友",
                "douyinId": "dy_new_0001",
                "tone": "sky",
                "time": "20:00",
                "message": "你好呀",
                "enabled": true
            })] }),
            Some(&cookie),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(ws["sparks"].as_array().unwrap().len(), 2);
    assert_eq!(ws["schedules"].as_array().unwrap().len(), 2);
    let new_spark = ws["sparks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["name"] == "新朋友")
        .unwrap();
    assert_eq!(new_spark["streak"], 0);
    assert_eq!(new_spark["tone"], "sky");

    let (status, _, _) = send(
        &app,
        json_req(
            "POST",
            "/api/sparks/batch", json!({ "sparks": [json!({"name": "新朋友", "douyinId": "dy_other", "tone": "sky", "time": "20:00", "message": "hi"})] }),
            Some(&cookie),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);

    let (status, _, _) = send(
        &app,
        json_req(
            "POST",
            "/api/sparks/batch", json!({ "sparks": [json!({"name": "甲", "douyinId": "dy_a", "tone": "bogus", "time": "20:00", "message": "hi"})] }),
            Some(&cookie),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Send now. With no Douyin session the send is recorded as failed.
    let before = ws["history"].as_array().unwrap().len();
    let send_path = format!("/api/schedules/{schedule_id}/send");
    let (status, _, ws) = send(
        &app,
        json_req("POST", send_path.as_str(), json!({}), Some(&cookie)),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(ws["history"].as_array().unwrap().len(), before + 1);
    let latest = &ws["history"][0];
    assert_eq!(latest["scheduleId"], schedule_id.as_str());
    assert_eq!(latest["status"], "failed");
    let planned = ws["schedules"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"] == schedule_id.as_str())
        .unwrap();
    assert_eq!(planned["message"], "第一条");

    // Manual sends may be repeated on the same day (the Sparks page "send now" button),
    // so a second call records another delivery instead of conflicting.
    let (status, _, ws) = send(
        &app,
        json_req("POST", send_path.as_str(), json!({}), Some(&cookie)),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(ws["history"].as_array().unwrap().len(), before + 2);

    // Retry the seeded failed delivery
    let failed_id = ws["history"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["status"] == "failed")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    // Retrying without a Douyin session cannot succeed, so the delivery stays failed.
    let (status, _, ws) = send(
        &app,
        json_req("POST", &format!("/api/deliveries/{failed_id}/retry"), json!({}), Some(&cookie)),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let retried = ws["history"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["id"] == failed_id.as_str())
        .unwrap();
    assert_eq!(retried["status"], "failed");

    // Disconnect removes the Douyin account, so sending is refused again.
    let (status, _, ws) = send(
        &app,
        Request::builder()
            .method("DELETE")
            .uri("/api/douyin")
            .header(header::COOKIE, &cookie)
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(ws["douyin"].is_null());

    let (status, _, body) = send(
        &app,
        json_req("POST", send_path.as_str(), json!({}), Some(&cookie)),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body["error"].as_str().unwrap().contains("请先连接抖音账号"));
}

#[tokio::test]
async fn users_are_isolated() {
    let (state, app) = test_state().await;
    let a = register_connected_user(&state, &app, "Alice").await;
    let b = register_connected_user(&state, &app, "Bob").await;

    let (_, _, ws_a) = send(&app, get_req("/api/state", Some(&a))).await;
    let (_, _, ws_b) = send(&app, get_req("/api/state", Some(&b))).await;
    assert_eq!(ws_a["user"]["name"], "Alice");
    assert_eq!(ws_b["user"]["name"], "Bob");
    assert_eq!(ws_b["sparks"].as_array().unwrap().len(), 0);

    let (status, _, _) = send(
        &app,
        json_req(
            "POST",
            "/api/sparks/batch", json!({ "sparks": [json!({"name": "Only A", "douyinId": "dy_only_a", "tone": "moss", "time": "07:00", "message": "hi"})] }),
            Some(&a),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (_, _, ws_b_after) = send(&app, get_req("/api/state", Some(&b))).await;
    assert_eq!(ws_b_after["sparks"].as_array().unwrap().len(), 0);
    assert!(
        !ws_b_after["sparks"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["name"] == "Only A")
    );
}

#[tokio::test]
async fn qr_endpoints_report_missing_signer() {
    let (state, app) = test_state().await;
    let cookie = register_user(&state, &app, "林夏").await;

    let (status, _, body) = send(&app, get_req("/api/health", None)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["ok"], true);
    assert_eq!(body["signer"], false);

    let (status, _, body) = send(
        &app,
        json_req("POST", "/api/douyin/qr", json!({}), Some(&cookie)),
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert!(body["error"].as_str().unwrap().contains("签名服务"));

    let (status, _, _) = send(&app, get_req("/api/douyin/qr/status", Some(&cookie))).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (status, _, _) = send(&app, get_req("/api/douyin/qr/image", Some(&cookie))).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (status, _, _) = send(
        &app,
        json_req("POST", "/api/douyin/password", json!({"account": "13800138000", "password": "pw"}), Some(&cookie)),
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);

    let (status, _, _) = send(
        &app,
        json_req("POST", "/api/douyin/password", json!({"account": "  ", "password": "pw"}), Some(&cookie)),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn sms_login_endpoints_validate_and_report_missing_signer() {
    let (state, app) = test_state().await;
    let cookie = register_user(&state, &app, "林夏").await;

    // Malformed phone / code never reaches the signer.
    let (status, _, body) = send(
        &app,
        json_req("POST", "/api/douyin/sms/send_code", json!({"mobile": "12345"}), Some(&cookie)),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], "请输入 11 位手机号");

    let (status, _, body) = send(
        &app,
        json_req(
            "POST",
            "/api/douyin/sms/login",
            json!({"mobile": "13800138000", "code": "12ab"}),
            Some(&cookie),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], "请输入 6 位数字验证码");

    // A valid phone with the signer down is a 503, like password login.
    let (status, _, body) = send(
        &app,
        json_req("POST", "/api/douyin/sms/send_code", json!({"mobile": "13800138000"}), Some(&cookie)),
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert!(body["error"].as_str().unwrap().contains("签名服务"));

    // Submitting a code without requesting one fails locally.
    let (status, _, body) = send(
        &app,
        json_req(
            "POST",
            "/api/douyin/sms/login",
            json!({"mobile": "13800138000", "code": "123456"}),
            Some(&cookie),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], "请先获取短信验证码");

    // Unauthenticated callers are rejected.
    let (status, _, _) = send(
        &app,
        json_req("POST", "/api/douyin/sms/send_code", json!({"mobile": "13800138000"}), None),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[derive(Default)]
struct SmsFlowLogs {
    signer_send: Vec<Value>,
    signer_login: Vec<Value>,
    upstream_send_bodies: Vec<String>,
    upstream_login_bodies: Vec<String>,
    upstream_login_cookies: Vec<String>,
    account_cookies: Vec<String>,
}

type SmsFlowMock = Arc<Mutex<SmsFlowLogs>>;

fn cookie_header(headers: &HeaderMap) -> String {
    headers
        .get(header::COOKIE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .to_string()
}

fn with_flow_cookie(
    mut response: axum::response::Response,
    cookie: &'static str,
) -> axum::response::Response {
    response.headers_mut().insert(
        header::SET_COOKIE,
        axum::http::HeaderValue::from_static(cookie),
    );
    response
}

async fn mock_sms_signer_send(
    AxumState(logs): AxumState<SmsFlowMock>,
    headers: HeaderMap,
    Json(payload): Json<Value>,
) -> Json<Value> {
    logs.lock().unwrap().signer_send.push(payload);
    let host = mock_host(&headers);
    Json(json!({
        "url": format!("http://{host}/passport/web/send_code/?signed=1"),
        "body": "mock-signed-sms-send",
        "headers": {}
    }))
}

async fn mock_sms_signer_login(
    AxumState(logs): AxumState<SmsFlowMock>,
    headers: HeaderMap,
    Json(payload): Json<Value>,
) -> Json<Value> {
    logs.lock().unwrap().signer_login.push(payload);
    let host = mock_host(&headers);
    Json(json!({
        "url": format!("http://{host}/passport/web/sms_login/?signed=1"),
        "body": "mock-signed-sms-login",
        "headers": {}
    }))
}

async fn mock_sms_upstream_send(
    AxumState(logs): AxumState<SmsFlowMock>,
    body: Bytes,
) -> axum::response::Response {
    logs.lock()
        .unwrap()
        .upstream_send_bodies
        .push(String::from_utf8_lossy(&body).into_owned());
    // Successful primary-login send: no error_code/status_code, and retry_after
    // is named retry_time. Sending has already happened when this is returned.
    with_flow_cookie(
        Json(json!({
            "data": {
                "log_id": "mock-log",
                "mobile": "138****8000",
                "mobile_ticket": "mock-mobile-ticket",
                "retry_time": 37
            },
            "message": "success"
        }))
        .into_response(),
        "sms_flow=bound-to-send; Path=/",
    )
}

async fn mock_sms_upstream_login(
    AxumState(logs): AxumState<SmsFlowMock>,
    headers: HeaderMap,
    body: Bytes,
) -> axum::response::Response {
    {
        let mut logs = logs.lock().unwrap();
        logs.upstream_login_bodies
            .push(String::from_utf8_lossy(&body).into_owned());
        logs.upstream_login_cookies.push(cookie_header(&headers));
    }
    // A successful sms_login reply has the same message-only success shape.
    with_flow_cookie(
        Json(json!({ "data": { "user_id": "10001" }, "message": "success" })).into_response(),
        "sessionid=sid-sms-login; Path=/",
    )
}

async fn mock_sms_account_info(
    AxumState(logs): AxumState<SmsFlowMock>,
    headers: HeaderMap,
) -> Json<Value> {
    logs.lock()
        .unwrap()
        .account_cookies
        .push(cookie_header(&headers));
    Json(json!({
        "data": {
            "user_id": 10001,
            "user_id_str": "10001",
            "screen_name": "passport-name",
            "unique_id": "passport-unique",
            "avatar_url": "https://p3.example/passport.jpeg"
        }
    }))
}

async fn mock_sms_profile_self() -> Json<Value> {
    Json(json!({
        "status_code": 0,
        "user": {
            "nickname": "短信登录用户",
            "unique_id": "dy_sms_mock",
            "avatar_thumb": { "url_list": ["https://p3.example/profile.jpeg"] }
        }
    }))
}

#[tokio::test]
async fn sms_code_send_retains_flow_and_login_accepts_success_without_numeric_status() {
    let logs: SmsFlowMock = Arc::new(Mutex::new(SmsFlowLogs::default()));
    let mock_url = spawn_router(
        Router::new()
            .route("/healthz", ax_get(mock_signer_health))
            .route("/ticket_guard", ax_get(mock_signer_ticket_guard))
            .route("/passport/send_code", ax_post(mock_sms_signer_send))
            .route("/passport/sms_login", ax_post(mock_sms_signer_login))
            .route("/passport/web/send_code/", ax_post(mock_sms_upstream_send))
            .route("/passport/web/sms_login/", ax_post(mock_sms_upstream_login))
            .route("/passport/account/info/v2/", ax_get(mock_sms_account_info))
            .route("/aweme/v1/web/user/profile/self/", ax_get(mock_sms_profile_self))
            .with_state(logs.clone()),
    )
    .await;

    let mut cfg = test_cfg();
    cfg.signer_url = mock_url.clone();
    cfg.douyin_web_base = mock_url;
    std::fs::write(
        &cfg.device_path,
        json!({ "s_v_web_id": "verify_mock_sms", "ttwid": "ttwid-mock-sms" }).to_string(),
    )
    .expect("seed mock device");
    let db = Db::connect_isolated(&test_database_url())
        .await
        .expect("connect test database");
    let state = AppState::new(cfg, db);
    enable_email_codes(&state).await;
    let app = api::app(state.clone());
    let (cookie, email) = register_user_with_email(&state, &app, "短信登录测试").await;
    let user_id = state
        .db
        .find_user_by_email(&email.to_lowercase())
        .await
        .unwrap()
        .expect("registered user")
        .id;

    let (status, headers, sent) = send(
        &app,
        json_req(
            "POST",
            "/api/douyin/sms/send_code",
            json!({ "mobile": "13800138000" }),
            Some(&cookie),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body={sent}");
    assert_eq!(sent["ok"], true);
    assert_eq!(sent["message"], "验证码已发送");
    assert_eq!(sent["retry_after"], 37);
    assert_eq!(
        headers
            .get(header::CACHE_CONTROL)
            .and_then(|value| value.to_str().ok()),
        Some("no-store")
    );

    let (status, _, login_snapshot) = send(
        &app,
        json_req(
            "POST",
            "/api/douyin/sms/login",
            json!({ "mobile": "13800138000", "code": "123456" }),
            Some(&cookie),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body={login_snapshot}");
    assert_eq!(login_snapshot["status"], "done");
    assert_eq!(login_snapshot["account"]["nickname"], "短信登录用户");
    assert_eq!(login_snapshot["account"]["douyinId"], "dy_sms_mock");
    assert_eq!(login_snapshot["account"]["method"], "sms");
    assert_eq!(
        login_snapshot["account"]["avatar"],
        "https://p3.example/profile.jpeg"
    );
    assert!(
        state
            .db
            .load_douyin_session(&user_id)
            .await
            .unwrap()
            .is_some()
    );

    let logs = logs.lock().unwrap();
    assert_eq!(logs.signer_send.len(), 1);
    assert_eq!(logs.signer_send[0]["mobile"], "13800138000");
    assert_eq!(logs.signer_send[0]["fp"], "verify_mock_sms");
    assert_eq!(logs.upstream_send_bodies, vec!["mock-signed-sms-send"]);
    assert_eq!(logs.signer_login.len(), 1);
    assert_eq!(logs.signer_login[0]["mobile"], "13800138000");
    assert_eq!(logs.signer_login[0]["code"], "123456");
    assert_eq!(logs.signer_login[0]["fp"], "verify_mock_sms");
    assert_eq!(logs.upstream_login_bodies, vec!["mock-signed-sms-login"]);
    assert!(logs.upstream_login_cookies[0].contains("sms_flow=bound-to-send"));
    assert!(logs.account_cookies[0].contains("sms_flow=bound-to-send"));
    assert!(logs.account_cookies[0].contains("sessionid=sid-sms-login"));
}

#[derive(Default)]
struct SmsVerifyLogs {
    signer_login: Vec<Value>,
    signer_sign: Vec<Value>,
    upstream_send_bodies: Vec<String>,
    upstream_login_bodies: Vec<String>,
    upstream_login_cookies: Vec<String>,
    upstream_validate_bodies: Vec<String>,
    account_cookies: Vec<String>,
}

type SmsVerifyMock = Arc<Mutex<SmsVerifyLogs>>;

async fn mock_verify_signer_send(headers: HeaderMap) -> Json<Value> {
    let host = mock_host(&headers);
    Json(json!({
        "url": format!("http://{host}/passport/web/send_code/?signed=1"),
        "body": "primary-send-body",
        "headers": {}
    }))
}

async fn mock_verify_signer_login(
    AxumState(logs): AxumState<SmsVerifyMock>,
    headers: HeaderMap,
    Json(payload): Json<Value>,
) -> Json<Value> {
    let host = mock_host(&headers);
    let is_replay = payload.get("replay").is_some();
    logs.lock().unwrap().signer_login.push(payload);
    if is_replay {
        Json(json!({
            "url": format!("http://{host}/passport/web/sms_login/?replay=1"),
            "body": "replayed-sms-login-body",
            "headers": {}
        }))
    } else {
        Json(json!({
            "url": format!("http://{host}/passport/web/sms_login/?signed=1"),
            "body": "primary-sms-login-body",
            "headers": {}
        }))
    }
}

async fn mock_verify_signer_sign(
    AxumState(logs): AxumState<SmsVerifyMock>,
    headers: HeaderMap,
    Json(payload): Json<Value>,
) -> Json<Value> {
    logs.lock().unwrap().signer_sign.push(payload.clone());
    let host = mock_host(&headers);
    let url = payload["url"].as_str().unwrap_or_default();
    let rest = url
        .strip_prefix("https://www.douyin.com")
        .unwrap_or(url);
    Json(json!({
        "url": format!("http://{host}{rest}&a_bogus=mock"),
        "a_bogus": "mock",
    }))
}

async fn mock_verify_upstream_send(
    AxumState(logs): AxumState<SmsVerifyMock>,
    body: Bytes,
) -> axum::response::Response {
    let text = String::from_utf8_lossy(&body).into_owned();
    let primary = text == "primary-send-body";
    logs.lock().unwrap().upstream_send_bodies.push(text);
    if primary {
        with_flow_cookie(
            Json(json!({
                "data": { "mobile": "138****8000", "retry_time": 37 },
                "message": "success"
            }))
            .into_response(),
            "sms_flow=bound-to-send; Path=/",
        )
    } else {
        Json(json!({
            "data": { "mobile": "138****8000", "retry_time": 42 },
            "message": "success"
        }))
        .into_response()
    }
}

async fn mock_verify_upstream_login(
    AxumState(logs): AxumState<SmsVerifyMock>,
    headers: HeaderMap,
    body: Bytes,
) -> axum::response::Response {
    let text = String::from_utf8_lossy(&body).into_owned();
    let replay = text == "replayed-sms-login-body";
    {
        let mut logs = logs.lock().unwrap();
        logs.upstream_login_bodies.push(text);
        logs.upstream_login_cookies.push(cookie_header(&headers));
    }
    if replay {
        with_flow_cookie(
            Json(json!({
                "data": { "user_id": "10001" },
                "message": "success"
            }))
            .into_response(),
            "sessionid=sid-sms-verify; Path=/",
        )
    } else {
        with_flow_cookie(
            Json(json!({
                "data": {
                    "error_code": 2046,
                    "description": "为保障你的账号安全，请前往抖音APP完成验证后再进行登录",
                    "verify_ways": [
                        { "verify_way": "mobile_sms_verify", "mobile": "138****8000" }
                    ],
                    "encrypt_uid": "enc-uid-sms",
                    "common_params": {
                        "copywriting_key": "self_secondary_verify",
                        "ies_safety_diversion_tag": "mfa",
                        "new_verify_flow": ""
                    },
                    "event_params": {
                        "verify_scene": "self_secondary_verify",
                        "verify_reason": "self_secondary_verify"
                    },
                    "biz_params": { "passport_mfa_retry_tag": "1" }
                },
                "message": "error"
            }))
            .into_response(),
            "sms_flow=bound-to-send; Path=/",
        )
    }
}

async fn mock_verify_upstream_validate(
    AxumState(logs): AxumState<SmsVerifyMock>,
    body: Bytes,
) -> Json<Value> {
    logs.lock()
        .unwrap()
        .upstream_validate_bodies
        .push(String::from_utf8_lossy(&body).into_owned());
    Json(json!({
        "data": { "ticket": "mock-ticket" },
        "message": "success"
    }))
}

async fn mock_verify_account_info(
    AxumState(logs): AxumState<SmsVerifyMock>,
    headers: HeaderMap,
) -> Json<Value> {
    logs.lock()
        .unwrap()
        .account_cookies
        .push(cookie_header(&headers));
    Json(json!({
        "data": {
            "user_id": 10001,
            "user_id_str": "10001",
            "screen_name": "passport-name",
            "unique_id": "passport-unique",
            "avatar_url": "https://p3.example/passport.jpeg"
        }
    }))
}

#[tokio::test]
async fn sms_login_2046_second_verify_sms_code_then_replays_signed_login() {
    let logs: SmsVerifyMock = Arc::new(Mutex::new(SmsVerifyLogs::default()));
    let mock_url = spawn_router(
        Router::new()
            .route("/healthz", ax_get(mock_signer_health))
            .route("/ticket_guard", ax_get(mock_signer_ticket_guard))
            .route("/ms_token", ax_get(mock_signer_ms_token))
            .route("/passport/send_code", ax_post(mock_verify_signer_send))
            .route("/passport/sms_login", ax_post(mock_verify_signer_login))
            .route("/sign", ax_post(mock_verify_signer_sign))
            .route("/passport/web/send_code/", ax_post(mock_verify_upstream_send))
            .route("/passport/web/sms_login/", ax_post(mock_verify_upstream_login))
            .route("/passport/web/validate_code/", ax_post(mock_verify_upstream_validate))
            .route("/passport/account/info/v2/", ax_get(mock_verify_account_info))
            .route("/aweme/v1/web/user/profile/self/", ax_get(mock_sms_profile_self))
            .with_state(logs.clone()),
    )
    .await;

    let mut cfg = test_cfg();
    cfg.signer_url = mock_url.clone();
    cfg.douyin_web_base = mock_url;
    std::fs::write(
        &cfg.device_path,
        json!({ "s_v_web_id": "verify_mock_sms", "ttwid": "ttwid-mock-sms" }).to_string(),
    )
    .expect("seed mock device");
    let db = Db::connect_isolated(&test_database_url())
        .await
        .expect("connect test database");
    let state = AppState::new(cfg, db);
    enable_email_codes(&state).await;
    let app = api::app(state.clone());
    let (cookie, email) = register_user_with_email(&state, &app, "短信二次验证测试").await;
    let user_id = state
        .db
        .find_user_by_email(&email.to_lowercase())
        .await
        .unwrap()
        .expect("registered user")
        .id;

    // 1. Primary login SMS code.
    let (status, _, sent) = send(
        &app,
        json_req(
            "POST",
            "/api/douyin/sms/send_code",
            json!({ "mobile": "13800138000" }),
            Some(&cookie),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body={sent}");
    assert_eq!(sent["ok"], true);

    // 2. Submitting it surfaces Douyin's 2046 decision instead of failing.
    let (status, _, login) = send(
        &app,
        json_req(
            "POST",
            "/api/douyin/sms/login",
            json!({ "mobile": "13800138000", "code": "123456" }),
            Some(&cookie),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body={login}");
    assert_eq!(login["status"], "verify");
    assert!(login["description"]
        .as_str()
        .unwrap()
        .contains("请前往抖音APP完成验证"));
    assert_eq!(login["verify"]["sms_available"], true);
    assert_eq!(login["verify"]["sms_mobile"], "138****8000");
    assert_eq!(login["verify"]["qr_available"], true);

    // 3. Secondary SMS verification (lite MFA form).
    let (status, _, verify_sent) = send(
        &app,
        json_req(
            "POST",
            "/api/douyin/sms/verify/send_code",
            json!({}),
            Some(&cookie),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body={verify_sent}");
    assert_eq!(verify_sent["ok"], true);
    assert_eq!(verify_sent["verify_way"], "mobile_sms_verify");
    assert_eq!(verify_sent["mobile"], "138****8000");
    assert_eq!(verify_sent["retry_after"], 42);

    let (status, _, validated) = send(
        &app,
        json_req(
            "POST",
            "/api/douyin/sms/verify/validate_code",
            json!({ "code": "653091" }),
            Some(&cookie),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body={validated}");
    assert_eq!(validated["ok"], true);

    // 4. The status poll replays the signed sms_login request and finishes.
    let (status, _, done) = send(&app, get_req("/api/douyin/sms/login/status", Some(&cookie))).await;
    assert_eq!(status, StatusCode::OK, "body={done}");
    assert_eq!(done["status"], "done");
    assert_eq!(done["account"]["nickname"], "短信登录用户");
    assert_eq!(done["account"]["douyinId"], "dy_sms_mock");
    assert_eq!(done["account"]["method"], "sms");
    assert!(state
        .db
        .load_douyin_session(&user_id)
        .await
        .unwrap()
        .is_some());

    // Repeated status polls stay idempotent.
    let (status, _, again) = send(&app, get_req("/api/douyin/sms/login/status", Some(&cookie))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(again["status"], "done");

    let logs = logs.lock().unwrap();
    assert_eq!(logs.signer_login.len(), 2);
    assert_eq!(logs.signer_login[0]["mobile"], "13800138000");
    assert_eq!(logs.signer_login[0]["code"], "123456");
    assert!(logs.signer_login[0].get("replay").is_none());
    let replay = &logs.signer_login[1]["replay"];
    assert!(replay["url"]
        .as_str()
        .unwrap()
        .contains("/passport/web/sms_login/"));
    assert_eq!(replay["body"], "primary-sms-login-body");
    assert_eq!(replay["verify_way"], "mobile_sms_verify");
    assert_eq!(replay["biz_params"]["passport_mfa_retry_tag"], "1");
    assert_eq!(
        logs.upstream_login_bodies,
        vec!["primary-sms-login-body", "replayed-sms-login-body"]
    );
    assert!(logs.upstream_login_cookies[0].contains("sms_flow=bound-to-send"));
    assert!(logs
        .account_cookies
        .last()
        .unwrap()
        .contains("sessionid=sid-sms-verify"));
    assert_eq!(logs.upstream_send_bodies.len(), 2);
    assert_eq!(logs.upstream_send_bodies[0], "primary-send-body");
    assert!(logs.upstream_send_bodies[1].contains("type=3737"));
    assert!(logs.upstream_send_bodies[1].contains("std_verify_way=mobile_sms_verify"));
    assert_eq!(logs.signer_sign.len(), 2);
    assert!(logs.signer_sign[0]["url"]
        .as_str()
        .unwrap()
        .contains("/passport/web/send_code/"));
    assert!(logs.signer_sign[0]["body"]
        .as_str()
        .unwrap()
        .contains("type=3737"));
    assert!(logs.signer_sign[1]["url"]
        .as_str()
        .unwrap()
        .contains("/passport/web/validate_code/"));
    assert_eq!(logs.upstream_validate_bodies, vec![
        logs.signer_sign[1]["body"].as_str().unwrap().to_string()
    ]);
    assert!(logs.upstream_validate_bodies[0].contains("code=333036353c34"));
}

#[tokio::test]
async fn scheduler_delivers_due_slot_once_and_never_retroactively() {
    let (state, app) = test_state().await;
    let cookie = register_connected_user(&state, &app, "林夏").await;

    // Add a friend with an enabled plan. Sends are not connected to Douyin in
    // this test, so each due delivery is recorded as failed; the assertions
    // below are about timing and counts, not delivery success.
    let (status, _, _) = send(
        &app,
        json_req(
            "POST",
            "/api/sparks/batch", json!({ "sparks": [json!({"name": "Beibei", "douyinId": "dy_bb_0621", "tone": "teal", "time": "09:00", "message": "hi", "enabled": true})] }),
            Some(&cookie),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // Deterministic local clock: 20:00:30, with a due slot at 20:00:00.
    let now_dt = Local
        .with_ymd_and_hms(2026, 12, 23, 20, 0, 30)
        .single()
        .unwrap();
    let slot = Local
        .with_ymd_and_hms(2026, 12, 23, 20, 0, 0)
        .single()
        .unwrap()
        .timestamp_millis();
    let now = now_dt.timestamp_millis();

    let (user_id, _) = state
        .db
        .connected_states()
        .await
        .unwrap()
        .into_iter()
        .next()
        .expect("connected user");
    let _ = user_id;
    let user_id = {
        let ws = state.db.connected_states().await.unwrap();
        ws.into_iter().next().expect("user with state").0
    };
    let schedule_id = state
        .db
        .load_state(&user_id)
        .await
        .unwrap()
        .unwrap()
        .schedules[0]
        .id
        .clone();
    let ws_before = state.db.load_state(&user_id).await.unwrap().unwrap();
    let history_before = ws_before.history.len();

    // Make the schedule due at 20:00 on today's weekday.
    state
        .db
        .mutate_state(&user_id, |ws| {
            let schedule = ws
                .schedules
                .iter_mut()
                .find(|s| s.id == schedule_id)
                .unwrap();
            schedule.enabled = true;
            schedule.time = "20:00".to_string();
            schedule.enabled_at = slot - 7_200_000;
            Ok(())
        })
        .await
        .unwrap();

    // A tick whose window starts after the slot must not send retroactively.
    scheduler::tick(&state, slot + 1_000, now).await;
    let ws = state.db.load_state(&user_id).await.unwrap().unwrap();
    assert_eq!(ws.history.len(), history_before);

    // The slot falls inside (since, now] and is processed exactly once.
    let since = slot - 15_000;
    scheduler::tick(&state, since, now).await;
    let ws = state.db.load_state(&user_id).await.unwrap().unwrap();
    assert_eq!(ws.history.len(), history_before + 1);
    let new_delivery = ws
        .history
        .iter()
        .find(|d| d.schedule_id == schedule_id)
        .expect("scheduled delivery");
    assert_eq!(new_delivery.scheduled_for, slot);
    let schedule = ws.schedules.iter().find(|s| s.id == schedule_id).unwrap();
    assert_eq!(schedule.message.preview(), "hi");

    // Running the same tick again must not duplicate that day's delivery.
    scheduler::tick(&state, since, now).await;
    let ws = state.db.load_state(&user_id).await.unwrap().unwrap();
    assert_eq!(ws.history.len(), history_before + 1);
}

#[tokio::test]
async fn failed_send_without_douyin_session_keeps_message() {
    let (state, app) = test_state().await;
    let cookie = register_connected_user(&state, &app, "林夏").await;

    // A friend with a fixed message. Sending needs a real Douyin session, so
    // with none the send is recorded as failed.
    let (status, _, ws) = send(
        &app,
        json_req(
            "POST",
            "/api/sparks/batch", json!({ "sparks": [json!({"name": "Beibei", "douyinId": "dy_bb_0621", "tone": "teal", "time": "09:00", "message": "第一条", "enabled": true})] }),
            Some(&cookie),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let schedule_id = ws["schedules"][0]["id"].as_str().unwrap().to_string();
    let send_path = format!("/api/schedules/{schedule_id}/send");

    let (status, _, ws) = send(
        &app,
        json_req("POST", send_path.as_str(), json!({}), Some(&cookie)),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let failed = &ws["history"][0];
    assert_eq!(failed["status"], "failed");
    assert!(failed["error"].as_str().unwrap().contains("会话"));
    assert_eq!(ws["schedules"][0]["message"], "第一条", "a failed send keeps the fixed message");
    assert!(ws["schedules"][0].get("messages").is_none());
}

#[tokio::test]
async fn auth_origin_guard_rejects_foreign_origins() {
    let (_state, app) = test_state().await;

    // Cross-origin state-changing requests are rejected before reaching a handler.
    let evil = Request::builder()
        .method("POST")
        .uri("/api/auth/login")
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::ORIGIN, "https://evil.example")
        .body(Body::from("{}"))
        .unwrap();
    let (status, _, body) = send(&app, evil).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert!(body["error"].as_str().is_some());

    // An allowed dev origin gets past the guard (the empty login is then rejected by validation).
    let allowed = Request::builder()
        .method("POST")
        .uri("/api/auth/login")
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::ORIGIN, "http://localhost:5173")
        .body(Body::from("{}"))
        .unwrap();
    let (status, _, _) = send(&app, allowed).await;
    assert_ne!(status, StatusCode::FORBIDDEN);
}

// ---------------------------------------------------------------------------
// Real Douyin chat list / message history / read receipt against mock IMAPI
// ---------------------------------------------------------------------------

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use axum::Json;
use axum::body::Bytes;
use axum::extract::State as AxumState;
use axum::http::StatusCode as AxStatus;
use axum::response::{IntoResponse, Response as AxResponse};
use axum::routing::{get as ax_get, post as ax_post};
use douyin_fire_backend::infrastructure::db::StoredDouyinSession;
use douyin_fire_backend::modules::douyin::proto::{PbVal, pb_bytes, pb_parse, pb_str, pb_uint};
use douyin_fire_backend::common::util::now_ms;

#[derive(Default)]
struct MockLogs {
    sign_bodies: Vec<String>,
    web_bodies: Vec<String>,
    web_cookies: Vec<String>,
    im_cookies: Vec<String>,
    init_has_cursor: Vec<bool>,
    send_bodies: Vec<Vec<u8>>,
    report_params: Vec<Value>,
    report_bodies: Vec<String>,
    report_headers: Vec<HeaderMap>,
    events: Vec<String>,
}

type Logs = Arc<Mutex<MockLogs>>;

async fn spawn_router(router: Router) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    format!("http://{addr}")
}

fn mock_reply(cmd: u64, uid: u64, body: &[u8]) -> Vec<u8> {
    let mut top = Vec::new();
    top.extend(pb_uint(1, cmd));
    top.extend(pb_uint(2, 10001));
    top.extend(pb_uint(3, 0));
    top.extend(pb_str(4, "OK"));
    top.extend(pb_uint(5, 1));
    top.extend(pb_bytes(6, &pb_bytes(cmd, body)));
    top.extend(pb_uint(13, uid));
    top
}

fn mock_participant(uid: u64, sec: &str, alias: &str) -> Vec<u8> {
    let mut p = Vec::new();
    p.extend(pb_uint(1, uid));
    if !alias.is_empty() {
        p.extend(pb_str(4, alias));
    }
    p.extend(pb_str(5, sec));
    p
}

fn mock_message(id: u64, idx: u64, idx2: u64, sender: u64, text: &str, time: u64) -> Vec<u8> {
    let content = json!({ "text": text, "aweType": 700 }).to_string();
    let mut m = Vec::new();
    m.extend(pb_uint(3, id));
    m.extend(pb_uint(4, idx));
    m.extend(pb_uint(6, 7));
    m.extend(pb_uint(7, sender));
    m.extend(pb_str(8, &content));
    m.extend(pb_uint(10, time));
    m.extend(pb_uint(17, idx2));
    m
}

fn mock_chat_block(
    cid: &str,
    short: u64,
    ctype: u64,
    name: &str,
    icon: &str,
    participants: &[Vec<u8>],
    messages: &[Vec<u8>],
    badge: u64,
) -> Vec<u8> {
    let mut conv = Vec::new();
    conv.extend(pb_str(1, cid));
    conv.extend(pb_uint(2, short));
    conv.extend(pb_uint(3, ctype));
    conv.extend(pb_str(4, "mock-ticket"));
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
    setting.extend(pb_uint(5, 1));
    setting.extend(pb_uint(8, 1));
    conv.extend(pb_bytes(51, &setting));
    let mut block = Vec::new();
    block.extend(pb_bytes(1, &conv));
    for m in messages {
        block.extend(pb_bytes(2, m));
    }
    block
}

async fn mock_signer_health() -> Json<Value> {
    Json(json!({
        "ok": true,
        "service": "douyin-fire-signer",
        "bdms": "test",
        "ua": "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/138.0.0.0 Safari/537.36",
    }))
}

async fn mock_signer_ms_token() -> Json<Value> {
    Json(json!({ "ms_token": "ms-test-token" }))
}

fn mock_host(headers: &HeaderMap) -> String {
    headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("127.0.0.1")
        .to_string()
}

async fn mock_signer_identity_token(headers: HeaderMap) -> Json<Value> {
    let host = mock_host(&headers);
    Json(json!({
        "url": format!("http://{host}/identity_token?aid=6383"),
        "biz_trace_id": "trace-mock",
        "headers": {}
    }))
}

async fn mock_identity_token() -> Json<Value> {
    Json(json!({
        "data": {
            "identity_security_token": "identity-token-mock",
            "device_id": "device-mock"
        }
    }))
}

async fn mock_signer_ticket_guard() -> Json<Value> {
    Json(json!({ "cookies": {} }))
}

async fn mock_signer_im_send(headers: HeaderMap) -> Json<Value> {
    let host = mock_host(&headers);
    Json(json!({
        "url": format!("http://{host}/v1/message/send?signed=1"),
        "headers": {},
        "cookies": {}
    }))
}

async fn mock_signer_im_report(
    AxumState(logs): AxumState<Logs>,
    headers: HeaderMap,
    Json(v): Json<Value>,
) -> Json<Value> {
    let host = mock_host(&headers);
    logs.lock().unwrap().report_params.push(v.clone());
    let cmid = v["client_message_id"].as_str().unwrap_or_default();
    let body = json!({
        "access_key": v["access_key"].as_str().unwrap_or("builtin"),
        "payload": format!("payload-for-{cmid}"),
    })
    .to_string();
    Json(json!({
        "url": format!("http://{host}/aweme/v1/im/consistency/action/report?signed=1"),
        "body": body,
    }))
}

async fn mock_web_action_report(
    AxumState(logs): AxumState<Logs>,
    headers: HeaderMap,
    body: Bytes,
) -> Json<Value> {
    {
        let mut l = logs.lock().unwrap();
        l.events.push("report".to_string());
        l.report_bodies.push(String::from_utf8_lossy(&body).to_string());
        l.report_headers.push(headers);
    }
    Json(json!({ "status_code": 0, "extra": {} }))
}

async fn mock_conversation_info_list() -> AxResponse {
    let mut conv = Vec::new();
    conv.extend(pb_str(1, "0:1:1000:2000"));
    conv.extend(pb_uint(2, 9007199254740993));
    conv.extend(pb_uint(3, 1));
    conv.extend(pb_str(4, "ticket-mock"));
    let list = pb_bytes(1, &conv);
    let mut top = Vec::new();
    top.extend(pb_str(4, "OK"));
    top.extend(pb_uint(5, 0));
    top.extend(pb_uint(11, now_ms() as u64));
    top.extend(pb_bytes(6, &pb_bytes(610, &list)));
    top.extend(pb_uint(13, 1000));
    (
        AxStatus::OK,
        [(header::CONTENT_TYPE, "application/x-protobuf")],
        top,
    )
        .into_response()
}

async fn mock_im_send(AxumState(logs): AxumState<Logs>, body: Bytes) -> AxResponse {
    {
        let mut l = logs.lock().unwrap();
        l.events.push("send".to_string());
        l.send_bodies.push(body.to_vec());
    }
    let inner = [pb_uint(3, 0), pb_uint(5, 0)].concat();
    let rb = pb_bytes(100, &inner);
    let mut top = Vec::new();
    top.extend(pb_uint(1, 100));
    top.extend(pb_uint(3, 0));
    top.extend(pb_str(4, "OK"));
    top.extend(pb_bytes(6, &rb));
    (
        AxStatus::OK,
        [(header::CONTENT_TYPE, "application/x-protobuf")],
        top,
    )
        .into_response()
}

async fn mock_signer_sign(
    AxumState(logs): AxumState<Logs>,
    Json(v): Json<Value>,
) -> Json<Value> {
    logs.lock().unwrap().sign_bodies.push(v.to_string());
    let url = v["url"].as_str().unwrap_or_default();
    Json(json!({
        "url": format!("{url}&a_bogus=mock"),
        "a_bogus": "mock",
    }))
}

async fn mock_web_user_info(
    AxumState(logs): AxumState<Logs>,
    headers: HeaderMap,
    body: Bytes,
) -> Json<Value> {
    {
        let mut l = logs.lock().unwrap();
        l.web_bodies.push(String::from_utf8_lossy(&body).to_string());
        if let Some(c) = headers.get(header::COOKIE).and_then(|v| v.to_str().ok()) {
            l.web_cookies.push(c.to_string());
        }
    }
    Json(json!({
        "status_code": 0,
        "data": [
            {
                "uid": 2000,
                "sec_uid": "sec-peer",
                "nickname": "小鹿",
                "remark_name": "",
                "avatar_thumb": { "url_list": ["https://img.example/peer.jpg"] }
            },
            {
                "uid": 3000,
                "sec_uid": "sec-other",
                "nickname": "阿梨",
                "remark_name": "梨梨",
                "avatar_thumb": { "url_list": ["https://img.example/other.jpg"] }
            }
        ]
    }))
}

fn request_has_cursor(body: &[u8]) -> bool {
    let Some(top) = pb_parse(body) else { return false };
    let Some((_, PbVal::Bytes(rb))) = top.iter().find(|(f, _)| *f == 8) else {
        return false;
    };
    let Some(rbf) = pb_parse(rb) else { return false };
    let Some((_, PbVal::Bytes(inner))) = rbf.iter().find(|(f, _)| *f == 2043) else {
        return false;
    };
    let Some(parsed) = pb_parse(inner) else { return false };
    parsed.iter().any(|(f, v)| *f == 1 && matches!(v, PbVal::Varint(_)))
}

async fn mock_im_init(
    AxumState(logs): AxumState<Logs>,
    headers: HeaderMap,
    body: Bytes,
) -> AxResponse {
    let bytes = body.to_vec();
    let page2 = request_has_cursor(&bytes);
    {
        let mut l = logs.lock().unwrap();
        l.init_has_cursor.push(page2);
        if let Some(c) = headers.get(header::COOKIE).and_then(|v| v.to_str().ok()) {
            l.im_cookies.push(c.to_string());
        }
    }
    let me = 1000u64;
    let body = if !page2 {
        let p2p = mock_chat_block(
            "0:1:1000:2000",
            9007199254740993,
            1,
            "",
            "",
            &[
                mock_participant(me, "sec-me", ""),
                mock_participant(2000, "sec-peer", ""),
            ],
            &[mock_message(1, 10, 1, 2000, "你好", 1_700_000_000_000)],
            2,
        );
        let group = mock_chat_block(
            "8888",
            8888,
            2,
            "测试群",
            "https://img.example/group.png",
            &[mock_participant(me, "sec-me", ""), mock_participant(3000, "sec-other", "")],
            &[mock_message(2, 20, 2, 3000, "群消息", 1_700_000_000_500)],
            0,
        );
        let mut out = Vec::new();
        out.extend(pb_bytes(1, &p2p));
        out.extend(pb_bytes(1, &group));
        out.extend(pb_uint(2, 1)); // has_more
        out.extend(pb_uint(3, 777)); // next cursor
        out
    } else {
        let other = mock_chat_block(
            "0:1:3000:1000",
            5555,
            1,
            "",
            "",
            &[
                mock_participant(3000, "sec-other", ""),
                mock_participant(me, "sec-me", ""),
            ],
            &[mock_message(3, 30, 3, 1000, "旧会话", 1_600_000_000_000)],
            0,
        );
        let mut out = Vec::new();
        out.extend(pb_bytes(1, &other));
        out.extend(pb_uint(2, 0));
        out
    };
    let reply = mock_reply(2043, me, &body);
    (
        AxStatus::OK,
        [(header::CONTENT_TYPE, "application/x-protobuf")],
        reply,
    )
        .into_response()
}

async fn mock_web_strategy_config(headers: HeaderMap) -> Json<Value> {
    let has_session = headers
        .get(header::COOKIE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|c| c.contains("sessionid=sid-mock"));
    Json(json!({
        "status_code": if has_session { 0 } else { 8 },
        "status_msg": if has_session { "" } else { "用户未登录" },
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
                        "static_url": "https://p11-sign.douyinpic.com/obj/im-resource/1687263281313-ts-abc?s=im_111",
                        "animate_url": "https://p11-sign.douyinpic.com/obj/im-resource/1687263281313-ts-abc?s=im_111",
                        "width": 100, "height": 100, "resource_type": 4
                    },
                    {
                        "display_name": "比心",
                        "static_url": "https://p3-aweme-im-img.byteimg.com/tos-cn-i-7lppr0tkux/bixin.webp~tplv-7lppr0tkux-image.image",
                        "animate_url": "https://p3-aweme-im-img.byteimg.com/tos-cn-i-7lppr0tkux/bixin.webp~tplv-7lppr0tkux-image.image",
                        "width": 200, "height": 200, "resource_type": 2
                    }
                ]
            }
        }
    }))
}

async fn mock_web_emoji_list() -> Json<Value> {
    Json(json!({
        "status_code": 0,
        "emoji_list": [
            {
                "origin_uri": "weixiao.png",
                "display_name": "[微笑]",
                "hide": 0,
                "emoji_url": {
                    "uri": "tos-cn-i-x/abc",
                    "url_list": ["https://p3-pc-sign.douyinpic.com/obj/tos-cn-i-x/abc"]
                }
            },
            {
                "origin_uri": "bixin.png",
                "display_name": "[比心]",
                "hide": 0,
                "emoji_url": {
                    "uri": "tos-cn-i-x/bixin",
                    "url_list": ["https://p3-pc-sign.douyinpic.com/obj/tos-cn-i-x/bixin"]
                }
            }
        ]
    }))
}

async fn spawn_douyin_mocks() -> (String, String, String, Logs) {
    let logs: Logs = Arc::new(Mutex::new(MockLogs::default()));
    let signer = spawn_router(
        Router::new()
            .route("/healthz", ax_get(mock_signer_health))
            .route("/ms_token", ax_get(mock_signer_ms_token))
            .route("/sign", ax_post(mock_signer_sign))
            .route("/passport/identity_token", ax_post(mock_signer_identity_token))
            .route("/identity_token", ax_get(mock_identity_token))
            .route("/ticket_guard", ax_get(mock_signer_ticket_guard))
            .route("/im/send", ax_post(mock_signer_im_send))
            .route("/im/report", ax_post(mock_signer_im_report))
            .route("/aweme/v1/im/consistency/action/report", ax_post(mock_web_action_report))
            .route("/v1/message/send", ax_post(mock_im_send))
            .with_state(logs.clone()),
    )
    .await;
    let web = spawn_router(
        Router::new()
            .route("/aweme/v1/web/im/user/info/", ax_post(mock_web_user_info))
            .route(
                "/aweme/v1/web/im/strategy/config",
                ax_get(mock_web_strategy_config),
            )
            .route("/aweme/v1/web/emoji/list/", ax_get(mock_web_emoji_list))
            .route(
                "/aweme/v1/im/consistency/action/report",
                ax_post(mock_web_action_report),
            )
            // Profile lookups used when a Playwright browser login imports
            // its cookies into the stored protocol session.
            .route("/passport/account/info/v2/", ax_get(mock_pw_account_info))
            .route("/aweme/v1/web/user/profile/self/", ax_get(mock_pw_profile_self))
            .with_state(logs.clone()),
    )
    .await;
    let imapi = spawn_router(
        Router::new()
            .route("/v1/message/get_message_by_init", ax_post(mock_im_init))
            .route("/v2/conversation/get_info_list", ax_post(mock_conversation_info_list))
            .with_state(logs.clone()),
    )
    .await;
    (signer, web, imapi, logs)
}

async fn connect_mock_real_user(
    state: &AppState,
    app: &Router,
) -> (String, String) {
    enable_email_codes(state).await;
    let (cookie, email) = register_user_with_email(state, app, "测试用户").await;
    let user_id = state
        .db
        .find_user_by_email(&email.to_lowercase())
        .await
        .unwrap()
        .expect("registered user")
        .id;
    state
        .db
        .attach_real_account(
            &user_id,
            DouyinAccount {
                nickname: "测试抖音".to_string(),
                douyin_id: "dy_mock_01".to_string(),
                method: "qr".to_string(),
                connected_at: now_ms(),
                avatar: None,
            },
        )
        .await
        .unwrap();
    let mut cookies = BTreeMap::new();
    cookies.insert("sessionid".to_string(), "sid-mock".to_string());
    cookies.insert("s_v_web_id".to_string(), "verify_mock".to_string());
    cookies.insert("ttwid".to_string(), "ttwid-mock".to_string());
    let mut domains = BTreeMap::new();
    domains.insert("sessionid".to_string(), "douyin.com".to_string());
    domains.insert("s_v_web_id".to_string(), "www.douyin.com".to_string());
    domains.insert("ttwid".to_string(), "douyin.com".to_string());
    let session = StoredDouyinSession {
        cookies,
        cookie_domains: domains,
    };
    let device = serde_json::to_string(&json!({
        "s_v_web_id": "verify_mock",
        "ttwid": "ttwid-mock"
    }))
    .unwrap();
    state
        .db
        .save_douyin_session(&user_id, &session, &device, None, now_ms())
        .await
        .unwrap();
    (user_id, cookie)
}

#[tokio::test]
async fn sticker_panel_lists_interactive_stickers_and_small_emojis() {
    let (signer, web, imapi, _logs) = spawn_douyin_mocks().await;
    let mut cfg = test_cfg();
    cfg.signer_url = signer;
    cfg.douyin_web_base = web;
    cfg.douyin_imapi_base = imapi;
    let db = Db::connect_isolated(&test_database_url()).await.unwrap();
    let state = AppState::new(cfg, db);
    let app = api::app(state.clone());
    let (_user_id, cookie) = connect_mock_real_user(&state, &app).await;

    let (status, _, body) = send(
        &app,
        get_req("/api/douyin/stickers", Some(&cookie)),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body={body}");
    let stickers = body["stickers"].as_array().unwrap();
    assert_eq!(stickers.len(), 2, "body={body}");
    assert_eq!(stickers[0]["name"], "续火花");
    assert_eq!(stickers[0]["animated"], true);
    assert_eq!(stickers[0]["width"], 100);
    assert_eq!(
        stickers[0]["id"],
        "obj/im-resource/1687263281313-ts-abc"
    );
    assert!(stickers[0]["url"]
        .as_str()
        .unwrap()
        .contains("/obj/im-resource/1687263281313-ts-abc"));
    assert_eq!(stickers[1]["name"], "比心");
    assert!(stickers[1]["url"]
        .as_str()
        .unwrap()
        .contains("p3-aweme-im-img.byteimg.com"));
    let emojis = body["emojis"].as_array().unwrap();
    assert_eq!(emojis.len(), 2);
    assert_eq!(emojis[0]["id"], "weixiao");
    assert_eq!(emojis[0]["name"], "[微笑]");
    assert!(body.get("stickersError").is_none());

    // Without a connected account the endpoint refuses to guess.
    let (status, _, _) = send(&app, get_req("/api/douyin/stickers", None)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn send_now_sends_stickers_as_awe_507_messages() {
    let (signer, web, imapi, logs) = spawn_douyin_mocks().await;
    let mut cfg = test_cfg();
    cfg.signer_url = signer;
    cfg.douyin_web_base = web;
    cfg.douyin_imapi_base = imapi;
    let db = Db::connect_isolated(&test_database_url()).await.unwrap();
    let state = AppState::new(cfg, db);
    let app = api::app(state.clone());
    let (_user_id, cookie) = connect_mock_real_user(&state, &app).await;

    let sticker_url = "https://p11-sign.douyinpic.com/obj/im-resource/1687263281313-ts-abc?s=im_111";
    let sticker = json!({
        "kind": "sticker",
        "stickerId": "obj/im-resource/1687263281313-ts-abc",
        "name": "续火花",
        "url": sticker_url
    });
    let (status, _, ws) = send(
        &app,
        json_req(
            "POST",
            "/api/sparks/batch", json!({ "sparks": [json!({
                "name": "表情好友",
                "douyinId": "2000",
                "tone": "moss",
                "time": "09:15",
                "message": sticker,
                "enabled": true,
                "conversationId": "0:1:1000:2000",
                "conversationShortId": "9007199254740993",
                "conversationType": 1
            })] }),
            Some(&cookie),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "ws={ws}");
    let schedule_id = ws["schedules"][0]["id"].as_str().unwrap().to_string();

    let (status, _, ws) = send(
        &app,
        json_req(
            "POST",
            &format!("/api/schedules/{schedule_id}/send"),
            json!({}),
            Some(&cookie),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "ws={ws}");
    assert_eq!(ws["history"][0]["status"], "sent");
    assert_eq!(ws["history"][0]["message"], sticker);

    let bodies = logs.lock().unwrap().send_bodies.clone();
    assert_eq!(bodies.len(), 1, "one message/send request expected");
    let top = pb_parse(&bodies[0]).expect("send envelope protobuf");
    let request_body = top
        .iter()
        .find_map(|(field, value)| match (field, value) {
            (8, PbVal::Bytes(bytes)) => Some(*bytes),
            _ => None,
        })
        .expect("request body field 8");
    let rb = pb_parse(request_body).expect("request body");
    let send_body = rb
        .iter()
        .find_map(|(field, value)| match (field, value) {
            (100, PbVal::Bytes(bytes)) => Some(*bytes),
            _ => None,
        })
        .expect("send body field 100");
    let fields = pb_parse(send_body).expect("send body protobuf");
    let message_type = fields.iter().find_map(|(field, value)| match (field, value) {
        (6, PbVal::Varint(n)) => Some(*n),
        _ => None,
    });
    assert_eq!(message_type, Some(5), "sticker message type must be 5");
    let content_bytes = fields
        .iter()
        .find_map(|(field, value)| match (field, value) {
            (4, PbVal::Bytes(bytes)) => Some(*bytes),
            _ => None,
        })
        .expect("content field 4");
    let content: Value = serde_json::from_slice(content_bytes).expect("content JSON");
    assert_eq!(content["aweType"], 507);
    assert_eq!(content["image_type"], "gif");
    assert_eq!(content["display_name"], "续火花");
    assert_eq!(content["width"], 100);
    assert_eq!(content["height"], 100);
    assert_eq!(content["url"]["uri"], sticker_url);
    assert_eq!(content["url"]["url_list"][0], sticker_url);

    // The pre-send consistency action report must be filed before
    // message/send with the same client_message_id, content and message type.
    let cmid = fields
        .iter()
        .find_map(|(field, value)| match (field, value) {
            (8, PbVal::Bytes(bytes)) => Some(String::from_utf8_lossy(bytes).to_string()),
            _ => None,
        })
        .expect("client_message_id field 8");
    let content_text = String::from_utf8_lossy(content_bytes).to_string();
    let snapshot = logs.lock().unwrap();
    assert_eq!(
        snapshot.events,
        vec!["report".to_string(), "send".to_string()],
        "action report must precede message/send"
    );
    let report = &snapshot.report_params[0];
    assert_eq!(report["fp"], "verify_mock");
    assert_eq!(report["uid"], "1000");
    assert_eq!(report["conversation_id"], "0:1:1000:2000");
    assert_eq!(report["conversation_short_id"], "9007199254740993");
    assert_eq!(report["client_message_id"], cmid.as_str());
    assert_eq!(report["content"], content_text.as_str());
    assert_eq!(report["message_type"], 5);
    assert!(report["action_time_ms"].as_u64().unwrap() > 1_700_000_000_000);
    assert!(report["base"].as_str().unwrap().starts_with("http://127.0.0.1:"));
    let posted: Value = serde_json::from_str(&snapshot.report_bodies[0]).expect("report body JSON");
    assert_eq!(posted["payload"], format!("payload-for-{cmid}"));
    let headers = &snapshot.report_headers[0];
    let header_str = |name: &str| headers.get(name).and_then(|v| v.to_str().ok());
    assert_eq!(header_str("content-type"), Some("application/json"));
    assert_eq!(header_str("origin"), Some("https://www.douyin.com"));
    assert_eq!(header_str("referer"), Some("https://www.douyin.com/chat?isPopup=1"));
    assert_eq!(header_str("x-secsdk-csrf-token"), Some("DOWNGRADE"));
    assert!(header_str("cookie").unwrap_or("").contains("verify_mock"));
}

#[tokio::test]
async fn real_chat_list_pages_and_resolves_profiles() {
    let (signer, web, imapi, logs) = spawn_douyin_mocks().await;
    let mut cfg = test_cfg();
    cfg.signer_url = signer;
    cfg.douyin_web_base = web;
    cfg.douyin_imapi_base = imapi;
    let db = Db::connect_isolated(&test_database_url()).await.unwrap();
    let state = AppState::new(cfg, db);
    let app = api::app(state.clone());
    let (_user_id, cookie) = connect_mock_real_user(&state, &app).await;

    // 1) Conversation list pages through get_message_by_init and resolves
    //    direct-chat names through the signed im/user/info call.
    let (status, _, body) = send(
        &app,
        get_req("/api/douyin/chats?limit=10", Some(&cookie)),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body={body}");
    let chats = body["chats"].as_array().unwrap();
    assert_eq!(chats.len(), 3, "chats={chats:?}");
    // Most recent first: group (500ms), p2p (0ms), other (old).
    assert_eq!(chats[0]["conversationId"], "8888");
    assert_eq!(chats[0]["name"], "测试群");
    assert_eq!(chats[0]["isGroup"], true);
    assert_eq!(chats[0]["avatar"], "https://img.example/group.png");
    assert_eq!(chats[0]["lastMessage"], "群消息");
    assert_eq!(chats[0]["conversationShortId"], "8888");
    let direct = chats
        .iter()
        .find(|c| c["conversationId"] == "0:1:1000:2000")
        .expect("direct chat");
    assert_eq!(direct["name"], "小鹿");
    assert_eq!(direct["avatar"], "https://img.example/peer.jpg");
    assert_eq!(direct["peerUid"], "2000");
    assert_eq!(direct["peerSecUid"], "sec-peer");
    assert_eq!(direct["conversationShortId"], "9007199254740993");
    assert_eq!(direct["conversationType"], 1);
    assert_eq!(direct["unreadCount"], 2);
    assert_eq!(direct["lastMessage"], "你好");
    assert_eq!(direct["lastMessageTime"], 1_700_000_000_000i64);
    assert_eq!(direct["lastMessageIndex"], "10");
    // The remark name from the profile response wins over the nickname.
    let remarked = chats
        .iter()
        .find(|c| c["conversationId"] == "0:1:3000:1000")
        .expect("paged chat");
    assert_eq!(remarked["name"], "梨梨");
    assert_eq!(remarked["lastMessage"], "旧会话");

    let l = logs.lock().unwrap();
    assert_eq!(l.init_has_cursor, vec![false, true], "should page with cursor");
    // The profile request was signed with msToken/verifyFp/fp and sent session cookies.
    assert_eq!(l.sign_bodies.len(), 1);
    let signed_payload: Value = serde_json::from_str(&l.sign_bodies[0]).unwrap();
    let signed_url = signed_payload["url"].as_str().unwrap();
    assert!(signed_url.contains("msToken=ms-test-token"));
    assert!(signed_url.contains("verifyFp=verify_mock"));
    assert!(signed_url.contains("fp=verify_mock"));
    assert!(signed_payload["cookie"].as_str().unwrap().contains("sessionid=sid-mock"));
    assert!(l.web_bodies[0].contains("sec_user_ids="));
    assert!(l.web_bodies[0].contains("sec-peer"));
    let web_cookie = &l.web_cookies[0];
    assert!(web_cookie.contains("sessionid=sid-mock"));
    assert!(web_cookie.contains("s_v_web_id=verify_mock"));
    drop(l);

}

#[tokio::test]
async fn chat_endpoints_require_a_connected_douyin_account() {
    let (state, app) = test_state().await;
    let cookie = register_user(&state, &app, "林夏").await;

    let (status, _, body) = send(
        &app,
        get_req("/api/douyin/chats", Some(&cookie)),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body["error"].as_str().unwrap().contains("请先连接抖音账号"));

    let _ = state;
}

#[tokio::test]
async fn add_spark_persists_and_deduplicates_bound_conversation() {
    let (state, app) = test_state().await;
    let cookie = register_connected_user(&state, &app, "林夏").await;
    let payload = json!({
        "name": "真实好友",
        "douyinId": "2000",
        "tone": "moss",
        "time": "09:15",
        "message": "早呀",
        "enabled": true,
        "conversationId": "0:1:1000:2000",
        "conversationShortId": "9007199254740993",
        "conversationType": 1,
        "streak": 47,
        "sparkStatus": "rekindling",
        "sparkStatusText": "重燃中 1/3",
        "sparkStatusUntil": 1_800_000_000_000_i64
    });
    let (status, _, ws) = send(
        &app,
        json_req("POST", "/api/sparks/batch", json!({ "sparks": [payload.clone()] }), Some(&cookie)),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "ws={ws}");
    let spark = ws["sparks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["conversationId"] == "0:1:1000:2000")
        .expect("bound spark");
    assert_eq!(spark["conversationShortId"], "9007199254740993");
    assert_eq!(spark["conversationType"], 1);
    assert_eq!(spark["streak"], 47);
    assert_eq!(spark["sparkStatus"], "rekindling");
    assert_eq!(spark["sparkStatusText"], "重燃中 1/3");
    assert_eq!(spark["sparkStatusUntil"], 1_800_000_000_000_i64);

    // Same conversation id under a different name is still a duplicate.
    let mut duplicate = payload;
    duplicate["name"] = json!("另一个名字");
    duplicate["douyinId"] = json!("another");
    let (status, _, body) = send(
        &app,
        json_req("POST", "/api/sparks/batch", json!({ "sparks": [duplicate] }), Some(&cookie)),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(body["error"].as_str().unwrap().contains("已添加"));

    // Invalid conversation metadata is rejected.
    let (status, _, _) = send(
        &app,
        json_req(
            "POST",
            "/api/sparks/batch", json!({ "sparks": [json!({
                "name": "坏会话",
                "douyinId": "x",
                "tone": "sky",
                "time": "09:15",
                "message": "hi",
                "conversationId": "0:1:1000:2000",
                "conversationShortId": "not-a-number",
                "conversationType": 1
            })] }),
            Some(&cookie),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn add_sparks_batch_creates_every_friend_atomically() {
    let (state, app) = test_state().await;
    let cookie = register_connected_user(&state, &app, "批量守护").await;
    let entry = |name: &str, uid: &str, conversation: &str| {
        json!({
            "name": name,
            "douyinId": uid,
            "tone": "moss",
            "time": "21:30",
            "message": "晚点聊",
            "enabled": true,
            "conversationId": conversation,
            "conversationType": 1
        })
    };

    let (status, _, ws) = send(
        &app,
        json_req(
            "POST",
            "/api/sparks/batch",
            json!({ "sparks": [entry("好友甲", "1001", "0:1:1000:1001"), entry("好友乙", "1002", "0:1:1000:1002")] }),
            Some(&cookie),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "ws={ws}");
    assert_eq!(ws["sparks"].as_array().unwrap().len(), 2);
    assert_eq!(ws["schedules"].as_array().unwrap().len(), 2);
    for spark in ws["sparks"].as_array().unwrap() {
        assert!(
            ws["schedules"]
                .as_array()
                .unwrap()
                .iter()
                .any(|s| s["sparkId"] == spark["id"]),
            "every spark gets a schedule"
        );
    }

    // Duplicate inside the same batch fails the whole batch, adding nothing new.
    let (status, _, _) = send(
        &app,
        json_req(
            "POST",
            "/api/sparks/batch",
            json!({ "sparks": [entry("好友丙", "1003", "0:1:1000:1003"), entry("好友丙二号", "1004", "0:1:1000:1003")] }),
            Some(&cookie),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (_, _, ws) = send(&app, json_req("GET", "/api/state", json!(null), Some(&cookie))).await;
    assert_eq!(ws["sparks"].as_array().unwrap().len(), 2);

    // Empty batch is rejected.
    let (status, _, _) = send(
        &app,
        json_req("POST", "/api/sparks/batch", json!({ "sparks": [] }), Some(&cookie)),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn batch_schedule_and_spark_management() {
    let (state, app) = test_state().await;
    let cookie = register_connected_user(&state, &app, "批量管理").await;
    let entry = |name: &str, uid: &str, conversation: &str| {
        json!({
            "name": name,
            "douyinId": uid,
            "tone": "moss",
            "time": "21:30",
            "message": "晚点聊",
            "enabled": true,
            "conversationId": conversation,
            "conversationType": 1
        })
    };
    let (status, _, ws) = send(
        &app,
        json_req(
            "POST",
            "/api/sparks/batch",
            json!({ "sparks": [
                entry("好友甲", "2001", "0:1:2000:2001"),
                entry("好友乙", "2002", "0:1:2000:2002"),
                entry("好友丙", "2003", "0:1:2000:2003")
            ] }),
            Some(&cookie),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "ws={ws}");
    let sparks = ws["sparks"].as_array().unwrap().clone();
    let schedules = ws["schedules"].as_array().unwrap().clone();
    let schedule_ids: Vec<String> = schedules
        .iter()
        .map(|s| s["id"].as_str().unwrap().to_string())
        .collect();

    // Empty id lists are rejected.
    let (status, _, _) = send(
        &app,
        json_req(
            "POST",
            "/api/schedules/batch/toggle",
            json!({ "scheduleIds": [], "enabled": false }),
            Some(&cookie),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Batch pause two plans; duplicates are ignored and the third stays enabled.
    let (status, _, ws) = send(
        &app,
        json_req(
            "POST",
            "/api/schedules/batch/toggle",
            json!({ "scheduleIds": [schedule_ids[0], schedule_ids[1], schedule_ids[0]], "enabled": false }),
            Some(&cookie),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "ws={ws}");
    let enabled_of = |ws: &Value, id: &str| {
        ws["schedules"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["id"] == id)
            .unwrap()["enabled"]
            .as_bool()
            .unwrap()
    };
    assert!(!enabled_of(&ws, &schedule_ids[0]));
    assert!(!enabled_of(&ws, &schedule_ids[1]));
    assert!(enabled_of(&ws, &schedule_ids[2]));

    // Unknown ids alone are a 404.
    let (status, _, _) = send(
        &app,
        json_req(
            "POST",
            "/api/schedules/batch/toggle",
            json!({ "scheduleIds": ["schedule-missing"], "enabled": false }),
            Some(&cookie),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Batch edit time, message and enabled state for two plans.
    let (status, _, ws) = send(
        &app,
        json_req(
            "PUT",
            "/api/schedules/batch",
            json!({
                "scheduleIds": [schedule_ids[0], schedule_ids[1]],
                "time": "06:45",
                "message": " 早安 ",
                "enabled": true
            }),
            Some(&cookie),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "ws={ws}");
    for id in &schedule_ids[0..2] {
        let plan = ws["schedules"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["id"] == id.as_str())
            .unwrap();
        assert_eq!(plan["time"], "06:45");
        assert_eq!(plan["message"], "早安");
        assert!(plan.get("messages").is_none());
        assert_eq!(plan["enabled"], true);
    }
    let untouched = ws["schedules"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"] == schedule_ids[2].as_str())
        .unwrap();
    assert_eq!(untouched["time"], "21:30");

    // Invalid time fails validation before touching any plan.
    let (status, _, _) = send(
        &app,
        json_req(
            "PUT",
            "/api/schedules/batch",
            json!({
                "scheduleIds": [schedule_ids[0]],
                "time": "25:99",
                "message": "你好",
                "enabled": true
            }),
            Some(&cookie),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Batch send records one attempt per plan; without a Douyin session every
    // send fails and the response reports each result.
    let history_before = ws["history"].as_array().unwrap().len();
    let (status, _, body) = send(
        &app,
        json_req(
            "POST",
            "/api/schedules/batch/send",
            json!({ "scheduleIds": [schedule_ids[0], schedule_ids[1]] }),
            Some(&cookie),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body={body}");
    let results = body["results"].as_array().unwrap();
    assert_eq!(results.len(), 2);
    for result in results {
        assert_eq!(result["status"], "failed");
        assert!(result["name"].as_str().is_some_and(|n| !n.is_empty()));
        assert!(result["error"].as_str().is_some_and(|e| !e.is_empty()));
    }
    let ws = &body["state"];
    assert_eq!(ws["history"].as_array().unwrap().len(), history_before + 2);
    for id in &schedule_ids[0..2] {
        let plan = ws["schedules"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["id"] == id.as_str())
            .unwrap();
        assert_eq!(plan["message"], "早安");
    }

    // Deleting a friend removes the spark, its plan and its delivery history.
    let removed_spark = sparks[0]["id"].as_str().unwrap().to_string();
    let removed_schedule = schedule_ids[0].clone();
    let (status, _, ws) = send(
        &app,
        json_req(
            "POST",
            "/api/sparks/batch/delete",
            json!({ "sparkIds": [removed_spark] }),
            Some(&cookie),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "ws={ws}");
    assert_eq!(ws["sparks"].as_array().unwrap().len(), 2);
    assert!(
        ws["sparks"].as_array().unwrap().iter().all(|s| s["id"] != removed_spark.as_str())
    );
    assert!(
        ws["schedules"].as_array().unwrap().iter().all(|s| s["id"] != removed_schedule.as_str())
    );
    assert!(
        ws["history"].as_array().unwrap().iter().all(|d| d["sparkId"] != removed_spark.as_str())
    );
    // The other friend's failed delivery stays in history.
    assert_eq!(ws["history"].as_array().unwrap().len(), 1);

    let (status, _, _) = send(
        &app,
        json_req(
            "POST",
            "/api/sparks/batch/delete",
            json!({ "sparkIds": ["spark-missing"] }),
            Some(&cookie),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn stickers_persist_in_schedules_and_bad_links_are_rejected() {
    let (state, app) = test_state().await;
    let cookie = register_connected_user(&state, &app, "表情测试").await;
    let sticker = json!({
        "kind": "sticker",
        "stickerId": "9001",
        "name": "续火花",
        "url": "https://p11-sign.douyinpic.com/obj/im-resource/1687263281313-ts-abc?s=im_111"
    });
    let (status, _, ws) = send(
        &app,
        json_req(
            "POST",
            "/api/sparks/batch", json!({ "sparks": [json!({
                "name": "表情好友",
                "douyinId": "3000",
                "tone": "moss",
                "time": "09:15",
                "message": "文字",
                "enabled": true
            })] }),
            Some(&cookie),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "ws={ws}");
    assert_eq!(ws["schedules"][0]["message"], "文字");
    let schedule_id = ws["schedules"][0]["id"].as_str().unwrap().to_string();

    let (status, _, ws) = send(
        &app,
        json_req(
            "PUT",
            &format!("/api/schedules/{schedule_id}"),
            json!({"time": "10:00", "message": sticker, "enabled": true}),
            Some(&cookie),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "ws={ws}");
    assert_eq!(ws["schedules"][0]["message"], sticker);

    let (status, _, body) = send(
        &app,
        json_req(
            "PUT",
            &format!("/api/schedules/{schedule_id}"),
            json!({
                "time": "10:00",
                "message": {
                    "kind": "sticker",
                    "stickerId": "1",
                    "name": "坏链接",
                    "url": "https://evil.example/obj/im-resource/x"
                },
                "enabled": true
            }),
            Some(&cookie),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "body={body}");
    assert!(body["error"].as_str().unwrap().contains("表情链接无效"));
}

#[tokio::test]
async fn non_api_routes_are_not_served() {
    let (_state, app) = test_state().await;
    let (status, _, body) = send(&app, get_req("/", None)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"], "接口不存在");
    let (status, _, body) = send(&app, get_req("/index.html", None)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"], "接口不存在");
}

#[tokio::test]
async fn error_messages_follow_accept_language() {
    let (_state, app) = test_state().await;

    let english_req = |path: &str| {
        Request::builder()
            .method("GET")
            .uri(path)
            .header(header::ACCEPT_LANGUAGE, "en-US,en;q=0.9")
            .body(Body::empty())
            .unwrap()
    };

    // Unknown routes and unauthenticated requests are localized on request.
    let (status, _, body) = send(&app, english_req("/api/nope")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"], "Endpoint not found");

    let (status, _, body) = send(&app, english_req("/api/state")).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"], "Please sign in first");

    // Without the header the same error stays in Chinese.
    let (status, _, body) = send(&app, get_req("/api/state", None)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"], "请先登录");
}

/// Reads frames from an SSE body until an event named `expected` arrives.
async fn next_sse_event(body: &mut Body, expected: &str) -> String {
    let mut buffer = String::new();
    let marker = format!("event: {expected}");
    loop {
        let frame = tokio::time::timeout(std::time::Duration::from_secs(5), body.frame())
            .await
            .expect("sse event timed out")
            .expect("sse stream closed early")
            .expect("sse frame error");
        if let Ok(bytes) = frame.into_data() {
            buffer.push_str(&String::from_utf8_lossy(&bytes));
            if buffer.contains(&marker) {
                return buffer;
            }
        }
    }
}

#[tokio::test]
async fn events_stream_pushes_state_and_session_notices() {
    let (state, app) = test_state().await;

    // The stream requires a signed-in session.
    let (status, _, _) = send(&app, get_req("/api/events", None)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (cookie, email) = register_user_with_email(&state, &app, "sse-owner").await;
    let (other_cookie, _) = register_user_with_email(&state, &app, "sse-other").await;
    let user_id = state
        .db
        .find_user_by_email(&email.to_lowercase())
        .await
        .unwrap()
        .expect("user row")
        .id;

    let res = app
        .clone()
        .oneshot(get_req("/api/events", Some(&cookie)))
        .await
        .expect("open events stream");
    assert_eq!(res.status(), StatusCode::OK);
    let content_type = res
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_string();
    assert!(
        content_type.starts_with("text/event-stream"),
        "unexpected content-type: {content_type}"
    );
    let mut stream_body = res.into_body();

    // Another user's mutation must not reach this stream.
    let (status, _, _) = send(
        &app,
        json_req(
            "PATCH",
            "/api/state/prefs",
            json!({ "notifyFailure": false }),
            Some(&other_cookie),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let leaked =
        tokio::time::timeout(std::time::Duration::from_millis(300), stream_body.frame()).await;
    assert!(leaked.is_err(), "another user's change leaked into this stream");

    // A state mutation by this user reaches its stream.
    let (status, _, _) = send(
        &app,
        json_req(
            "PATCH",
            "/api/state/prefs",
            json!({ "notifyFailure": false }),
            Some(&cookie),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let event = next_sse_event(&mut stream_body, "state").await;
    assert!(event.contains("data: changed"), "unexpected event: {event}");

    // Revoking every session pushes a `session` event on the open stream.
    let revoked = state.db.revoke_user_sessions(&user_id).await.unwrap();
    assert!(revoked >= 1);
    let event = next_sse_event(&mut stream_body, "session").await;
    assert!(event.contains("data: ended"), "unexpected event: {event}");
}

// ---------------------------------------------------------------------------
// Playwright browser login (mock worker)
// ---------------------------------------------------------------------------

use axum::extract::Query as AxQuery;
use douyin_fire_backend::app::settings::{
    LoginMethods, RuntimeSettings, SETTINGS_KEY as RUNTIME_SETTINGS_KEY,
};
use std::collections::HashMap as StdHashMap;

#[derive(Default)]
struct PwMockLogs {
    start_options: Vec<Value>,
    deletes: Vec<Option<i64>>,
    auth_headers: Vec<String>,
}

struct PwMock {
    logs: Mutex<PwMockLogs>,
    session: Mutex<Value>,
    started_at: Mutex<i64>,
}

type PwMockHandle = Arc<PwMock>;

impl PwMock {
    fn new() -> PwMockHandle {
        Arc::new(PwMock {
            logs: Mutex::new(PwMockLogs::default()),
            session: Mutex::new(Value::Null),
            started_at: Mutex::new(1_800_000_000_000),
        })
    }

    /// Simulates the user finishing sign-in in the browser window.
    fn complete(&self, cookies: Value, domains: Value) {
        let started_at = *self.started_at.lock().unwrap();
        *self.session.lock().unwrap() = json!({
            "status": "done",
            "description": "",
            "startedAt": started_at,
            "finishedAt": started_at + 1000,
            "cookies": cookies,
            "cookieDomains": domains,
            "account": null,
        });
    }
}

async fn mock_pw_health() -> Json<Value> {
    Json(json!({
        "ok": true,
        "service": "douyin-fire-playwright",
        "playwright": true,
        "browser": "C:/Program Files/Google/Chrome/Application/chrome.exe",
        "error": "",
    }))
}

async fn mock_pw_start(
    AxumState(mock): AxumState<PwMockHandle>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Json<Value> {
    {
        let mut logs = mock.logs.lock().unwrap();
        logs.start_options.push(body["options"].clone());
        if let Some(auth) = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()) {
            logs.auth_headers.push(auth.to_string());
        }
    }
    let started_at = {
        let mut at = mock.started_at.lock().unwrap();
        *at += 1000;
        *at
    };
    let snapshot = json!({
        "status": "waiting",
        "description": "请在打开的浏览器窗口中完成抖音登录（扫码或验证码）",
        "startedAt": started_at,
        "finishedAt": null,
        "cookies": [],
        "cookieDomains": {},
        "account": null,
    });
    *mock.session.lock().unwrap() = snapshot.clone();
    Json(snapshot)
}

async fn mock_pw_get(AxumState(mock): AxumState<PwMockHandle>) -> (AxStatus, Json<Value>) {
    let snapshot = mock.session.lock().unwrap().clone();
    if snapshot.is_null() {
        (
            AxStatus::NOT_FOUND,
            Json(json!({ "error": "没有进行中的浏览器登录" })),
        )
    } else {
        (AxStatus::OK, Json(snapshot))
    }
}

async fn mock_pw_delete(
    AxumState(mock): AxumState<PwMockHandle>,
    AxQuery(query): AxQuery<StdHashMap<String, String>>,
) -> Json<Value> {
    let expected = query.get("startedAt").and_then(|v| v.parse::<i64>().ok());
    mock.logs.lock().unwrap().deletes.push(expected);
    let mut session = mock.session.lock().unwrap();
    let current_started = session["startedAt"].as_i64();
    if !session.is_null() && (expected.is_none() || expected == current_started) {
        *session = Value::Null;
    }
    Json(json!({ "ok": true }))
}

async fn spawn_pw_mock() -> (String, PwMockHandle) {
    let mock = PwMock::new();
    let url = spawn_router(
        Router::new()
            .route("/healthz", ax_get(mock_pw_health))
            .route(
                "/session",
                ax_get(mock_pw_get)
                    .post(mock_pw_start)
                    .delete(mock_pw_delete),
            )
            .with_state(mock.clone()),
    )
    .await;
    (url, mock)
}

async fn mock_pw_account_info() -> Json<Value> {
    Json(json!({
        "data": {
            "user_id": 1000,
            "user_id_str": "1000",
            "screen_name": "passport-pw",
            "unique_id": "passport-pw-id",
            "avatar_url": "https://p3.example/passport-pw.jpeg"
        }
    }))
}

async fn mock_pw_profile_self() -> Json<Value> {
    Json(json!({
        "status_code": 0,
        "user": {
            "nickname": "浏览器登录用户",
            "unique_id": "dy_pw_mock",
            "avatar_thumb": { "url_list": ["https://p3.example/pw.jpeg"] }
        }
    }))
}

#[tokio::test]
async fn playwright_login_imports_cookies_and_im_send_stays_protocol() {
    let (signer, web, imapi, logs) = spawn_douyin_mocks().await;
    let (pw_url, pw) = spawn_pw_mock().await;
    let mut cfg = test_cfg();
    cfg.signer_url = signer;
    cfg.douyin_web_base = web;
    cfg.douyin_imapi_base = imapi;
    cfg.playwright_url = pw_url;
    cfg.playwright_token = Some("pw-secret".to_string());
    let db = Db::connect_isolated(&test_database_url()).await.unwrap();
    let state = AppState::new(cfg, db);
    let app = api::app(state.clone());
    enable_email_codes(&state).await;
    let (cookie, email) = register_user_with_email(&state, &app, "浏览器用户").await;
    let user_id = state
        .db
        .find_user_by_email(&email.to_lowercase())
        .await
        .unwrap()
        .unwrap()
        .id;

    // Health advertises the enabled sign-in methods and the ready browser worker.
    let (status, _, health) = send(&app, get_req("/api/health", None)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        health["loginMethods"],
        json!({ "qr": true, "password": true, "sms": true, "playwright": true })
    );
    assert_eq!(health["playwright"]["ready"], true);
    assert_eq!(
        health["playwright"]["browser"],
        "C:/Program Files/Google/Chrome/Application/chrome.exe"
    );

    // 1) Start opens a browser window on the worker with the admin-tunable options.
    let (status, headers, snap) = send(
        &app,
        json_req("POST", "/api/douyin/playwright", json!({}), Some(&cookie)),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "snap={snap}");
    assert_eq!(snap["status"], "waiting");
    assert_eq!(
        headers
            .get(header::CACHE_CONTROL)
            .and_then(|v| v.to_str().ok()),
        Some("no-store")
    );
    {
        let l = pw.logs.lock().unwrap();
        assert_eq!(l.auth_headers, vec!["Bearer pw-secret".to_string()]);
        assert_eq!(
            l.start_options[0],
            json!({ "executable": "", "headless": false, "timeoutMinutes": 10 })
        );
    }

    // Starting again while the same browser session is open is idempotent.
    let (status, _, again) = send(
        &app,
        json_req("POST", "/api/douyin/playwright", json!({}), Some(&cookie)),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(again["status"], "waiting");
    assert_eq!(pw.logs.lock().unwrap().start_options.len(), 1);

    // Polling while the user is still signing in reports waiting.
    let (status, _, waiting) =
        send(&app, get_req("/api/douyin/playwright/status", Some(&cookie))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(waiting["status"], "waiting");
    assert!(waiting.get("account").is_none());

    // 2) The user finishes signing in: the worker reports cookies and the
    //    backend imports them into the standard protocol session store.
    pw.complete(
        json!([
            { "name": "sessionid", "value": "sid-pw-browser" },
            { "name": "sessionid_ss", "value": "sid-pw-browser-ss" },
            { "name": "ttwid", "value": "ttwid-pw-browser" },
            { "name": "s_v_web_id", "value": "verify_pw_browser" },
            { "name": "msToken", "value": "ms-pw-browser" }
        ]),
        json!({
            "sessionid": ".douyin.com",
            "sessionid_ss": ".douyin.com",
            "ttwid": ".douyin.com",
            "s_v_web_id": "www.douyin.com",
            "msToken": ".douyin.com"
        }),
    );
    let (status, _, done) =
        send(&app, get_req("/api/douyin/playwright/status", Some(&cookie))).await;
    assert_eq!(status, StatusCode::OK, "done={done}");
    assert_eq!(done["status"], "done");
    assert_eq!(done["account"]["nickname"], "浏览器登录用户");
    assert_eq!(done["account"]["douyinId"], "dy_pw_mock");
    assert_eq!(done["account"]["method"], "playwright");
    assert_eq!(done["account"]["avatar"], "https://p3.example/pw.jpeg");
    // The browser window is closed once the session is imported.
    assert!(pw
        .logs
        .lock()
        .unwrap()
        .deletes
        .contains(&Some(1_800_000_001_000)));

    // Stored session matches the standard protocol session shape.
    let row = state
        .db
        .load_douyin_session(&user_id)
        .await
        .unwrap()
        .expect("session row");
    assert_eq!(row.session.cookies["sessionid"], "sid-pw-browser");
    assert_eq!(row.session.cookies["s_v_web_id"], "verify_pw_browser");
    assert_eq!(row.session.cookie_domains["sessionid"], "douyin.com");
    assert_eq!(row.session.cookie_domains["s_v_web_id"], "www.douyin.com");
    assert!(row.device_json.contains("verify_pw_browser"));

    let (status, _, ws) = send(&app, get_req("/api/state", Some(&cookie))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(ws["douyin"]["method"], "playwright");

    // Repeated polls stay idempotent: cached account, no second import.
    let (status, _, again) =
        send(&app, get_req("/api/douyin/playwright/status", Some(&cookie))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(again["status"], "done");
    assert_eq!(again["account"]["douyinId"], "dy_pw_mock");
    assert_eq!(
        state
            .db
            .load_douyin_session(&user_id)
            .await
            .unwrap()
            .unwrap()
            .updated_at,
        row.updated_at
    );

    // 3) IM sending still runs over the protocol path with the imported session.
    let (status, _, ws) = send(
        &app,
        json_req(
            "POST",
            "/api/sparks/batch",
            json!({ "sparks": [json!({
                "name": "好友",
                "douyinId": "2000",
                "tone": "moss",
                "time": "09:15",
                "message": "早上好",
                "enabled": true,
                "conversationId": "0:1:1000:2000",
                "conversationShortId": "9007199254740993",
                "conversationType": 1
            })] }),
            Some(&cookie),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "ws={ws}");
    let schedule_id = ws["schedules"][0]["id"].as_str().unwrap().to_string();
    let (status, _, sent) = send(
        &app,
        json_req(
            "POST",
            &format!("/api/schedules/{schedule_id}/send"),
            json!({}),
            Some(&cookie),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "sent={sent}");
    assert_eq!(sent["history"][0]["status"], "sent");
    let l = logs.lock().unwrap();
    assert_eq!(l.events, vec!["report".to_string(), "send".to_string()]);
    let report_cookie = l.report_headers[0]
        .get(header::COOKIE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    assert!(
        report_cookie.contains("sessionid=sid-pw-browser"),
        "report cookie={report_cookie}"
    );
    assert!(
        report_cookie.contains("s_v_web_id=verify_pw_browser"),
        "report cookie={report_cookie}"
    );
}

#[tokio::test]
async fn playwright_session_is_replaced_when_another_browser_starts() {
    let (signer, web, imapi, _logs) = spawn_douyin_mocks().await;
    let (pw_url, pw) = spawn_pw_mock().await;
    let mut cfg = test_cfg();
    cfg.signer_url = signer;
    cfg.douyin_web_base = web;
    cfg.douyin_imapi_base = imapi;
    cfg.playwright_url = pw_url;
    let db = Db::connect_isolated(&test_database_url()).await.unwrap();
    let state = AppState::new(cfg, db);
    let app = api::app(state.clone());
    enable_email_codes(&state).await;
    let (cookie_a, _) = register_user_with_email(&state, &app, "用户甲").await;
    let (cookie_b, _) = register_user_with_email(&state, &app, "用户乙").await;

    let (status, _, snap_a) = send(
        &app,
        json_req("POST", "/api/douyin/playwright", json!({}), Some(&cookie_a)),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(snap_a["status"], "waiting");

    // A still owns the open browser window.
    let (status, _, s) = send(&app, get_req("/api/douyin/playwright/status", Some(&cookie_a))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(s["status"], "waiting");

    // B starts a new browser: the shared worker replaces A's session.
    let (status, _, snap_b) = send(
        &app,
        json_req("POST", "/api/douyin/playwright", json!({}), Some(&cookie_b)),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(snap_b["status"], "waiting");

    // A can no longer read B's session (no cross-user cookie leak).
    let (status, _, s) = send(&app, get_req("/api/douyin/playwright/status", Some(&cookie_a))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(s["status"], "replaced");
    assert!(s.get("account").is_none());
    let (status, _, _) = send(&app, get_req("/api/douyin/playwright/status", Some(&cookie_a))).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // B still sees its own waiting session, then cancels it.
    let (status, _, s) = send(&app, get_req("/api/douyin/playwright/status", Some(&cookie_b))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(s["status"], "waiting");
    let (status, _, _) = send(
        &app,
        json_req("DELETE", "/api/douyin/playwright", json!({}), Some(&cookie_b)),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _, _) = send(&app, get_req("/api/douyin/playwright/status", Some(&cookie_b))).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(
        pw.logs.lock().unwrap().deletes.clone(),
        vec![Some(1_800_000_002_000)]
    );
}

#[tokio::test]
async fn login_methods_follow_admin_settings_and_report_missing_worker() {
    let (state, app) = test_state().await;
    let cookie = register_user(&state, &app, "开关测试").await;

    // Worker not running and auto-start off: health is honest, start is 503.
    let (_, _, health) = send(&app, get_req("/api/health", None)).await;
    assert_eq!(health["playwright"]["ready"], false);
    assert_eq!(health["playwright"]["worker"], false);
    let (status, _, body) = send(
        &app,
        json_req("POST", "/api/douyin/playwright", json!({}), Some(&cookie)),
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "body={body}");
    assert!(body["error"].as_str().unwrap().contains("浏览器登录服务不可用"));

    // Admin turns off QR, SMS and Playwright; password stays enabled.
    let settings = RuntimeSettings {
        login_methods: LoginMethods {
            qr: false,
            password: true,
            sms: false,
            playwright: false,
        },
        ..RuntimeSettings::default()
    };
    state
        .db
        .put_setting(
            RUNTIME_SETTINGS_KEY,
            &serde_json::to_string(&settings).unwrap(),
        )
        .await
        .unwrap();

    let (_, _, health) = send(&app, get_req("/api/health", None)).await;
    assert_eq!(
        health["loginMethods"],
        json!({ "qr": false, "password": true, "sms": false, "playwright": false })
    );

    let (status, _, body) = send(
        &app,
        json_req("POST", "/api/douyin/qr", json!({}), Some(&cookie)),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"], "扫码登录已在管理后台关闭，请改用其他登录方式");

    let (status, _, body) = send(
        &app,
        json_req(
            "POST",
            "/api/douyin/sms/send_code",
            json!({ "mobile": "13800138000" }),
            Some(&cookie),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert!(body["error"]
        .as_str()
        .unwrap()
        .contains("短信验证码登录已在管理后台关闭"));

    let (status, _, body) = send(
        &app,
        json_req("POST", "/api/douyin/playwright", json!({}), Some(&cookie)),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"], "浏览器登录已在管理后台关闭，请改用其他登录方式");

    // Password is still allowed through the gate (it reaches validation).
    let (status, _, body) = send(
        &app,
        json_req(
            "POST",
            "/api/douyin/password",
            json!({ "account": "  ", "password": "x" }),
            Some(&cookie),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], "请输入抖音账号");

    // Playwright status / cancel without an active flow.
    let (status, _, _) = send(&app, get_req("/api/douyin/playwright/status", Some(&cookie))).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _, body) = send(
        &app,
        json_req("DELETE", "/api/douyin/playwright", json!({}), Some(&cookie)),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["ok"], true);
}
