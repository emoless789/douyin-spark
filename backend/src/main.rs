use douyin_fire_backend::{
    app::{api, preflight, scheduler, state::AppState},
    config::{self, Config},
    infrastructure::logging,
};
use std::net::SocketAddr;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let file = config::load_file()?;
    logging::init(&file.log)?;

    let cfg = Config::from_file(&file)?;
    // Refuses to start unless every dependency and setting passes its check.
    let ready = preflight::run(&cfg).await?;
    tracing::info!(
        database = "postgresql",
        signer = %cfg.signer_url,
        "starting douyin-fire backend"
    );
    let state = AppState::new(cfg.clone(), ready.db).with_admin(ready.admin);

    // The loop is always started; whether it actually fires is a runtime
    // setting editable in the admin console (`config.yml` only seeds it).
    let scheduler_state = state.clone();
    tokio::spawn(async move {
        scheduler::run_loop(scheduler_state).await;
    });

    let app = api::app(state.clone());
    let listener = ready.listener;
    tracing::info!("listening on http://{}", listener.local_addr()?);
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown_signal())
    .await?;
    // Stop the Playwright login worker only if this backend spawned it. A
    // worker that was already running before startup is left alone.
    state.douyin.shutdown_playwright_worker();
    Ok(())
}

async fn shutdown_signal() {
    let _ = tokio::signal::ctrl_c().await;
}
