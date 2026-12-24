//! Startup self-checks. The backend refuses to start unless everything it
//! cannot run without is in order. Every check runs and every failure is
//! logged before startup aborts, so one run lists all problems at once.

use crate::config::Config;
use crate::infrastructure::db::Db;
use crate::modules::admin::config::{self as admin_config, AdminCreds};
use crate::modules::douyin::signer::Signer;
use anyhow::{Context, Result, bail};
use std::path::Path;
use tokio::net::TcpListener;

/// Everything `main` needs once all checks have passed. The listener is bound
/// during preflight so the port stays reserved until the server starts.
pub struct Ready {
    pub db: Db,
    pub admin: AdminCreds,
    pub listener: TcpListener,
}

pub async fn run(cfg: &Config) -> Result<Ready> {
    warn_config(cfg);
    let mut failures = Vec::new();

    // 1. PostgreSQL: connect first, then create or migrate the schema.
    let pool = check(
        "database connection",
        Db::open_pool(&cfg.database_url).await,
        &mut failures,
    );
    let db = match pool {
        Some(pool) => check("database schema", Db::from_pool(pool).await, &mut failures),
        None => None,
    };

    // 2. Signature sidecar: reachable, then accepts our token. The token
    //    check is skipped when the sidecar is down, since it would only repeat
    //    the same failure.
    let health = check("signer", signer(cfg).health().await, &mut failures);
    if health.is_some() {
        check("signer token", signer(cfg).verify_token().await, &mut failures);
    }

    // 3. Storage for the Douyin device identity.
    check(
        "device storage",
        check_writable_dir(&cfg.device_path),
        &mut failures,
    );

    // 4. Admin console credentials (generated and saved on first run).
    let admin = check(
        "admin config",
        admin_config::bootstrap(&admin_config::config_path()).await,
        &mut failures,
    );

    // 5. Listen address. Bound here, so a port already in use fails now.
    let listener = check(
        "listen address",
        bind_listener(&cfg.bind_addr).await,
        &mut failures,
    );

    if !failures.is_empty() {
        for failure in &failures {
            tracing::error!("preflight failed: {failure}");
        }
        bail!(
            "startup preflight failed ({} check(s)); backend not started",
            failures.len()
        );
    }

    let (Some(db), Some(admin), Some(listener)) = (db, admin, listener) else {
        bail!("preflight finished without a result for every check");
    };
    tracing::info!("preflight passed");
    Ok(Ready { db, admin, listener })
}

/// Records a passing or failing check. Failures are collected rather than
/// returned so that the remaining checks still run.
fn check<T>(name: &str, result: Result<T>, failures: &mut Vec<String>) -> Option<T> {
    match result {
        Ok(value) => {
            tracing::info!("preflight: {name} ok");
            Some(value)
        }
        Err(err) => {
            failures.push(format!("{name}: {err:#}"));
            None
        }
    }
}

fn signer(cfg: &Config) -> Signer {
    Signer::new(&cfg.signer_url, cfg.signer_token.clone())
}

async fn bind_listener(addr: &str) -> Result<TcpListener> {
    TcpListener::bind(addr)
        .await
        .with_context(|| format!("cannot bind {addr} (is another process using this port?)"))
}

/// Confirms the directory that holds `path` exists (or can be created) and is
/// writable, by writing and removing a probe file.
fn check_writable_dir(path: &Path) -> Result<()> {
    let dir = match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };
    std::fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
    let probe = dir.join(format!(".preflight-{}", std::process::id()));
    std::fs::write(&probe, b"ok")
        .with_context(|| format!("cannot write to {}", dir.display()))?;
    std::fs::remove_file(&probe).with_context(|| format!("cannot remove {}", probe.display()))?;
    Ok(())
}

/// Logs settings that are fine for development but risky in production.
/// These never stop startup.
fn warn_config(cfg: &Config) {
    if !cfg.cookie_secure {
        tracing::warn!("server.cookie_secure is false: session cookies are not marked Secure; enable it when serving over HTTPS");
    }
    if cfg.signer_token.is_none() {
        tracing::warn!("signer.token is empty: the signature sidecar accepts unauthenticated requests");
    }
    if cfg.database_url.contains("postgres:postgres@") {
        tracing::warn!("database.url uses the default postgres:postgres credentials");
    }
}
