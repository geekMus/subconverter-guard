mod admin;
mod app;
mod assets;
mod config;
mod db;
mod guard;
mod ip;
mod models;
mod parser;
mod proxy;

use std::net::SocketAddr;

use tokio::net::TcpListener;

use crate::app::{build_router, AppState};
use crate::config::ServerConfig;

#[tokio::main]
async fn main() {
    let config = ServerConfig::from_env();
    let bind_addr = format!("{}:{}", config.host, config.port);
    let upstream_url = config.upstream_url.clone();
    let auth_enabled = config.admin_auth_required;
    let dev_frontend_url = config.dev_frontend_url.clone();

    let state = AppState::new(config).expect("failed to initialize database and state");
    let _cleanup_handle = state.spawn_cleanup_task();
    let app = build_router(state);

    let listener = TcpListener::bind(&bind_addr)
        .await
        .expect("failed to bind TCP listener");
    let local_addr = listener.local_addr().unwrap();

    println!("[subconverter-guard] listening on http://{local_addr}");
    println!("[subconverter-guard] upstream: {upstream_url}");
    if let Some(dev) = &dev_frontend_url {
        println!(
            "[subconverter-guard] admin UI (dev): {dev}/admin/ (302 redirect from port {})",
            local_addr.port()
        );
    } else {
        println!("[subconverter-guard] admin UI: http://127.0.0.1:{}/admin/", local_addr.port());
    }
    println!(
        "[subconverter-guard] admin auth: {}",
        if auth_enabled {
            "enabled (ADMIN_TOKEN)"
        } else {
            "DISABLED (set ADMIN_TOKEN in production!)"
        }
    );

    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown_signal())
    .await
    .expect("server error");
}

async fn shutdown_signal() {
    let _ = tokio::signal::ctrl_c().await;
    println!("[subconverter-guard] shutting down...");
}
