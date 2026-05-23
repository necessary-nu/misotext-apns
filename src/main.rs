mod handler;

use std::io::Cursor;
use std::net::SocketAddr;
use std::sync::Arc;

use a2::{Client, ClientConfig, Endpoint};
use anyhow::{Context, Result};
use axum::Router;
use axum::routing::{get, post};
use tracing_subscriber::EnvFilter;

use crate::handler::{AppState, health, push};

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let auth_key = env_required("APNS_AUTH_KEY")?;
    let key_id = env_required("APNS_KEY_ID")?;
    let team_id = env_required("APPLE_TEAM_ID")?;
    let topic = env_required("TOPIC")?;
    let port: u16 = std::env::var("PORT")
        .ok()
        .map(|s| s.parse().context("PORT must be a u16"))
        .transpose()?
        .unwrap_or(3000);

    let production = Arc::new(
        Client::token(
            Cursor::new(auth_key.as_bytes()),
            &key_id,
            &team_id,
            ClientConfig::new(Endpoint::Production),
        )
        .context("building production APNS client")?,
    );
    let sandbox = Arc::new(
        Client::token(
            Cursor::new(auth_key.as_bytes()),
            &key_id,
            &team_id,
            ClientConfig::new(Endpoint::Sandbox),
        )
        .context("building sandbox APNS client")?,
    );

    let state = Arc::new(AppState {
        production,
        sandbox,
        topic,
    });

    let app = Router::new()
        .route("/", get(health))
        .route("/push/{device_token}/{id}", post(push))
        .with_state(state);

    let addr = SocketAddr::from(([0, 0, 0, 0], port));
    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .with_context(|| format!("binding {addr}"))?;
    tracing::info!(%addr, "misotext-apns listening");

    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await
        .context("server error")?;

    Ok(())
}

fn env_required(name: &str) -> Result<String> {
    std::env::var(name).with_context(|| format!("missing required env var {name}"))
}

async fn shutdown_signal() {
    let _ = tokio::signal::ctrl_c().await;
    tracing::info!("shutdown signal received");
}
