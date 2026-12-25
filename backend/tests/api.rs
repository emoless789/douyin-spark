use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode, header};
use chrono::{Datelike, Local, TimeZone};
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

    let (status, _, _) = send(&app, get_req("/api/workspace", None)).await;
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

    let (status, _, body) = send(&app, get_req("/api/workspace", Some(&alice_cookie))).await;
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

    let (status, _, _) = send(&app, get_req("/api/workspace", Some(&alice_cookie))).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    // Bob's session is unaffected by Alice's logout.
    let (status, _, _) = send(&app, get_req("/api/workspace", Some(&bob_cookie))).await;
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
    let (status, _, _) = send(&app, get_req("/api/workspace", Some(&first_cookie))).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _, _) = send(&app, get_req("/api/workspace", Some(&laptop_cookie))).await;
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
    let (status, _, _) = send(&app, get_req("/api/workspace", Some(&first_cookie))).await;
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

    let (status, _, _) = send(&app, get_req("/api/workspace", Some(&first_cookie))).await;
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
async fn workspace_mutations_on_a_new_account() {
    let (state, app) = test_state().await;
    let cookie = register_connected_user(&state, &app, "林夏").await;

    // A new account starts with no friends, plans, or history; the Douyin connection is bound by the helper.
    let (status, _, ws) = send(&app, get_req("/api/workspace", Some(&cookie))).await;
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
            "/api/sparks",
            json!({"name": "Only A", "douyinId": "dy_only_a", "tone": "moss", "time": "07:00", "days": [1], "messages": ["hi"]}),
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

    // Profile update
    let (status, _, ws) = send(
        &app,
        json_req(
            "PATCH",
            "/api/workspace/profile",
            json!({"name": " 新名字 ", "email": "new@example.com"}),
            Some(&cookie),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(ws["user"]["name"], "新名字");
    assert_eq!(ws["user"]["email"], "new@example.com");

    // Prefs update
    let (status, _, ws) = send(
        &app,
        json_req(
            "PATCH",
            "/api/workspace/prefs",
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
                "days": [5, 1, 3, 3],
                "messages": [" 第一条 ", "第二条"],
                "enabled": true,
                "nextIndex": 2,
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
    assert_eq!(saved["days"], json!([1, 3, 5]));
    assert_eq!(saved["messages"], json!(["第一条", "第二条"]));
    assert_eq!(saved["nextIndex"], 0);
    assert_eq!(saved["createdAt"], original_created_at);
    assert!(saved["enabledAt"].as_i64().unwrap() > 1);

    let (status, _, _) = send(
        &app,
        json_req(
            "PUT",
            schedule_path.as_str(),
            json!({"time": "25:00", "days": [1], "messages": ["x"], "enabled": true}),
            Some(&cookie),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, _, _) = send(
        &app,
        json_req("PUT", "/api/schedules/no-such-id", json!({"time": "09:00", "days": [1], "messages": ["x"], "enabled": true}), Some(&cookie)),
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
            "/api/sparks",
            json!({
                "name": "新朋友",
                "douyinId": "dy_new_0001",
                "tone": "sky",
                "time": "20:00",
                "days": [0, 1, 2, 3, 4, 5, 6],
                "messages": ["你好呀"],
                "enabled": true
            }),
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
            "/api/sparks",
            json!({"name": "新朋友", "douyinId": "dy_other", "tone": "sky", "time": "20:00", "days": [1], "messages": ["hi"]}),
            Some(&cookie),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);

    let (status, _, _) = send(
        &app,
        json_req(
            "POST",
            "/api/sparks",
            json!({"name": "甲", "douyinId": "dy_a", "tone": "bogus", "time": "20:00", "days": [1], "messages": ["hi"]}),
            Some(&cookie),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Send now. With no Douyin session the send is recorded as failed, and the
    // rotation position stays where it was.
    let before = ws["history"].as_array().unwrap().len();
    let next_before = ws["schedules"][0]["nextIndex"].as_u64().unwrap();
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
    assert_eq!(planned["nextIndex"].as_u64().unwrap(), next_before);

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

    let (_, _, ws_a) = send(&app, get_req("/api/workspace", Some(&a))).await;
    let (_, _, ws_b) = send(&app, get_req("/api/workspace", Some(&b))).await;
    assert_eq!(ws_a["user"]["name"], "Alice");
    assert_eq!(ws_b["user"]["name"], "Bob");
    assert_eq!(ws_b["sparks"].as_array().unwrap().len(), 0);

    let (status, _, _) = send(
        &app,
        json_req(
            "POST",
            "/api/sparks",
            json!({"name": "Only A", "douyinId": "dy_only_a", "tone": "moss", "time": "07:00", "days": [1], "messages": ["hi"]}),
            Some(&a),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (_, _, ws_b_after) = send(&app, get_req("/api/workspace", Some(&b))).await;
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
            "/api/sparks",
            json!({"name": "Beibei", "douyinId": "dy_bb_0621", "tone": "teal", "time": "09:00", "days": [0, 1, 2, 3, 4, 5, 6], "messages": ["hi"], "enabled": true}),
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
    let weekday = now_dt.weekday().num_days_from_sunday() as u8;

    let (user_id, _) = state
        .db
        .connected_workspaces()
        .await
        .unwrap()
        .into_iter()
        .next()
        .expect("connected user");
    let _ = user_id;
    let user_id = {
        let ws = state.db.connected_workspaces().await.unwrap();
        ws.into_iter().next().expect("user with workspace").0
    };
    let schedule_id = state
        .db
        .load_workspace(&user_id)
        .await
        .unwrap()
        .unwrap()
        .schedules[0]
        .id
        .clone();
    let ws_before = state.db.load_workspace(&user_id).await.unwrap().unwrap();
    let history_before = ws_before.history.len();

    // Make the schedule due at 20:00 on today's weekday.
    state
        .db
        .mutate_workspace(&user_id, |ws| {
            let schedule = ws
                .schedules
                .iter_mut()
                .find(|s| s.id == schedule_id)
                .unwrap();
            schedule.enabled = true;
            schedule.time = "20:00".to_string();
            schedule.days = vec![weekday];
            schedule.enabled_at = slot - 7_200_000;
            Ok(())
        })
        .await
        .unwrap();

    // A tick whose window starts after the slot must not send retroactively.
    scheduler::tick(&state, slot + 1_000, now).await;
    let ws = state.db.load_workspace(&user_id).await.unwrap().unwrap();
    assert_eq!(ws.history.len(), history_before);

    // The slot falls inside (since, now] and is processed exactly once.
    let since = slot - 15_000;
    scheduler::tick(&state, since, now).await;
    let ws = state.db.load_workspace(&user_id).await.unwrap().unwrap();
    assert_eq!(ws.history.len(), history_before + 1);
    let new_delivery = ws
        .history
        .iter()
        .find(|d| d.schedule_id == schedule_id)
        .expect("scheduled delivery");
    assert_eq!(new_delivery.scheduled_for, slot);
    let schedule = ws.schedules.iter().find(|s| s.id == schedule_id).unwrap();
    // One message in the plan, so rotation wraps back to 0 after the send.
    assert_eq!(schedule.next_index, 0);

    // Running the same tick again must not duplicate that day's delivery.
    scheduler::tick(&state, since, now).await;
    let ws = state.db.load_workspace(&user_id).await.unwrap().unwrap();
    assert_eq!(ws.history.len(), history_before + 1);
}

#[tokio::test]
async fn failed_send_without_douyin_session_keeps_rotation() {
    let (state, app) = test_state().await;
    let cookie = register_connected_user(&state, &app, "林夏").await;

    // A friend with a two-message plan. Sending needs a real Douyin session,
    // so with none the send is recorded as failed.
    let (status, _, ws) = send(
        &app,
        json_req(
            "POST",
            "/api/sparks",
            json!({"name": "Beibei", "douyinId": "dy_bb_0621", "tone": "teal", "time": "09:00", "days": [0, 1, 2, 3, 4, 5, 6], "messages": ["第一条", "第二条"], "enabled": true}),
            Some(&cookie),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let schedule_id = ws["schedules"][0]["id"].as_str().unwrap().to_string();
    let initial_next = ws["schedules"][0]["nextIndex"].as_u64().unwrap() as usize;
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
    let next_after_failure = ws["schedules"][0]["nextIndex"].as_u64().unwrap() as usize;
    assert_eq!(next_after_failure, initial_next, "a failed send must not advance rotation");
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
    read_bodies: Vec<Vec<u8>>,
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

async fn mock_im_messages(body: Bytes) -> AxResponse {
    let mut out = Vec::new();
    out.extend(pb_bytes(
        1,
        &mock_message(11, 10, 5, 2000, "旧消息", 1_700_000_000_000),
    ));
    out.extend(pb_bytes(
        1,
        &mock_message(12, 11, 6, 1000, "新消息", 1_700_000_001_000),
    ));
    out.extend(pb_uint(2, 900));
    out.extend(pb_uint(3, 1));
    let reply = mock_reply(301, 1000, &out);
    // Sanity: request body carries the conversation id string from the caller.
    assert!(
        body.windows(b"0:1:1000:2000".len())
            .any(|w| w == b"0:1:1000:2000"),
        "message request should carry conversation id"
    );
    (
        AxStatus::OK,
        [(header::CONTENT_TYPE, "application/x-protobuf")],
        reply,
    )
        .into_response()
}

async fn mock_im_read(AxumState(logs): AxumState<Logs>, body: Bytes) -> AxResponse {
    logs.lock().unwrap().read_bodies.push(body.to_vec());
    AxStatus::OK.into_response()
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
            .with_state(logs.clone()),
    )
    .await;
    let imapi = spawn_router(
        Router::new()
            .route("/v1/message/get_message_by_init", ax_post(mock_im_init))
            .route("/v1/message/get_by_conversation", ax_post(mock_im_messages))
            .route("/v3/conversation/mark_read", ax_post(mock_im_read))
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
            "/api/sparks",
            json!({
                "name": "表情好友",
                "douyinId": "2000",
                "tone": "moss",
                "time": "09:15",
                "days": [0, 1, 2, 3, 4, 5, 6],
                "messages": [sticker],
                "enabled": true,
                "conversationId": "0:1:1000:2000",
                "conversationShortId": "9007199254740993",
                "conversationType": 1
            }),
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
async fn real_chat_list_messages_and_read_round_trip() {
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

    // 2) Message history page.
    let (status, _, body) = send(
        &app,
        get_req(
            "/api/douyin/chats/messages?conversationId=0%3A1%3A1000%3A2000&conversationType=1&conversationShortId=9007199254740993&cursor=0&limit=50",
            Some(&cookie),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body={body}");
    let msgs = body["messages"].as_array().unwrap();
    assert_eq!(msgs.len(), 2);
    assert_eq!(msgs[0]["text"], "旧消息");
    assert_eq!(msgs[0]["isMine"], false);
    assert_eq!(msgs[1]["text"], "新消息");
    assert_eq!(msgs[1]["isMine"], true);
    assert_eq!(msgs[1]["index"], "11");
    assert_eq!(msgs[1]["senderUid"], "1000");
    assert_eq!(msgs[1]["time"], 1_700_000_001_000i64);
    assert_eq!(body["nextCursor"], "900");
    assert_eq!(body["hasMore"], true);

    // 3) Mark read goes to /v3/conversation/mark_read with body field 604.
    let (status, _, body) = send(
        &app,
        json_req(
            "POST",
            "/api/douyin/chats/read",
            json!({
                "conversationId": "0:1:1000:2000",
                "conversationType": 1,
                "conversationShortId": "9007199254740993",
                "readIndex": "11"
            }),
            Some(&cookie),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body={body}");
    assert_eq!(body["ok"], true);
    let read_body = {
        let l = logs.lock().unwrap();
        l.read_bodies.last().cloned().expect("mark_read request")
    };
    let top = pb_parse(&read_body).unwrap();
    assert!(matches!(
        top.iter().find(|(f, _)| *f == 1).map(|(_, v)| *v),
        Some(PbVal::Varint(2002))
    ));
    let rbf = pb_parse(match top.iter().find(|(f, _)| *f == 8) {
        Some((_, PbVal::Bytes(b))) => *b,
        _ => panic!("missing body"),
    })
    .unwrap();
    let inner = pb_parse(match rbf.iter().find(|(f, _)| *f == 604) {
        Some((_, PbVal::Bytes(b))) => *b,
        _ => panic!("missing body field 604"),
    })
    .unwrap();
    let get_str = |num: u64| match inner.iter().find(|(f, _)| *f == num) {
        Some((_, PbVal::Bytes(b))) => String::from_utf8_lossy(b).to_string(),
        other => panic!("field {num} = {other:?}"),
    };
    let get_uint = |num: u64| match inner.iter().find(|(f, _)| *f == num) {
        Some((_, PbVal::Varint(v))) => *v,
        other => panic!("field {num} = {other:?}"),
    };
    assert_eq!(get_str(1), "0:1:1000:2000");
    assert_eq!(get_uint(2), 9007199254740993);
    assert_eq!(get_uint(3), 1);
    assert_eq!(get_uint(4), 11);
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

    let (status, _, body) = send(
        &app,
        get_req(
            "/api/douyin/chats/messages?conversationId=8888&conversationType=2&conversationShortId=8888",
            Some(&cookie),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body["error"].as_str().unwrap().contains("请先连接抖音账号"));

    let (status, _, body) = send(
        &app,
        json_req(
            "POST",
            "/api/douyin/chats/read",
            json!({
                "conversationId": "8888",
                "conversationType": 2,
                "conversationShortId": "8888",
                "readIndex": "5"
            }),
            Some(&cookie),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body["error"].as_str().unwrap().contains("请先连接抖音账号"));

    // Validation failures are reported before touching Douyin.
    let (status, _, body) = send(
        &app,
        get_req(
            "/api/douyin/chats/messages?conversationId=8888&conversationType=2",
            Some(&cookie),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body["error"].as_str().unwrap().contains("会话短 ID"));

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
        "days": [1, 2, 3, 4, 5],
        "messages": ["早呀"],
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
        json_req("POST", "/api/sparks", payload.clone(), Some(&cookie)),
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
        json_req("POST", "/api/sparks", duplicate, Some(&cookie)),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(body["error"].as_str().unwrap().contains("已添加"));

    // Invalid conversation metadata is rejected.
    let (status, _, _) = send(
        &app,
        json_req(
            "POST",
            "/api/sparks",
            json!({
                "name": "坏会话",
                "douyinId": "x",
                "tone": "sky",
                "time": "09:15",
                "days": [1],
                "messages": ["hi"],
                "conversationId": "0:1:1000:2000",
                "conversationShortId": "not-a-number",
                "conversationType": 1
            }),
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
            "days": [0, 1, 2, 3, 4, 5, 6],
            "messages": ["晚点聊"],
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
    let (_, _, ws) = send(&app, json_req("GET", "/api/workspace", json!(null), Some(&cookie))).await;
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
            "/api/sparks",
            json!({
                "name": "表情好友",
                "douyinId": "3000",
                "tone": "moss",
                "time": "09:15",
                "days": [1],
                "messages": ["文字", sticker],
                "enabled": true
            }),
            Some(&cookie),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "ws={ws}");
    assert_eq!(ws["schedules"][0]["messages"], json!(["文字", sticker]));
    let schedule_id = ws["schedules"][0]["id"].as_str().unwrap().to_string();

    let (status, _, ws) = send(
        &app,
        json_req(
            "PUT",
            &format!("/api/schedules/{schedule_id}"),
            json!({"time": "10:00", "days": [2], "messages": [sticker], "enabled": true}),
            Some(&cookie),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "ws={ws}");
    assert_eq!(ws["schedules"][0]["messages"], json!([sticker]));

    let (status, _, body) = send(
        &app,
        json_req(
            "PUT",
            &format!("/api/schedules/{schedule_id}"),
            json!({
                "time": "10:00",
                "days": [2],
                "messages": [{
                    "kind": "sticker",
                    "stickerId": "1",
                    "name": "坏链接",
                    "url": "https://evil.example/obj/im-resource/x"
                }],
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

    let (status, _, body) = send(&app, english_req("/api/workspace")).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"], "Please sign in first");

    // Without the header the same error stays in Chinese.
    let (status, _, body) = send(&app, get_req("/api/workspace", None)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"], "请先登录");
}
