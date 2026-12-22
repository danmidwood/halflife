use std::sync::Arc;

use anyhow::{Context, Result};
use sqlx::PgPool;
use tokio::net::TcpListener;

mod auth;
mod config;
mod db;
mod error;
mod routes;
mod telemetry;

use config::Config;

/// What every app handler can reach.
#[derive(Clone)]
pub struct AppState {
    pub db: PgPool,
    pub config: Arc<Config>,
    pub oidc: Arc<auth::Oidc>,
}

#[tokio::main]
async fn main() -> Result<()> {
    let metrics = telemetry::init()?;
    if let Err(err) = serve(metrics).await {
        // Logged as well as returned, so a startup failure reaches the JSON
        // log stream and errors_total, not just stderr.
        tracing::error!(error = format!("{err:#}"), "exiting");
        return Err(err);
    }
    Ok(())
}

async fn serve(metrics: metrics_exporter_prometheus::PrometheusHandle) -> Result<()> {
    let config = Arc::new(Config::from_env()?);
    tracing::info!(
        version = env!("CARGO_PKG_VERSION"),
        listen = %config.listen_addr,
        metrics = %config.metrics_addr,
        oidc = ?config.oidc,
        "starting"
    );

    let db = db::connect(&config.database_url).await?;
    let oidc = Arc::new(auth::Oidc::new(&config)?);

    let app = routes::app(AppState { db: db.clone(), config: config.clone(), oidc });
    let internal = routes::internal(routes::InternalState { db, metrics });

    let app_listener = TcpListener::bind(config.listen_addr).await.context("binding LISTEN_ADDR")?;
    let internal_listener = TcpListener::bind(config.metrics_addr).await.context("binding METRICS_ADDR")?;
    tracing::info!("ready");

    tokio::try_join!(
        async { axum::serve(app_listener, app).with_graceful_shutdown(shutdown()).await.context("app server") },
        async {
            axum::serve(internal_listener, internal).with_graceful_shutdown(shutdown()).await.context("metrics server")
        },
    )?;
    tracing::info!("stopped");
    Ok(())
}

/// Resolves on SIGTERM (what `docker stop` sends) or Ctrl-C, so in-flight
/// requests finish before the process exits.
async fn shutdown() {
    let ctrl_c = async {
        tokio::signal::ctrl_c().await.ok();
    };
    let term = async {
        if let Ok(mut signal) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            signal.recv().await;
        }
    };
    tokio::select! { _ = ctrl_c => {}, _ = term => {} }
}
