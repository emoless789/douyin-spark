use axum::Router;
use axum::body::Body;
use axum::extract::State as AxState;
use axum::http::{HeaderMap, Request, StatusCode, header};
use axum::routing::post;
use douyin_fire_backend::modules::admin::config::AdminCreds;
use douyin_fire_backend::domain::models::DouyinAccount;
use douyin_fire_backend::app::api;
use douyin_fire_backend::middleware::auth::hash_password;
use douyin_fire_backend::config::Config;
use douyin_fire_backend::infrastructure::email::{EmailSettings, PURPOSE_REGISTER, PURPOSE_TEST, SETTINGS_KEY, code_hash};
use douyin_fire_backend::infrastructure::db::Db;
use douyin_fire_backend::app::state::AppState;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use tower::ServiceExt;
use uuid::Uuid;

const ADMIN_USER: &str = "root_admin";
const ADMIN_PASSWORD: &str = "admin-test-pass-123";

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
        device_path: std::env::temp_dir().join(format!("spark-admin-device-{}.json", Uuid::new_v4())),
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

async fn state_with_admin() -> (AppState, Router) {
    let db = Db::connect_isolated(&test_database_url())
        .await
        .expect("connect test database");
    let password_hash = hash_password(ADMIN_PASSWORD.to_string())
        .await
        .expect("hash admin password");
    let state = AppState::new(test_cfg(), db).with_admin(AdminCreds {
        username: ADMIN_USER.to_string(),
        password_hash,
    });
    let app = api::app(state.clone());
    (state, app)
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
    builder.body(Body::from(body.to_string())).unwrap()
}

fn cookie_from(headers: &HeaderMap) -> Option<String> {
    headers
        .get(header::SET_COOKIE)
        .and_then(|v| v.to_str().ok())
        .and_then(|raw| raw.split(';').next())
        .map(str::to_string)
        .filter(|c| !c.ends_with('='))
}

async fn admin_login(app: &Router) -> String {
    let (status, headers, _) = send(
        app,
        json_req(
            "POST",
            "/api/admin/login",
            json!({ "username": ADMIN_USER, "password": ADMIN_PASSWORD }),
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    cookie_from(&headers).expect("admin session cookie")
}

/// Sign-up needs a verified code. This switches the channel on and seeds a
/// known code for the address, so the helper registers without a mail provider.
async fn register_user(state: &AppState, app: &Router, email: &str) -> String {
    let settings = EmailSettings {
        enabled: true,
        ..Default::default()
    };
    state
        .db
        .put_setting(SETTINGS_KEY, &serde_json::to_string(&settings).unwrap())
        .await
        .expect("enable email codes");
    let lower = email.to_lowercase();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_millis() as i64;
    state
        .db
        .save_email_code(&lower, PURPOSE_REGISTER, &code_hash(&lower, "123456"), now, now + 600_000)
        .await
        .expect("seed code");
    let (status, headers, _) = send(
        app,
        json_req(
            "POST",
            "/api/auth/register",
            json!({ "name": "测试用户", "email": email, "password": "secret123", "code": "123456" }),
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    cookie_from(&headers).expect("user session cookie")
}

async fn user_id_by_search(app: &Router, admin: &str, q: &str) -> String {
    let (status, _, list) = send(app, get_req(&format!("/api/admin/users?q={q}"), Some(admin))).await;
    assert_eq!(status, StatusCode::OK);
    list["items"][0]["id"].as_str().expect("user id").to_string()
}

#[tokio::test]
async fn admin_console_is_gated_and_separate_from_users() {
    let (state, app) = state_with_admin().await;

    let (status, _, _) = send(&app, get_req("/api/admin/me", None)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, _, _) = send(
        &app,
        json_req(
            "POST",
            "/api/admin/login",
            json!({ "username": ADMIN_USER, "password": "wrong-password" }),
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let admin = admin_login(&app).await;
    let (status, _, body) = send(&app, get_req("/api/admin/me", Some(&admin))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["username"], ADMIN_USER);

    let user = register_user(&state, &app, "gate@example.com").await;
    let (status, _, _) = send(&app, get_req("/api/admin/overview", Some(&user))).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "a user session must not reach the admin API");
    let (status, _, _) = send(&app, get_req("/api/admin/overview", Some(&admin))).await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn sends_are_mirrored_and_counted_for_the_console() {
    let (state, app) = state_with_admin().await;
    let user = register_user(&state, &app, "sender@example.com").await;
    // Friends are bound to a real Douyin conversation, so the account needs a
    // connection record. It has no session, so sends cannot succeed.
    let user_id = state
        .db
        .find_user_by_email("sender@example.com")
        .await
        .unwrap()
        .expect("registered user")
        .id;
    state
        .db
        .attach_real_account(
            &user_id,
            DouyinAccount {
                nickname: "统计号".to_string(),
                douyin_id: "dy_stat_acct".to_string(),
                method: "qr".to_string(),
                connected_at: 0,
                avatar: None,
            },
        )
        .await
        .unwrap();

    // A friend and a plan. With no Douyin session the send cannot succeed, so
    // it is recorded as a failure; the console must count it as one.
    let (status, _, ws) = send(
        &app,
        json_req(
            "POST",
            "/api/sparks/batch",
            json!({
                "sparks": [{
                    "name": "小明",
                    "douyinId": "dy_stat_01",
                    "tone": "sky",
                    "time": "09:00",
                    "message": "早上好",
                    "enabled": true
                }]
            }),
            Some(&user),
        ),
    )
    .await;
    assert!(status.is_success(), "add spark failed: {status} body={ws}");
    let schedule_id = ws["schedules"][0]["id"].as_str().expect("schedule id").to_string();

    let (status, _, _) = send(
        &app,
        json_req("POST", &format!("/api/schedules/{schedule_id}/send"), json!({}), Some(&user)),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let admin = admin_login(&app).await;
    let (status, _, overview) = send(&app, get_req("/api/admin/overview", Some(&admin))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(overview["today"]["sends"], 1);
    assert_eq!(overview["today"]["sent"], 0);
    assert_eq!(overview["today"]["failed"], 1);
    assert_eq!(overview["today"]["successRate"].as_f64(), Some(0.0));
    assert_eq!(overview["sparks"], 1);
    assert_eq!(overview["schedules"]["total"], 1);
    assert_eq!(overview["schedules"]["enabled"], 1);
    assert_eq!(overview["users"]["registeredToday"], 1);
    assert_eq!(overview["users"]["douyinConnected"], 1);

    let (status, _, list) = send(&app, get_req("/api/admin/users?q=sender", Some(&admin))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(list["total"], 1);
    let row = &list["items"][0];
    assert_eq!(row["douyin"]["nickname"], "统计号");
    assert_eq!(row["hasCookies"], false);
    assert_eq!(row["today"]["failed"], 1);
    assert_eq!(row["sparkCount"], 1);
    assert_eq!(row["allTime"]["sends"], 1);
    assert_eq!(row["allTime"]["failed"], 1);
    assert!(row["activeSessions"].as_i64().unwrap_or_default() >= 1);
    assert!(row["lastDeliveryAt"].as_i64().is_some());

    // Every schedule across all users, with owner, friend and delivery stats.
    let (status, _, schedules) = send(&app, get_req("/api/admin/schedules", Some(&admin))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(schedules["total"], 1);
    let schedule = &schedules["items"][0];
    assert_eq!(schedule["userEmail"], "sender@example.com");
    assert_eq!(schedule["userName"], "测试用户");
    assert_eq!(schedule["sparkName"], "小明");
    assert_eq!(schedule["time"], "09:00");
    assert_eq!(schedule["message"], "早上好");
    assert_eq!(schedule["messagePreview"], "早上好");
    assert_eq!(schedule["enabled"], true);
    assert_eq!(schedule["delivery"]["total"], 1);
    assert_eq!(schedule["delivery"]["failed"], 1);
    assert_eq!(schedule["delivery"]["lastStatus"], "failed");
    let (status, _, paused) = send(&app, get_req("/api/admin/schedules?enabled=paused", Some(&admin))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(paused["total"], 0);
    let (status, _, by_friend) = send(
        &app,
        get_req("/api/admin/schedules?q=%E5%B0%8F%E6%98%8E", Some(&admin)),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(by_friend["total"], 1, "search matches the friend name");

    // Every delivery across all users, with full details and filters.
    let (status, _, deliveries) = send(&app, get_req("/api/admin/deliveries", Some(&admin))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(deliveries["total"], 1);
    let delivery = &deliveries["items"][0];
    assert_eq!(delivery["userName"], "测试用户");
    assert_eq!(delivery["userEmail"], "sender@example.com");
    assert_eq!(delivery["sparkName"], "小明");
    assert_eq!(delivery["message"], "早上好");
    assert_eq!(delivery["status"], "failed");
    assert_eq!(delivery["scheduleId"], schedule_id.as_str());
    assert!(delivery["error"].as_str().is_some(), "failed send keeps its error");
    let (status, _, failed_only) =
        send(&app, get_req("/api/admin/deliveries?status=failed", Some(&admin))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(failed_only["total"], 1);
    let (status, _, sent_only) = send(&app, get_req("/api/admin/deliveries?status=sent", Some(&admin))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(sent_only["total"], 0);
    let (status, _, by_message) = send(
        &app,
        get_req("/api/admin/deliveries?q=%E6%97%A9%E4%B8%8A", Some(&admin)),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(by_message["total"], 1, "search matches the message text");

    let id = row["id"].as_str().unwrap().to_string();
    let (status, _, detail) = send(&app, get_req(&format!("/api/admin/users/{id}"), Some(&admin))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(detail["deliveries"].as_array().map(Vec::len), Some(1));
    assert_eq!(detail["deliveriesTotal"], 1);
    assert_eq!(detail["stats"]["today"]["failed"], 1);
    assert_eq!(detail["stats"]["allTime"]["sends"], 1);
    assert!(
        detail["sessions"].as_array().is_some_and(|s| !s.is_empty()),
        "login sessions are listed without tokens"
    );
    assert!(detail["sessions"][0].get("token").is_none());
    assert!(detail.get("cookies").is_none(), "cookies must never be exposed");

    let (status, _, daily) = send(&app, get_req("/api/admin/stats/daily?days=7", Some(&admin))).await;
    assert_eq!(status, StatusCode::OK);
    let series = daily["series"].as_array().unwrap();
    assert_eq!(series.len(), 7);
    assert_eq!(series.last().unwrap()["failed"], 1);
    assert_eq!(series.last().unwrap()["sent"], 0);
}

#[tokio::test]
async fn disabling_and_resetting_a_user_is_enforced_and_audited() {
    let (state, app) = state_with_admin().await;
    let user_cookie = register_user(&state, &app, "frozen@example.com").await;
    let admin = admin_login(&app).await;
    let id = user_id_by_search(&app, &admin, "frozen").await;

    let (status, _, _) = send(
        &app,
        json_req("POST", &format!("/api/admin/users/{id}/disabled"), json!({ "disabled": true }), Some(&admin)),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, _, _) = send(&app, get_req("/api/state", Some(&user_cookie))).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "disabling revokes existing sessions");
    let (status, _, _) = send(
        &app,
        json_req("POST", "/api/auth/login", json!({ "email": "frozen@example.com", "password": "secret123" }), None),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let (status, _, _) = send(
        &app,
        json_req("POST", &format!("/api/admin/users/{id}/disabled"), json!({ "disabled": false }), Some(&admin)),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _, _) = send(
        &app,
        json_req("POST", "/api/auth/login", json!({ "email": "frozen@example.com", "password": "secret123" }), None),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, _, reset) = send(
        &app,
        json_req("POST", &format!("/api/admin/users/{id}/reset-password"), json!({}), Some(&admin)),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let temp = reset["tempPassword"].as_str().expect("temp password").to_string();
    assert_eq!(temp.len(), 12);

    let (status, _, _) = send(
        &app,
        json_req("POST", "/api/auth/login", json!({ "email": "frozen@example.com", "password": "secret123" }), None),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "old password no longer works");
    let (status, _, _) = send(
        &app,
        json_req("POST", "/api/auth/login", json!({ "email": "frozen@example.com", "password": temp }), None),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, _, audit) = send(&app, get_req("/api/admin/audit", Some(&admin))).await;
    assert_eq!(status, StatusCode::OK);
    let actions: Vec<&str> = audit["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|row| row["action"].as_str())
        .collect();
    assert!(actions.contains(&"user.disable"));
    assert!(actions.contains(&"user.enable"));
    assert!(actions.contains(&"user.reset_password"));
}

#[derive(Clone, Default)]
struct MockSent(Arc<Mutex<Vec<(Value, Option<String>)>>>);

async fn mock_mail_send(AxState(sent): AxState<MockSent>, headers: HeaderMap, body: String) -> StatusCode {
    let auth = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let parsed: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
    sent.0.lock().unwrap().push((parsed, auth));
    StatusCode::OK
}

async fn spawn_mail_provider() -> (String, MockSent) {
    let sent = MockSent::default();
    let router = Router::new()
        .route("/send", post(mock_mail_send))
        .with_state(sent.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    (format!("http://{addr}/send"), sent)
}

#[tokio::test]
async fn email_code_gates_registration_through_the_configured_provider() {
    let (mock_url, sent) = spawn_mail_provider().await;
    let (_state, app) = state_with_admin().await;
    let admin = admin_login(&app).await;

    let (status, _, _) = send(
        &app,
        json_req("POST", "/api/auth/email-code", json!({ "email": "new@example.com" }), None),
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "codes are off until configured");

    let settings = json!({
        "enabled": true,
        "provider": "http",
        "codeTtlMinutes": 10,
        "subject": "验证码",
        "http": {
            "method": "POST",
            "url": mock_url,
            "headers": { "Content-Type": "application/json", "Authorization": "secret-token" },
            "body": "{\"to\":\"{{to}}\",\"code\":\"{{code}}\"}"
        },
        "smtp": { "host": "", "port": 465, "tls": "tls", "username": "", "password": "", "from": "" }
    });
    let (status, _, saved) = send(
        &app,
        json_req("PUT", "/api/admin/email-settings", settings.clone(), Some(&admin)),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(saved["http"]["headers"]["Authorization"], "••••••••", "secrets are masked");

    let register_body = |code: Option<&str>| {
        let mut body = json!({ "name": "新用户", "email": "new@example.com", "password": "secret123" });
        if let Some(code) = code {
            body["code"] = json!(code);
        }
        json_req("POST", "/api/auth/register", body, None)
    };
    let (status, _, _) = send(&app, register_body(None)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "registration needs a code");

    let (status, _, _) = send(
        &app,
        json_req("POST", "/api/auth/email-code", json!({ "email": "new@example.com" }), None),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _, _) = send(
        &app,
        json_req("POST", "/api/auth/email-code", json!({ "email": "new@example.com" }), None),
    )
    .await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "one code per address per minute");

    let (code, auth) = {
        let log = sent.0.lock().unwrap();
        let (body, auth) = log.last().expect("provider received the code");
        (body["code"].as_str().unwrap().to_string(), auth.clone())
    };
    assert_eq!(code.len(), 6);
    assert_eq!(auth.as_deref(), Some("secret-token"), "stored secret was restored, not the mask");

    let wrong = if code == "000000" { "111111" } else { "000000" };
    let (status, _, body) = send(&app, register_body(Some(wrong))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], "验证码不正确");

    let (status, _, _) = send(&app, register_body(Some(&code))).await;
    assert_eq!(status, StatusCode::CREATED);

    let (status, _, _) = send(
        &app,
        json_req("POST", "/api/auth/email-code", json!({ "email": "other@example.com" }), None),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _, _) = send(
        &app,
        json_req(
            "POST",
            "/api/auth/register",
            json!({ "name": "另一个", "email": "other@example.com", "password": "secret123", "code": code }),
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "a code is bound to its own address");

    let (status, _, _) = send(
        &app,
        json_req("POST", "/api/admin/email-settings/test", json!({ "to": "ops@example.com" }), Some(&admin)),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let last_to = sent.0.lock().unwrap().last().unwrap().0["to"].clone();
    assert_eq!(last_to, "ops@example.com");

    // Every attempt lands in the send log, newest first, without the code.
    let (status, _, logs) = send(&app, get_req("/api/admin/email-logs", Some(&admin))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(logs["total"], 3, "two registration codes and one test send");
    let newest = &logs["items"][0];
    assert_eq!(newest["purpose"], PURPOSE_TEST);
    assert_eq!(newest["recipient"], "ops@example.com");
    assert_eq!(newest["status"], "sent");
    assert!(newest["error"].is_null());
    let older = &logs["items"][1];
    assert_eq!(older["purpose"], PURPOSE_REGISTER);
    assert_eq!(older["recipient"], "other@example.com");
    assert_eq!(older["provider"], "http");
    let (status, _, failed) = send(&app, get_req("/api/admin/email-logs?status=failed", Some(&admin))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(failed["total"], 0);

    // Switching sending off closes sign-up, since every account must verify.
    let mut off = settings.clone();
    off["enabled"] = json!(false);
    let (status, _, _) = send(
        &app,
        json_req("PUT", "/api/admin/email-settings", off, Some(&admin)),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _, _) = send(&app, register_body(Some("000000"))).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "no sending, no sign-up");
}

#[tokio::test]
async fn changing_email_requires_a_code_sent_to_the_new_address() {
    let (mock_url, sent) = spawn_mail_provider().await;
    let (state, app) = state_with_admin().await;
    let admin = admin_login(&app).await;
    let user = register_user(&state, &app, "old@example.com").await;
    let _taken = register_user(&state, &app, "taken@example.com").await;

    let settings = json!({
        "enabled": true,
        "provider": "http",
        "codeTtlMinutes": 10,
        "subject": "验证码",
        "http": {
            "method": "POST",
            "url": mock_url,
            "headers": { "Content-Type": "application/json" },
            "body": "{\"to\":\"{{to}}\",\"code\":\"{{code}}\"}"
        },
        "smtp": { "host": "", "port": 465, "tls": "tls", "username": "", "password": "", "from": "" }
    });
    let (status, _, _) = send(
        &app,
        json_req("PUT", "/api/admin/email-settings", settings, Some(&admin)),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let request_code = |email: &str, cookie: &str| {
        json_req(
            "POST",
            "/api/auth/email-change-code",
            json!({ "email": email }),
            Some(cookie),
        )
    };
    let (status, _, _) = send(&app, request_code("old@example.com", &user)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "the current address is not a change");
    let (status, _, _) = send(&app, request_code("taken@example.com", &user)).await;
    assert_eq!(status, StatusCode::CONFLICT, "another account owns that address");

    let change_to = |email: &str, code: Option<&str>| {
        let mut body = json!({ "name": "测试用户", "email": email });
        if let Some(code) = code {
            body["code"] = json!(code);
        }
        json_req("PATCH", "/api/state/profile", body, Some(&user))
    };
    let (status, _, _) = send(&app, change_to("new@example.com", None)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "an email change needs a code");

    let (status, _, body) = send(&app, request_code("new@example.com", &user)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["expiresInSeconds"], 600);
    let (status, _, _) = send(&app, request_code("new@example.com", &user)).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "one code per address per minute");
    let code = {
        let log = sent.0.lock().unwrap();
        let (body, _) = log.last().expect("provider received the code");
        assert_eq!(body["to"], "new@example.com");
        body["code"].as_str().unwrap().to_string()
    };

    let wrong = if code == "000000" { "111111" } else { "000000" };
    let (status, _, body) = send(&app, change_to("new@example.com", Some(wrong))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], "验证码不正确");

    let (status, _, ws) = send(&app, change_to("new@example.com", Some(&code))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(ws["user"]["email"], "new@example.com");

    // The new address is the login now.
    let (status, _, _) = send(
        &app,
        json_req("POST", "/api/auth/login", json!({ "email": "new@example.com", "password": "secret123" }), None),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // The change request lands in the admin send log under its own purpose.
    let (_, _, logs) = send(&app, get_req("/api/admin/email-logs", Some(&admin))).await;
    let newest = &logs["items"][0];
    assert_eq!(newest["purpose"], "email_change");
    assert_eq!(newest["recipient"], "new@example.com");
    assert_eq!(newest["status"], "sent");
}

#[tokio::test]
async fn failed_sends_are_logged_with_the_provider_error() {
    let (_state, app) = state_with_admin().await;
    let admin = admin_login(&app).await;

    // Nothing listens on port 9, so every send fails at the transport layer.
    let settings = json!({
        "enabled": true,
        "provider": "http",
        "codeTtlMinutes": 10,
        "subject": "验证码",
        "http": {
            "method": "POST",
            "url": "http://127.0.0.1:9/send",
            "headers": { "Content-Type": "application/json" },
            "body": "{\"to\":\"{{to}}\",\"code\":\"{{code}}\"}"
        },
        "smtp": { "host": "", "port": 465, "tls": "tls", "username": "", "password": "", "from": "" }
    });
    let (status, _, _) = send(
        &app,
        json_req("PUT", "/api/admin/email-settings", settings, Some(&admin)),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, _, _) = send(
        &app,
        json_req("POST", "/api/admin/email-settings/test", json!({ "to": "down@example.com" }), Some(&admin)),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_GATEWAY);

    let (status, _, failed) = send(&app, get_req("/api/admin/email-logs?status=failed", Some(&admin))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(failed["total"], 1);
    let row = &failed["items"][0];
    assert_eq!(row["status"], "failed");
    assert_eq!(row["purpose"], PURPOSE_TEST);
    assert_eq!(row["recipient"], "down@example.com");
    assert!(row["error"].as_str().unwrap_or_default().contains("请求邮件接口失败"));

    let (status, _, sent_only) = send(&app, get_req("/api/admin/email-logs?status=sent", Some(&admin))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(sent_only["total"], 0);
    let (_, _, everything) = send(&app, get_req("/api/admin/email-logs", Some(&admin))).await;
    assert_eq!(everything["total"], 1);
}

#[tokio::test]
async fn runtime_settings_are_admin_only_validated_and_persisted() {
    let (state, app) = state_with_admin().await;

    let (status, _, _) = send(&app, get_req("/api/admin/runtime-settings", None)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let admin = admin_login(&app).await;
    let (status, _, defaults) = send(&app, get_req("/api/admin/runtime-settings", Some(&admin))).await;
    assert_eq!(status, StatusCode::OK);
    // Scheduler values are seeded from config.yml (off in tests); the rest
    // use the built-in defaults.
    assert_eq!(defaults["schedulerEnabled"], false);
    assert_eq!(defaults["schedulerIntervalSecs"], 15);
    assert_eq!(defaults["chatSyncIntervalSecs"], 600);
    assert_eq!(defaults["chatSyncLimit"], 300);
    assert_eq!(defaults["sseHeartbeatSecs"], 15);
    assert_eq!(defaults["sseSessionCheckSecs"], 30);
    assert_eq!(defaults["fallbackPollSecs"], 60);
    assert_eq!(
        defaults["loginMethods"],
        json!({ "qr": true, "password": true, "sms": true, "playwright": true })
    );
    assert_eq!(defaults["playwrightExecutable"], "");
    assert_eq!(defaults["playwrightHeadless"], false);
    assert_eq!(defaults["playwrightTimeoutMinutes"], 10);

    let updated = json!({
        "schedulerEnabled": true,
        "schedulerIntervalSecs": 5,
        "chatSyncIntervalSecs": 120,
        "chatSyncLimit": 50,
        "sseHeartbeatSecs": 10,
        "sseSessionCheckSecs": 20,
        "fallbackPollSecs": 30,
        "loginMethods": { "qr": true, "password": false, "sms": true, "playwright": true },
        "playwrightExecutable": "/usr/bin/chromium",
        "playwrightHeadless": true,
        "playwrightTimeoutMinutes": 5
    });
    let (status, _, saved) = send(
        &app,
        json_req("PUT", "/api/admin/runtime-settings", updated.clone(), Some(&admin)),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(saved, updated);

    let (status, _, reread) = send(&app, get_req("/api/admin/runtime-settings", Some(&admin))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(reread, updated);

    // The state snapshot hands the fallback poll interval to the browser.
    let user_cookie = register_user(&state, &app, "runtime-settings@example.com").await;
    let (status, _, snapshot) = send(&app, get_req("/api/state", Some(&user_cookie))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(snapshot["fallbackPollSecs"], 30);

    // Out-of-range values are rejected and leave the saved settings intact.
    for (field, value) in [("schedulerIntervalSecs", 0), ("chatSyncLimit", 5000), ("sseHeartbeatSecs", 1)] {
        let mut bad = updated.clone();
        bad[field] = json!(value);
        let (status, _, _) = send(
            &app,
            json_req("PUT", "/api/admin/runtime-settings", bad, Some(&admin)),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{field}={value} must be rejected");
    }
    // A browser sign-in timeout out of range and a configuration with no
    // sign-in method left are rejected as well.
    let mut bad_timeout = updated.clone();
    bad_timeout["playwrightTimeoutMinutes"] = json!(0);
    let (status, _, _) = send(
        &app,
        json_req("PUT", "/api/admin/runtime-settings", bad_timeout, Some(&admin)),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let mut no_methods = updated.clone();
    no_methods["loginMethods"] =
        json!({ "qr": false, "password": false, "sms": false, "playwright": false });
    let (status, _, _) = send(
        &app,
        json_req("PUT", "/api/admin/runtime-settings", no_methods, Some(&admin)),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, _, unchanged) = send(&app, get_req("/api/admin/runtime-settings", Some(&admin))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(unchanged, updated);

    let (status, _, audit) = send(&app, get_req("/api/admin/audit", Some(&admin))).await;
    assert_eq!(status, StatusCode::OK);
    let actions: Vec<&str> = audit["items"]
        .as_array()
        .expect("audit items")
        .iter()
        .filter_map(|item| item["action"].as_str())
        .collect();
    assert!(actions.contains(&"settings.update"), "audit actions: {actions:?}");
}
