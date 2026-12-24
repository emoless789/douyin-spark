use douyin_fire_backend::{
    app::{api, scheduler, state::AppState},
    config::{self, Config},
    infrastructure::{db::Db, logging},
    modules::admin::config as admin_config,
};
use std::net::SocketAddr;
use tokio::net::TcpListener;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let file = config::load_file()?;
    logging::init(&file.log)?;

    let cfg = Config::from_file(&file)?;
    let db = Db::connect(&cfg.database_url).await?;
    tracing::info!(
        database = "postgresql",
        signer = %cfg.signer_url,
        "starting douyin-fire backend"
    );
    let admin_path = admin_config::config_path();
    let admin = admin_config::bootstrap(&admin_path).await?;
    tracing::info!(config = %admin_path.display(), "admin console credentials loaded");
    let state = AppState::new(cfg.clone(), db).with_admin(admin);

    if cfg.scheduler_enabled {
        let scheduler_state = state.clone();
        tokio::spawn(async move {
            scheduler::run_loop(scheduler_state).await;
        });
    }

    let app = api::app(state);
    let listener = TcpListener::bind(&cfg.bind_addr).await?;
    tracing::info!("listening on http://{}", listener.local_addr()?);
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown_signal())
    .await?;
    Ok(())
}

async fn shutdown_signal() {
    let _ = tokio::signal::ctrl_c().await;
}
