mod admin;
mod aggregation;
mod alert;
mod app;
mod assets;
mod auth;
mod backend_adapter;
mod builtin_rules;
mod cache;
mod config;
mod converters;
mod db;
mod geo;
mod guard;
#[cfg(test)]
mod fuzz_tests;
mod i18n;
mod ip;
mod models;
mod naming;
mod net_guard;
mod net_proxy;
mod node_geo;
mod node_mask;
mod nodes;
mod parser;
mod proxy;
mod region_groups;
mod region_policy;
mod regions;
mod rule_center;
mod secure_store;
mod short_links;
mod star_gate;
mod upstream;
mod version_check;

const SET_ADMIN_PASSWORD_COMMAND: &str = "set-admin-password";

use std::io::Read;
use std::net::SocketAddr;
use std::path::Path;

use tokio::net::TcpListener;
use tokio::sync::watch;

use crate::app::{AppState, build_admin_router, build_public_router};
use crate::auth::hash_secret;
use crate::config::ServerConfig;
use crate::db::GuardDatabase;

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some(SET_ADMIN_PASSWORD_COMMAND) {
        std::process::exit(run_set_admin_password(&args[1..]));
    }
    if let Some(arg) = args.first() {
        eprintln!("[subgate] unknown argument: {arg}");
        eprintln!(
            "[subgate] usage: subgate [{} [<new-password>]]",
            SET_ADMIN_PASSWORD_COMMAND
        );
        std::process::exit(2);
    }
    let config = ServerConfig::from_env();
    let public_addr = socket_addr(&config.host, config.port);
    let admin_addr = socket_addr(&config.admin_host, config.admin_port);
    let dev_frontend_url = config.dev_frontend_url.clone();
    let dev_public_url = config.dev_public_url.clone();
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
    let using_default_admin_password = state.using_default_admin_password();
    let admin_is_dev_default = cfg!(debug_assertions)
        && state.config.admin_password.as_deref() == Some("pw")
        && std::env::var("ADMIN_PASSWORD")
            .map(|v| v.trim().is_empty())
            .unwrap_or(true);
    let _cleanup_handle = state.spawn_cleanup_task();
    let _probe_handle = state.spawn_probe_task();
    let _converter_handle = state.spawn_converter_task();
    let _aggregation_handle = crate::aggregation::spawn_refresh_task(state.clone());

    let public_app = build_public_router(state.clone());
    let admin_app = build_admin_router(state);

    println!(
        "[subgate] public gateway listening on http://{public_local} (subconverter endpoints incl. /version + /healthz)"
    );
    if let Some(dev) = &dev_public_url {
        println!(
            "[subgate] public page (dev proxy): {dev}/ui/ from http://{public_local}/"
        );
    }
    println!("[subgate] backend pool: {backend_count} backend(s) configured");
    if let Some(dev) = &dev_frontend_url {
        println!(
            "[subgate] admin console (dev redirect): {dev}/admin/ from http://{admin_local}/admin/"
        );
    } else {
        println!("[subgate] admin console listening on http://{admin_local}/admin/");
    }
    if using_default_admin_password {
        println!(
            "[subgate] default admin password is still in use; set ADMIN_PASSWORD or change it after signing in"
        );
        println!(
            "[subgate] sign in at http://{admin_local}/admin/ and change it in System -> Admin password"
        );
    }
    if admin_is_dev_default {
        println!(
            "[subgate] admin password: development default 'pw' (set ADMIN_PASSWORD to override)"
        );
    } else if admin_is_loopback {
        println!(
            "[subgate] admin access: password login required; listening on loopback port {}",
            admin_local.port()
        );
    } else {
        println!(
            "[subgate] admin access: password login required; bound to {} — restrict port {} to trusted networks",
            admin_addr, admin_local.port()
        );
    }

    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    tokio::spawn(async move {
        shutdown_signal().await;
        println!("[subgate] shutting down...");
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
        eprintln!("[subgate] public listener error: {err}");
        std::process::exit(1);
    }
    if let Err(err) = admin_res {
        eprintln!("[subgate] admin listener error: {err}");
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

fn run_set_admin_password(args: &[String]) -> i32 {
    if args.len() > 1 {
        eprintln!(
            "[subgate] usage: subgate {} [<new-password>]",
            SET_ADMIN_PASSWORD_COMMAND
        );
        eprintln!("[subgate] omit the argument to read the new password from stdin");
        return 2;
    }
    let raw = if let Some(arg) = args.first() {
        arg.clone()
    } else {
        let mut buffer = String::new();
        if let Err(err) = std::io::stdin().read_to_string(&mut buffer) {
            eprintln!("[subgate] failed to read new admin password from stdin: {err}");
            return 1;
        }
        buffer
    };
    let config = ServerConfig::from_env();
    match update_admin_password_in_db(&config.db_path, &raw) {
        Ok(()) => {
            println!(
                "[subgate] admin password updated in {}",
                config.db_path
            );
            println!(
                "[subgate] restart the subgate process/container to apply the new password and revoke active sessions"
            );
            0
        }
        Err(err) => {
            eprintln!("[subgate] {err}");
            1
        }
    }
}

fn update_admin_password_in_db(db_path: &str, raw_password: &str) -> Result<(), String> {
    let new_password = raw_password
        .trim_start_matches('\u{feff}')
        .trim();
    let length = new_password.chars().count();
    if !(8..=128).contains(&length) {
        return Err("new admin password must be 8-128 characters".into());
    }
    if db_path != ":memory:" && !Path::new(db_path).exists() {
        return Err(format!(
            "database not found: {db_path} (check DB_PATH / DATA_DIR)"
        ));
    }
    let db = GuardDatabase::open(db_path)
        .map_err(|err| format!("failed to open database: {err}"))?;
    let hash = hash_secret(new_password);
    db.save_admin_password_hash(&hash)
        .map_err(|err| format!("failed to save new admin password: {err}"))?;
    let _ = db.delete_all_remember_tokens();
    let _ = db.delete_app_setting("adminTotpSecret");
    Ok(())
}

fn bind_error(kind: &str, addr: &str, env_hint: &str, err: &dyn std::fmt::Display) -> ! {
    eprintln!("[subgate] failed to bind {kind} listener on {addr}: {err}");
    eprintln!(
        "[subgate] check {env_hint} and make sure another process is not using this address"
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reset_admin_password_updates_db_and_revokes_remember_tokens() {
        let path = std::env::temp_dir().join(format!(
            "subgate-reset-password-{}.db",
            crate::db::now_ms()
        ));
        let path_str = path.to_string_lossy().to_string();
        let db = crate::db::GuardDatabase::open(&path_str).unwrap();
        db.save_remember_token("remember-hash", crate::db::now_ms() + 60_000)
            .unwrap();

        update_admin_password_in_db(&path_str, "\u{feff}  reset-secret-123  ").unwrap();

        let loaded = db.load_admin_password_hash().expect("password hash saved");
        assert!(crate::auth::verify_secret_hash("reset-secret-123", &loaded));
        assert!(db.validate_remember_token("remember-hash").is_none());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn admin_frontend_keeps_hidden_project_attribution() {
        let project = include_str!("../src/web/project.ts");
        assert!(project.contains("installProjectAttribution"));
        assert!(project.contains("__SUBGATE_ATTRIBUTION__"));
        assert!(project.contains("__SUBCONVERTER_GUARD_ATTRIBUTION__"));
        assert!(project.contains("console.log"));
        assert!(project.contains("project-jsonld"));
        assert!(project.contains("app-version-info"));
        let app = include_str!("../src/web/App.vue");
        assert!(app.contains("installProjectAttribution(appVersion.value)"));
    }

    #[test]
    fn public_frontend_keeps_hidden_project_attribution() {
        let index = include_str!("../src/public/index.html");
        assert!(index.contains("Copyright (c)"));
        assert!(index.contains("name=\"copyright\""));
        assert!(index.contains("name=\"source\" content=\"https://github.com/geekMus/subgate\""));
        assert!(index.contains("id=\"project-jsonld\""));
        assert!(index.contains("data-app=\"subgate\""));
        assert!(index.contains("data-copyright=\"Copyright (c)"));
        let app = include_str!("../src/public/App.vue");
        assert!(app.contains("installProjectAttribution"));
        let project = include_str!("../src/web/project.ts");
        assert!(project.contains("metaDescription"));
    }

    #[test]
    fn default_brand_icon_uses_svg_across_admin_and_public_surfaces() {
        let svg = include_str!("../src/web/assets/brand-mark.svg");
        assert!(svg.contains("viewBox=\"0 0 256 256\""));
        let branding = include_str!("../src/web/branding.ts");
        assert!(branding.contains("brand-mark.svg"));
        let index = include_str!("../index.html");
        assert!(index.contains("data:image/svg+xml;base64,"));
        assert!(!index.contains("data:image/png;base64,iVBOR"));
        let app = include_str!("app.rs");
        assert!(app.contains("<link rel=\"icon\" href=\"data:image/svg+xml;base64,"));
        assert!(app.contains("<span class=\"mark\" aria-hidden=\"true\"><img src=\"data:image/svg+xml;base64,"));
        assert!(!app.contains("data:image/png;base64,iVBOR"));
    }

    #[test]
    fn cli_set_admin_command_matches_docs_and_ui() {
        let command = format!("subgate {SET_ADMIN_PASSWORD_COMMAND}");
        assert!(include_str!("../docs/DEPLOY.md").contains(&command));
        assert!(include_str!("../src/web/components/SystemView.vue").contains(&command));
    }

    #[test]
    fn default_admin_password_reminder_is_documented() {
        let default_pw = crate::config::DEFAULT_ADMIN_PASSWORD;
        for (name, text) in [
            ("README.md", include_str!("../README.md")),
            ("README_EN.md", include_str!("../README_EN.md")),
            ("docs/DEPLOY.md", include_str!("../docs/DEPLOY.md")),
            ("docs/GUIDE.md", include_str!("../docs/GUIDE.md")),
            ("docs/operations.md", include_str!("../docs/operations.md")),
            ("docs/development.md", include_str!("../docs/development.md")),
            (".env.example", include_str!("../.env.example")),
            ("docker-compose.yml", include_str!("../docker-compose.yml")),
        ] {
            assert!(text.contains(default_pw), "{name} should document the fixed default admin password");
            assert!(!text.contains("generated random admin"), "{name} should not mention random admin password generation");
            assert!(!text.contains("随机初始密码"), "{name} should not mention random initial password");
        }
        let app = include_str!("../src/web/App.vue");
        assert!(app.contains("usingDefaultPassword"));
        assert!(app.contains("st-credential-banner"));
        assert!(app.contains("goChangePassword"));
        let system = include_str!("../src/web/components/SystemView.vue");
        assert!(system.contains(default_pw));
        assert!(!system.contains("初始随机密码"));
    }

    #[test]
    fn reset_admin_password_validates_length() {
        assert!(update_admin_password_in_db(":memory:", "short").is_err());
        assert!(update_admin_password_in_db(":memory:", &"x".repeat(129)).is_err());
    }
}
