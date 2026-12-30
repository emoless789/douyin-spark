//! Unified HTTP route table.
//!
//! Every path the backend serves is registered in this file. Handlers live in
//! `app::api` (user-facing API) and `modules::admin` (admin console); this
//! module only wires paths and methods to them.

use axum::Router;
use axum::routing::{delete, get, patch, post, put};

use crate::app::api;
use crate::app::events;
use crate::app::state::AppState;
use crate::modules::admin;

/// All `/api/*` routes: the user-facing API plus the nested admin console.
pub fn api_routes() -> Router<AppState> {
    Router::new()
        .route("/health", get(api::health))
        .route("/auth/register", post(api::register))
        .route("/auth/email-code", post(api::send_email_code))
        .route("/auth/email-change-code", post(api::send_email_change_code))
        .route("/auth/login", post(api::login))
        .route("/auth/logout", post(api::logout))
        .route("/auth/password", post(api::change_password))
        .route("/auth/account", delete(api::delete_account))
        .route("/state", get(api::get_state))
        // Long-lived SSE stream: pushes `state` / `session` events.
        .route("/events", get(events::events_stream))
        .route("/state/profile", patch(api::update_profile))
        .route("/state/prefs", patch(api::update_prefs))
        .route("/sparks/batch", post(api::add_sparks))
        .route("/sparks/batch/delete", post(api::delete_sparks))
        .route("/schedules/batch", put(api::save_schedules))
        .route("/schedules/batch/toggle", post(api::toggle_schedules))
        .route("/schedules/batch/send", post(api::send_now_batch))
        .route("/schedules/{id}", put(api::save_schedule))
        .route("/schedules/{id}/toggle", post(api::toggle_schedule))
        .route("/schedules/{id}/send", post(api::send_now))
        .route("/deliveries/{id}/retry", post(api::retry_delivery))
        .route("/douyin/qr", post(api::douyin_qr_start).delete(api::douyin_qr_cancel))
        .route("/douyin/qr/status", get(api::douyin_qr_status))
        .route("/douyin/qr/image", get(api::douyin_qr_image))
        .route("/douyin/qr/send_code", post(api::douyin_qr_send_code))
        .route("/douyin/qr/validate_code", post(api::douyin_qr_validate_code))
        .route("/douyin/qr/verify/start", post(api::douyin_qr_verify_start))
        .route("/douyin/qr/verify/image", get(api::douyin_qr_verify_image))
        .route("/douyin/password", post(api::douyin_password))
        .route(
            "/douyin/playwright",
            post(api::douyin_playwright_start).delete(api::douyin_playwright_cancel),
        )
        .route("/douyin/playwright/status", get(api::douyin_playwright_status))
        .route("/douyin/sms/send_code", post(api::douyin_sms_send_code))
        .route("/douyin/sms/login", post(api::douyin_sms_login))
        .route("/douyin/sms/login/status", get(api::douyin_sms_login_status))
        .route("/douyin/sms/verify/send_code", post(api::douyin_sms_verify_send_code))
        .route("/douyin/sms/verify/validate_code", post(api::douyin_sms_verify_validate_code))
        .route("/douyin/sms/verify/qr/start", post(api::douyin_sms_verify_qr_start))
        .route("/douyin/sms/verify/qr/image", get(api::douyin_sms_verify_qr_image))
        .route("/douyin/stickers", get(api::douyin_stickers))
        .route("/douyin/chats", get(api::douyin_chats))
        .route("/douyin", delete(api::douyin_disconnect))
        .nest("/admin", admin_routes())
}

/// Admin console routes, mounted under `/api/admin`.
pub fn admin_routes() -> Router<AppState> {
    Router::new()
        .route("/login", post(admin::login))
        .route("/logout", post(admin::logout))
        .route("/me", get(admin::me))
        .route("/overview", get(admin::overview))
        .route("/stats/daily", get(admin::daily_stats))
        .route("/users", get(admin::list_users))
        .route("/users/{id}", get(admin::user_detail))
        .route("/users/{id}/disabled", post(admin::set_disabled))
        .route("/users/{id}/reset-password", post(admin::reset_password))
        .route("/users/{id}/revoke-sessions", post(admin::revoke_sessions))
        .route("/users/{id}/schedules/{sid}/toggle", post(admin::toggle_schedule))
        .route("/schedules", get(admin::list_schedules))
        .route("/deliveries", get(admin::list_deliveries))
        .route("/runtime-settings", get(admin::get_runtime_settings).put(admin::put_runtime_settings))
        .route("/email-settings", get(admin::get_email_settings).put(admin::put_email_settings))
        .route("/email-settings/test", post(admin::test_email))
        .route("/email-logs", get(admin::email_logs))
        .route("/audit", get(admin::audit_log))
}
