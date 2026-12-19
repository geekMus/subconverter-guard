mod admin;
mod alert;
mod app;
mod assets;
mod auth;
mod backup;
mod cache;
mod config;
mod db;
mod guard;
mod ip;
mod models;
mod parser;
mod proxy;
mod upstream;

use std::net::SocketAddr;

use tokio::net::TcpListener;
use tokio::sync::watch;

use crate::app::{AppState, build_admin_router, build_public_router};
use crate::config::ServerConfig;

#[tokio::main]
async fn main() {
    let config = ServerConfig::from_env();
    let public_addr = socket_addr(&config.host, config.port);
    let admin_addr = socket_addr(&config.admin_host, config.admin_port);
    let upstream_url = config.upstream_url.clone();
    let dev_frontend_url = config.dev_frontend_url.clone();
    let admin_is_loopback = matches!(
        config.admin_host.as_str(),
        "127.0.0.1" | "localhost" | "::1" | "[::1]"
    );

    let public_listener = bind_listener("public", &public_addr, "HOST/PORT").await;
    let admin_listener = bind_listener("admin", &admin_addr, "ADMIN_HOST/ADMIN_PORT").await;
    let public_local = public_listener.local_addr().unwrap();
    let admin_local = admin_listener.local_addr().unwrap();

    let state = AppState::new(config).expect("failed to initialize database and state");
    let backend_count = state.pool.backends().len();
    let generated_admin_password = state.generated_admin_password();
    let admin_is_dev_default = cfg!(debug_assertions)
        && state.config.admin_password.as_deref() == Some("pw")
        && std::env::var("ADMIN_PASSWORD")
            .map(|v| v.trim().is_empty())
            .unwrap_or(true);
    let _cleanup_handle = state.spawn_cleanup_task();
    let _probe_handle = state.spawn_probe_task();

    let public_app = build_public_router(state.clone());
    let admin_app = build_admin_router(state);

    println!(
        "[subconverter-guard] public gateway listening on http://{public_local} (subconverter endpoints incl. /version + /healthz)"
    );
    println!(
        "[subconverter-guard] upstream: {upstream_url} ({backend_count} backend(s) in pool)"
    );
    if let Some(dev) = &dev_frontend_url {
        println!(
            "[subconverter-guard] admin console (dev redirect): {dev}/admin/ from http://{admin_local}/admin/"
        );
    } else {
        println!("[subconverter-guard] admin console listening on http://{admin_local}/admin/");
    }
    if let Some(generated_password) = &generated_admin_password {
        println!(
            "[subconverter-guard] ADMIN_PASSWORD is not set; generated random admin password: {generated_password}"
        );
        println!(
            "[subconverter-guard] sign in at http://{admin_local}/admin/ and change it in Settings -> Admin password"
        );
    }
    if admin_is_dev_default {
        println!(
            "[subconverter-guard] admin password: development default 'pw' (set ADMIN_PASSWORD to override)"
        );
    } else if admin_is_loopback {
        println!(
            "[subconverter-guard] admin access: password login required; listening on loopback port {}",
            admin_local.port()
        );
    } else {
        println!(
            "[subconverter-guard] admin access: password login required; bound to {} — restrict port {} to trusted networks",
            admin_addr, admin_local.port()
        );
    }

    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    tokio::spawn(async move {
        shutdown_signal().await;
        println!("[subconverter-guard] shutting down...");
        let _ = shutdown_tx.send(true);
    });

    let public_server = axum::serve(
        public_listener,
        public_app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(wait_shutdown(shutdown_rx.clone()));
    let admin_server = axum::serve(
        admin_listener,
        admin_app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(wait_shutdown(shutdown_rx));

    let (public_res, admin_res) = tokio::join!(public_server, admin_server);
    if let Err(err) = public_res {
        eprintln!("[subconverter-guard] public listener error: {err}");
        std::process::exit(1);
    }
    if let Err(err) = admin_res {
        eprintln!("[subconverter-guard] admin listener error: {err}");
        std::process::exit(1);
    }
}

/// Format an IPv4/IPv6 host and port for TcpListener::bind without double-bracketing. */
fn socket_addr(host: &str, port: u16) -> String {
    let host = host.trim();
    if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    }
}

async fn shutdown_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        if let Ok(mut terminate) = signal(SignalKind::terminate()) {
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {},
                _ = terminate.recv() => {},
            }
            return;
        }
    }
    let _ = tokio::signal::ctrl_c().await;
}

fn bind_error(kind: &str, addr: &str, env_hint: &str, err: &dyn std::fmt::Display) -> ! {
    eprintln!("[subconverter-guard] failed to bind {kind} listener on {addr}: {err}");
    eprintln!(
        "[subconverter-guard] check {env_hint} and make sure another process is not using this address"
    );
    std::process::exit(1);
}

async fn bind_listener(kind: &str, addr: &str, env_hint: &str) -> TcpListener {
    match TcpListener::bind(addr).await {
        Ok(listener) => listener,
        Err(err) => bind_error(kind, addr, env_hint, &err),
    }
}

async fn wait_shutdown(mut rx: watch::Receiver<bool>) {
    if *rx.borrow() {
        return;
    }
    while rx.changed().await.is_ok() {
        if *rx.borrow() {
            break;
        }
    }
}
