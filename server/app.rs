use std::net::SocketAddr;
use std::sync::atomic::AtomicU64;
use std::sync::{Arc, RwLock};
use std::time::Duration;

use axum::body::{to_bytes, Body};
use axum::extract::{ConnectInfo, State};
use axum::http::{header, HeaderValue, Method, Request, StatusCode};
use axum::middleware::map_response;
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{get, patch, post};
use axum::{Json, Router};
use reqwest::Client;
use serde_json::json;
use tokio::sync::broadcast;

use crate::admin;
use crate::alert::AlertManager;
use crate::assets::serve_admin_asset;
use crate::auth::SessionStore;
use crate::backup;
use crate::cache::ResponseCache;
use crate::config::ServerConfig;
use crate::db::GuardDatabase;
use crate::guard::GuardEngine;
use crate::ip::resolve_client_ip;
use crate::models::{RequestLogRecord, RoutingSettings, RuntimeSettings};
use crate::proxy::{handle_guarded_proxy, is_blocked_public_admin_path, is_guarded_path};
use crate::upstream::{BackendPool, build_pool_from_records, encrypt_token, probe_backend};

#[derive(Default)]
pub struct Metrics {
    pub requests_total: AtomicU64,
    pub allowed_total: AtomicU64,
    pub blocked_total: AtomicU64,
    pub ratelimited_total: AtomicU64,
    pub errors_total: AtomicU64,
    pub failover_requests: AtomicU64,
    pub cache_hits: AtomicU64,
    pub cache_stale: AtomicU64,
    pub cache_coalesced: AtomicU64,
    pub cache_misses: AtomicU64,
}

#[derive(Clone)]
pub struct AppState {
    pub config: Arc<ServerConfig>,
    pub db: Arc<GuardDatabase>,
    pub guard: Arc<GuardEngine>,
    pub http: Client,
    pub log_tx: broadcast::Sender<RequestLogRecord>,
    pub pool: Arc<BackendPool>,
    pub cache: Arc<ResponseCache>,
    pub alerts: Option<Arc<AlertManager>>,
    pub metrics: Arc<Metrics>,
    pub sessions: Arc<SessionStore>,
    settings: Arc<RwLock<RuntimeSettings>>,
}

impl AppState {
    pub fn new(config: ServerConfig) -> rusqlite::Result<Self> {
        let db = Arc::new(GuardDatabase::open(&config.db_path)?);
        let initial_settings = db.load_settings(&config.default_settings);
        let guard = Arc::new(GuardEngine::new(db.clone()));
        let http = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .pool_max_idle_per_host(16)
            .build()
            .expect("failed to build reqwest client");
        let (log_tx, _) = broadcast::channel(512);
        let alerts = AlertManager::from_config(&config, http.clone());
        let total_timeout = config.upstream_timeout_ms.clamp(1_000, 300_000);
        let default_routing = RoutingSettings {
            total_timeout_ms: total_timeout,
            attempt_timeout_ms: (total_timeout / 2).clamp(500, 10_000),
            ..RoutingSettings::default()
        }
        .normalized();
        let routing = db.load_routing(&default_routing);
        let mut records = db.list_backends()?;
        if records.is_empty() {
            // Bootstrap the pool from legacy single-upstream env vars on first run.
            let encrypted_token = encrypt_token(&config.upstream_token, config.secret_key.as_deref());
            db.insert_backend(
                "默认后端",
                config.upstream_url.trim_end_matches('/'),
                &encrypted_token,
                1,
                true,
                false,
                None,
                "",
            )?;
            records = db.list_backends()?;
        }
        let pool = Arc::new(build_pool_from_records(
            records,
            routing,
            config.secret_key.as_deref(),
            alerts.clone(),
        ));

        Ok(Self {
            config: Arc::new(config),
            db,
            guard,
            http,
            log_tx,
            pool,
            cache: Arc::new(ResponseCache::new()),
            alerts,
            metrics: Arc::new(Metrics::default()),
            sessions: Arc::new(SessionStore::new()),
            settings: Arc::new(RwLock::new(initial_settings)),
        })
    }

    pub fn get_settings(&self) -> RuntimeSettings {
        self.settings.read().expect("settings rwlock poisoned").clone()
    }

    pub fn set_settings(&self, next: RuntimeSettings) {
        if let Ok(mut guard) = self.settings.write() {
            *guard = next;
        }
    }

    pub fn spawn_cleanup_task(&self) -> tokio::task::JoinHandle<()> {
        let state = self.clone();
        let interval = Duration::from_secs(state.config.cleanup_interval_sec);
        tokio::spawn(async move {
            let mut ticker = tokio::time::interval(interval);
            loop {
                // The first tick fires immediately, so retention is enforced at startup too.
                ticker.tick().await;
                if let Ok(expired) = state.db.cleanup_expired_blacklist()
                    && expired > 0
                {
                    state.guard.reload();
                }
                let settings = state.get_settings();
                let _ = state.db.prune_logs_older_than_days(settings.log_retention_days);
                let _ = state.db.prune_logs_over_max_rows(settings.log_max_rows);
                let _ = state.db.prune_audit(5000);
                state.guard.prune_memory_buckets();
                state.sessions.cleanup();
                backup::maybe_run_scheduled_backup(&state);
            }
        })
    }

    /// Periodically probe every backend's /version endpoint and keep runtime
    /// health/version/latency data fresh.
    pub fn spawn_probe_task(&self) -> tokio::task::JoinHandle<()> {
        let state = self.clone();
        tokio::spawn(async move {
            loop {
                let interval_sec = state.pool.routing().probe_interval_sec.max(5);
                probe_all_backends(&state).await;
                tokio::time::sleep(Duration::from_secs(interval_sec)).await;
            }
        })
    }
}

pub async fn probe_all_backends(state: &AppState) {
    let backends = state.pool.backends();
    let mut set = tokio::task::JoinSet::new();
    for backend in backends {
        let http = state.http.clone();
        set.spawn(async move { (backend.id, probe_backend(&http, &backend).await) });
    }
    while let Some(res) = set.join_next().await {
        if let Ok((id, outcome)) = res {
            state.pool.record_probe(id, outcome);
        }
    }
}

async fn healthz() -> impl IntoResponse {
    Json(json!({ "ok": true }))
}

/// 302 redirect used in dev when DEV_FRONTEND_URL points at the Vite dev server.
fn dev_frontend_redirect(dev_origin: &str, path: &str, query_raw: &str) -> Response {
    let mut location = format!("{dev_origin}{path}");
    if !query_raw.is_empty() {
        location.push('?');
        location.push_str(query_raw);
    }

    match header::HeaderValue::from_str(&location) {
        Ok(value) => Response::builder()
            .status(StatusCode::FOUND)
            .header(header::LOCATION, value)
            .header(header::CACHE_CONTROL, "no-store")
            .body(Body::empty())
            .unwrap(),
        Err(_) => Response::builder()
            .status(StatusCode::INTERNAL_SERVER_ERROR)
            .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
            .body(Body::from("Invalid DEV_FRONTEND_URL"))
            .unwrap(),
    }
}

fn not_found() -> Response {
    Response::builder()
        .status(StatusCode::NOT_FOUND)
        .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
        .body(Body::from("Not Found"))
        .unwrap()
}

/// Render the gateway's own /version payload (never proxied to an upstream backend).
fn render_public_version(provider: &str, prefix: &str, suffix: &str) -> String {
    let version = env!("GUARD_VERSION");
    let render = |template: &str| {
        template
            .replace("{version}", version)
            .replace("{provider}", provider)
    };
    let core = render("subconverter v{version} backend");
    if !prefix.is_empty() || !suffix.is_empty() {
        format!("{}{}{}\n", render(prefix), core, render(suffix))
    } else if !provider.is_empty() {
        format!("{core} provided by {provider}\n")
    } else {
        format!("{core}\n")
    }
}

/// Public project info page served on GET / of the public listener (never exposes the admin surface).
const PUBLIC_INFO_HTML: &str = r#"<!doctype html>
<html lang="zh-CN">
<head>
  <meta charset="utf-8" />
  <meta name="viewport" content="width=device-width, initial-scale=1" />
  <!--
    subconverter-guard — Subconverter Guard
    Copyright (c) 2026 geekMus
    源码仓库: https://github.com/geekMus/subconverter-guard
  -->
  <meta name="description" content="部署在 subconverter 前面的监控网关，提供请求日志、黑名单和多个后端节点管理。" />
  <meta name="author" content="geekMus" />
  <meta name="copyright" content="Copyright (c) 2026 geekMus" />
  <meta name="source" content="https://github.com/geekMus/subconverter-guard" />
  <meta name="version" content="__VERSION__" />
  <meta name="build-commit" content="__COMMIT__" />
  <meta name="build-time" content="__BUILD_TIME__" />
  <meta name="generator" content="subconverter-guard" />
  <link rel="author" href="/humans.txt" type="text/plain" />
  <title>Subconverter Guard</title>
  <link rel="icon" href="data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 32 32'%3E%3Crect width='32' height='32' rx='9' fill='%230961e8'/%3E%3Cpath d='M16 6l8 3v6c0 5-3.4 8.6-8 10-4.6-1.4-8-5-8-10V9l8-3z' fill='none' stroke='%23fff' stroke-width='2.2' stroke-linejoin='round'/%3E%3Cpath d='M12.5 15.5l2.5 2.5 4.5-5' fill='none' stroke='%23fff' stroke-width='2.2' stroke-linecap='round' stroke-linejoin='round'/%3E%3C/svg%3E" />
  <script type="application/ld+json">
    {
      "@context": "https://schema.org",
      "@type": "SoftwareApplication",
      "name": "subconverter-guard",
      "description": "部署在 subconverter 前面的监控网关，提供请求日志、黑名单和多个后端节点管理。",
      "applicationCategory": "WebApplication",
      "codeRepository": "https://github.com/geekMus/subconverter-guard",
      "softwareVersion": "__VERSION__",
      "copyrightHolder": { "@type": "Person", "name": "geekMus" },
      "author": { "@type": "Person", "name": "geekMus" }
    }
  </script>
  <script type="application/json" id="app-version-info">__VERSION_INFO_JSON__</script>
  <style>
    :root {
      color-scheme: light dark;
      --bg: #f5f8fc;
      --card: #ffffff;
      --ink: #111827;
      --muted: #6b7280;
      --line: #e5e7eb;
      --brand: #0961e8;
    }
    @media (prefers-color-scheme: dark) {
      :root { --bg: #0b0c0f; --card: #181818; --ink: #f3f4f6; --muted: #9ca3af; --line: #2a2a2a; --brand: #36b9ff; }
    }
    * { box-sizing: border-box; }
    body {
      margin: 0;
      min-height: 100vh;
      display: grid;
      place-items: center;
      padding: 24px 16px;
      background: var(--bg);
      color: var(--ink);
      font-family: ui-sans-serif, system-ui, -apple-system, "Segoe UI", sans-serif;
    }
    main { width: min(560px, 100%); }
    .card { padding: 26px; border: 1px solid var(--line); border-radius: 20px; background: var(--card); box-shadow: 0 12px 32px -22px rgba(0, 0, 0, 0.35); }
    .brand { display: flex; align-items: center; gap: 10px; }
    .mark { width: 32px; height: 32px; border-radius: 10px; background: var(--brand); color: #fff; display: grid; place-items: center; font-size: 12px; font-weight: 700; }
    h1 { margin: 0; font-size: 1.1rem; letter-spacing: -0.02em; }
    .version { margin-left: auto; padding: 2px 8px; border: 1px solid var(--line); border-radius: 8px; color: var(--muted); font: 11px ui-monospace, SFMono-Regular, Menlo, Consolas, monospace; white-space: nowrap; }
    .desc { margin: 18px 0 0; color: var(--muted); font-size: 14px; line-height: 1.7; }
    .links { display: flex; flex-wrap: wrap; gap: 8px; margin-top: 22px; }
    .links a { padding: 7px 12px; border: 1px solid var(--line); border-radius: 999px; color: var(--ink); text-decoration: none; font-size: 13px; transition: color 0.18s ease, border-color 0.18s ease; }
    .links a:hover { border-color: var(--brand); color: var(--brand); }
    footer { display: flex; flex-wrap: wrap; justify-content: space-between; gap: 6px; margin-top: 16px; padding: 0 4px; color: var(--muted); font-size: 11px; }
  </style>
</head>
<body data-app="subconverter-guard" data-source="https://github.com/geekMus/subconverter-guard" data-description="部署在 subconverter 前面的监控网关，提供请求日志、黑名单和多个后端节点管理。" data-copyright="Copyright (c) 2026 geekMus" data-version="__VERSION__" data-commit="__COMMIT__" data-build-time="__BUILD_TIME__" data-release="__RELEASE__">
<main>
  <section class="card">
    <div class="brand">
      <span class="mark" aria-hidden="true">SG</span>
      <h1>Subconverter Guard</h1>
      <span class="version">__VERSION_LABEL__</span>
    </div>
    <p class="desc">部署在 subconverter 前面的监控网关，提供请求日志、黑名单和多个后端节点管理。</p>
    <nav class="links" aria-label="项目链接">
      <a href="https://github.com/geekMus/subconverter-guard" target="_blank" rel="noopener noreferrer">GitHub 仓库</a>
      <a href="https://github.com/geekMus/subconverter-guard/blob/main/docs/GUIDE.md" target="_blank" rel="noopener noreferrer">使用文档</a>
      <a href="https://github.com/geekMus/subconverter-guard/releases" target="_blank" rel="noopener noreferrer">更新记录</a>
      <a href="https://github.com/geekMus/subconverter-guard/issues" target="_blank" rel="noopener noreferrer">问题反馈</a>
    </nav>
  </section>
  <footer>
    <span>© 2026 geekMus</span>
    <span>Copyright (c) 2026 geekMus</span>
  </footer>
</main>
<script>
  (function () {
    var info = {};
    try {
      var infoNode = document.getElementById("app-version-info");
      if (infoNode && infoNode.textContent) info = JSON.parse(infoNode.textContent);
    } catch (e) {}
    Object.defineProperty(window, "__SUBCONVERTER_GUARD_ATTRIBUTION__", {
      value: Object.freeze(info),
      writable: false,
      configurable: false,
      enumerable: false
    });
    var badge = "background:#0961e8;color:#fff;font-weight:600;padding:2px 6px;border-radius:4px";
    var plain = "color:#6b7280";
    var label = "color:#9ca3af";
    var value = "color:#0961e8;text-decoration:underline";
    var versionLabel = info.version && info.version.charAt(0) === "v" ? info.version : "v" + (info.version || "__VERSION__");
    var commitSuffix = info.commit && info.commit !== "dev" ? " (" + info.commit + ")" : "";
    console.log("%cSubconverter Guard%c " + versionLabel + commitSuffix + " · Copyright (c) 2026 geekMus · 部署在 subconverter 前面的监控网关", badge, plain);
    console.log("%c源码仓库%c https://github.com/geekMus/subconverter-guard · 文档 https://github.com/geekMus/subconverter-guard/blob/main/docs/GUIDE.md", label, value);
    console.log("%c版本信息%c /version.json · meta[name=version|build-commit|build-time] · #app-version-info · humans.txt", label, value);
    console.log("%c控制台输入 __SUBCONVERTER_GUARD_ATTRIBUTION__ 查看结构化项目信息。", label);
  })();
</script>
</body>
</html>
"#;

fn build_version_info() -> serde_json::Value {
    let version = env!("GUARD_VERSION");
    json!({
        "name": "subconverter-guard",
        "title": "Subconverter Guard",
        "versionScheme": "date",
        "version": version,
        "frontendVersion": version,
        "release": env!("GUARD_VERSION_RELEASE") == "true",
        "commit": env!("GUARD_BUILD_COMMIT"),
        "branch": env!("GUARD_BUILD_BRANCH"),
        "buildTime": env!("GUARD_BUILD_TIME"),
        "description": "部署在 subconverter 前面的监控网关，提供请求日志、黑名单和多个后端节点管理。",
        "author": "geekMus",
        "copyright": "Copyright (c) 2026 geekMus",
        "repository": "https://github.com/geekMus/subconverter-guard",
        "docs": "https://github.com/geekMus/subconverter-guard/blob/main/docs/GUIDE.md",
        "releases": "https://github.com/geekMus/subconverter-guard/releases",
        "issues": "https://github.com/geekMus/subconverter-guard/issues"
    })
}

fn render_public_version_json() -> String {
    format!(
        "{}\n",
        serde_json::to_string_pretty(&build_version_info()).unwrap_or_else(|_| "{}".into())
    )
}

fn render_public_humans_txt() -> String {
    format!(
        "/* TEAM */\n  维护者: geekMus\n  仓库: https://github.com/geekMus/subconverter-guard\n\n/* SITE */\n  名称: Subconverter Guard\n  版本: {}\n  提交: {}\n  分支: {}\n  构建时间: {}\n  版权: Copyright (c) 2026 geekMus\n  说明: 部署在 subconverter 前面的监控网关，提供请求日志、黑名单和多个后端节点管理。\n  文档: https://github.com/geekMus/subconverter-guard/blob/main/docs/GUIDE.md\n  更新记录: https://github.com/geekMus/subconverter-guard/releases\n  问题反馈: https://github.com/geekMus/subconverter-guard/issues\n",
        env!("GUARD_VERSION"),
        env!("GUARD_BUILD_COMMIT"),
        env!("GUARD_BUILD_BRANCH"),
        env!("GUARD_BUILD_TIME"),
    )
}

fn render_public_info_page() -> String {
    let version = env!("GUARD_VERSION");
    let version_label = if version.starts_with('v') {
        version.to_string()
    } else {
        format!("v{version}")
    };
    let info_json = serde_json::to_string(&build_version_info())
        .unwrap_or_else(|_| "{}".into())
        .replace("</", "<\\/");
    PUBLIC_INFO_HTML
        .replace("__VERSION_INFO_JSON__", &info_json)
        .replace("__VERSION_LABEL__", &version_label)
        .replace("__VERSION__", version)
        .replace("__COMMIT__", env!("GUARD_BUILD_COMMIT"))
        .replace("__BUILD_TIME__", env!("GUARD_BUILD_TIME"))
        .replace(
            "__RELEASE__",
            if env!("GUARD_VERSION_RELEASE") == "true" { "true" } else { "false" },
        )
}

/// Methods exposed on the public listener, mirroring vanilla subconverter routes.
fn public_allowed_methods(path: &str) -> Option<&'static str> {
    match path {
        "/sub" => Some("GET,HEAD"),
        "/sub2clashr" | "/surge2clash" | "/getruleset" | "/getprofile" | "/render" | "/convert"
        | "/qx-rewrite" | "/qx-script" | "/version" | "/healthz" => Some("GET"),
        _ => None,
    }
}

/// Original subconverter sends `Access-Control-Allow-Origin: *` on every response.
async fn public_cors_headers(mut res: Response) -> Response {
    res.headers_mut()
        .entry(header::ACCESS_CONTROL_ALLOW_ORIGIN)
        .or_insert(HeaderValue::from_static("*"));
    res
}

/// Public listener fallback: original subconverter endpoints (including /version)
/// are proxied through the backend pool. Admin routes, management APIs, metrics,
/// the web console and sensitive upstream admin endpoints are not exposed here.
async fn public_fallback_handler(
    State(state): State<AppState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    req: Request<Body>,
) -> Response {
    let path = req.uri().path().to_string();
    let query_raw = req.uri().query().unwrap_or("").to_string();

    if is_blocked_public_admin_path(&path) {
        return Response::builder()
            .status(StatusCode::FORBIDDEN)
            .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
            .body(Body::from("Forbidden"))
            .unwrap();
    }

    if path == "/" {
        if req.method() != Method::GET && req.method() != Method::HEAD {
            return not_found();
        }
        let body = render_public_info_page();
        let (body, len) = if req.method() == Method::HEAD {
            (String::new(), body.len())
        } else {
            (body.clone(), body.len())
        };
        let mut res = Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "text/html; charset=utf-8")
            .header(header::CONTENT_LENGTH, len)
            .body(Body::from(body))
            .unwrap();
        res.headers_mut()
            .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
        return res;
    }

    if path == "/version.json" {
        if req.method() != Method::GET && req.method() != Method::HEAD {
            return not_found();
        }
        let body = render_public_version_json();
        let (body, len) = if req.method() == Method::HEAD {
            (String::new(), body.len())
        } else {
            (body.clone(), body.len())
        };
        let mut res = Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "application/json; charset=utf-8")
            .header(header::CONTENT_LENGTH, len)
            .body(Body::from(body))
            .unwrap();
        res.headers_mut()
            .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        return res;
    }

    if path == "/humans.txt" {
        if req.method() != Method::GET && req.method() != Method::HEAD {
            return not_found();
        }
        let body = render_public_humans_txt();
        let (body, len) = if req.method() == Method::HEAD {
            (String::new(), body.len())
        } else {
            (body.clone(), body.len())
        };
        let mut res = Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
            .header(header::CONTENT_LENGTH, len)
            .body(Body::from(body))
            .unwrap();
        res.headers_mut()
            .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
        return res;
    }

    if path == "/version" {
        if req.method() != Method::GET && req.method() != Method::HEAD {
            return not_found();
        }
        let settings = state.get_settings();
        let body = render_public_version(
            &settings.version_provider,
            &settings.version_prefix,
            &settings.version_suffix,
        );
        let (body, len) = if req.method() == Method::HEAD {
            (String::new(), body.len())
        } else {
            (body.clone(), body.len())
        };
        let mut res = Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
            .header(header::CONTENT_LENGTH, len.to_string())
            .body(Body::from(body))
            .unwrap();
        res.headers_mut()
            .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        return res;
    }

    if req.method() == Method::OPTIONS {
        let Some(methods) = public_allowed_methods(&path) else {
            return not_found();
        };
        let allow_headers = req
            .headers()
            .get(header::ACCESS_CONTROL_REQUEST_HEADERS)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("Content-Type,Authorization");
        let mut res = Response::builder()
            .status(StatusCode::OK)
            .body(Body::empty())
            .unwrap();
        res.headers_mut().insert(
            header::ACCESS_CONTROL_ALLOW_METHODS,
            HeaderValue::from_static(methods),
        );
        if let Ok(value) = HeaderValue::from_str(allow_headers) {
            res.headers_mut()
                .insert(header::ACCESS_CONTROL_ALLOW_HEADERS, value);
        }
        return res;
    }

    if is_guarded_path(&path) {
        let method = req.method().clone();
        let headers = req.headers().clone();
        let client_ip = resolve_client_ip(
            &headers,
            Some(addr.ip()),
            state.config.trust_proxy,
            &state.config.trusted_proxies,
        );
        let body_bytes = to_bytes(req.into_body(), 10 * 1024 * 1024)
            .await
            .map(|b| b.to_vec())
            .unwrap_or_default();
        return handle_guarded_proxy(&state, method, &path, &query_raw, &headers, body_bytes, client_ip)
            .await;
    }

    not_found()
}

/// Admin listener fallback: serves the embedded web console or redirects to the Vite dev server.
async fn admin_fallback_handler(State(state): State<AppState>, req: Request<Body>) -> Response {
    let path = req.uri().path().to_string();
    let query_raw = req.uri().query().unwrap_or("").to_string();

    if path == "/admin" {
        if let Some(dev) = state.config.dev_frontend_url.as_deref() {
            return dev_frontend_redirect(dev, "/admin/", &query_raw);
        }
        return Redirect::temporary("/admin/").into_response();
    }
    if path.starts_with("/admin/") {
        if let Some(dev) = state.config.dev_frontend_url.as_deref() {
            return dev_frontend_redirect(dev, &path, &query_raw);
        }
        return serve_admin_asset(&path);
    }

    if path == "/" {
        if state.config.redirect_root_to_admin {
            if let Some(dev) = state.config.dev_frontend_url.as_deref() {
                return dev_frontend_redirect(dev, "/admin/", "");
            }
            return Redirect::temporary("/admin/").into_response();
        }
        return Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
            .body(Body::from("subconverter-guard admin"))
            .unwrap();
    }

    not_found()
}

/// Public entrypoint router: guarded conversion endpoints + /healthz only.
pub fn build_public_router(state: AppState) -> Router {
    Router::new()
        .route("/healthz", get(healthz))
        .fallback(public_fallback_handler)
        .layer(map_response(public_cors_headers))
        .with_state(state)
}

/// Internal admin router: embedded console, admin APIs and /metrics.
/// Password login is required; keep this listener on trusted networks as well.
pub fn build_admin_router(state: AppState) -> Router {
    Router::new()
        .route("/healthz", get(healthz))
        .route("/metrics", get(admin::metrics))
        .route("/api/admin/me", get(admin::me))
        .route("/api/admin/login", post(admin::login))
        .route("/api/admin/logout", post(admin::logout))
        .route("/api/admin/stats", get(admin::stats))
        .route("/api/admin/events", get(admin::events))
        .route("/api/admin/logs", get(admin::list_logs).delete(admin::delete_logs))
        .route("/api/admin/logs/export", get(admin::export_logs))
        .route("/api/admin/logs/storage", get(admin::log_storage))
        .route("/api/admin/logs/{id}", get(admin::get_log_detail))
        .route(
            "/api/admin/blacklist",
            get(admin::list_blacklist).post(admin::add_blacklist),
        )
        .route(
            "/api/admin/blacklist/{id}",
            patch(admin::update_blacklist).delete(admin::delete_blacklist),
        )
        .route(
            "/api/admin/settings",
            get(admin::get_settings).put(admin::save_settings),
        )
        .route("/api/admin/backend/status", get(admin::backend_status))
        .route("/api/admin/backend/action", post(admin::backend_action))
        .route(
            "/api/admin/backends",
            get(admin::list_backends_handler).post(admin::create_backend_handler),
        )
        .route(
            "/api/admin/backends/action",
            post(admin::backend_action_all_handler),
        )
        .route(
            "/api/admin/backends/{id}",
            patch(admin::update_backend_handler).delete(admin::delete_backend_handler),
        )
        .route(
            "/api/admin/backends/{id}/probe",
            post(admin::probe_backend_handler),
        )
        .route(
            "/api/admin/backends/{id}/action",
            post(admin::backend_action_one_handler),
        )
        .route(
            "/api/admin/routing",
            get(admin::get_routing_handler).put(admin::save_routing_handler),
        )
        .route(
            "/api/admin/cache",
            get(admin::get_cache_handler).delete(admin::purge_cache_handler),
        )
        .route("/api/admin/audit", get(admin::list_audit_handler))
        .route("/api/admin/subscriptions", get(admin::list_subscriptions_handler))
        .route("/api/admin/convert-test", post(admin::convert_test_handler))
        .route("/api/admin/config/export", get(admin::export_config_handler))
        .route("/api/admin/config/import", post(admin::import_config_handler))
        .route(
            "/api/admin/backups",
            get(admin::list_backups_handler).post(admin::create_backup_handler),
        )
        .route("/api/admin/alerts/test", post(admin::test_alert_handler))
        .fallback(admin_fallback_handler)
        .with_state(state)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{BlacklistEntry, DashboardStats, PaginatedResponse};
    use axum::routing::get as axum_get;
    use tokio::net::TcpListener;

    async fn spawn_dual(state: AppState) -> (String, String) {
        let public_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let public_addr = public_listener.local_addr().unwrap();
        let admin_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let admin_addr = admin_listener.local_addr().unwrap();
        let public_app = build_public_router(state.clone());
        let admin_app = build_admin_router(state);
        tokio::spawn(async move {
            axum::serve(
                public_listener,
                public_app.into_make_service_with_connect_info::<SocketAddr>(),
            )
            .await
            .unwrap();
        });
        tokio::spawn(async move {
            axum::serve(
                admin_listener,
                admin_app.into_make_service_with_connect_info::<SocketAddr>(),
            )
            .await
            .unwrap();
        });
        (format!("http://{public_addr}"), format!("http://{admin_addr}"))
    }

    #[tokio::test]
    async fn full_gateway_integration_flow() {
        // Spawn mock subconverter upstream
        let upstream_router = Router::new()
            .route("/version", axum_get(|| async { "subconverter v0.9.0 mock" }))
            .route(
                "/sub",
                axum_get(|| async {
                    Response::builder()
                        .status(StatusCode::OK)
                        .header("content-type", "text/plain; charset=utf-8")
                        .header(
                            "subscription-userinfo",
                            "upload=100; download=200; total=10000; expire=1893456000",
                        )
                        .body(Body::from("proxies:\n  - name: mock-node\n"))
                        .unwrap()
                }),
            )
            .route(
                "/readconf",
                axum_get(|axum::extract::Query(q): axum::extract::Query<std::collections::HashMap<String, String>>| async move {
                    if q.get("token").map(String::as_str) == Some("up-secret") {
                        (StatusCode::OK, "done")
                    } else {
                        (StatusCode::FORBIDDEN, "Unauthorized")
                    }
                }),
            );

        let up_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let up_addr = up_listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(up_listener, upstream_router).await.unwrap();
        });

        let mut cfg = ServerConfig::from_env();
        cfg.host = "127.0.0.1".into();
        cfg.port = 0;
        cfg.upstream_url = format!("http://{up_addr}");
        cfg.upstream_token = "up-secret".into();
        cfg.admin_password = Some("test-admin-secret".into());
        cfg.default_settings.version_provider = "mus".into();
        cfg.db_path = ":memory:".into();
        cfg.dev_frontend_url = None;
        cfg.default_settings.rate_limit_enabled = false;

        let state = AppState::new(cfg).unwrap();
        let (public_base, admin_base) = spawn_dual(state).await;
        let client = Client::new();
        let no_redirect = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap();

        // 1. Embedded Vue UI served under /admin/ on the admin listener.
        let ui_res = client.get(format!("{admin_base}/admin/")).send().await.unwrap();
        assert_eq!(ui_res.status(), 200);
        assert!(ui_res.text().await.unwrap().contains("Subconverter Guard"));

        // 2. The public listener hides the entire admin surface.
        let raw_admin = client.get(format!("{public_base}/readconf")).send().await.unwrap();
        assert_eq!(raw_admin.status(), 403);
        for hidden in ["/admin", "/admin/", "/api/admin/stats", "/metrics", "/favicon.ico"] {
            let res = client
                .get(format!("{public_base}{hidden}"))
                .send()
                .await
                .unwrap();
            assert_eq!(res.status(), 404, "public path {hidden} must be hidden");
        }
        let info_page = client.get(format!("{public_base}/")).send().await.unwrap();
        assert_eq!(info_page.status(), 200);
        assert_eq!(
            info_page.headers().get(header::CONTENT_TYPE).unwrap(),
            "text/html; charset=utf-8"
        );
        let info_html = info_page.text().await.unwrap();
        assert!(info_html.contains("Subconverter Guard"));
        assert!(info_html.contains("Copyright (c) 2026 geekMus"));
        assert!(info_html.contains("https://github.com/geekMus/subconverter-guard"));
        assert!(info_html.contains(&format!("v{}", env!("GUARD_VERSION"))));
        assert!(info_html.contains("id=\"app-version-info\""));
        assert!(info_html.contains("name=\"build-commit\""));
        assert!(info_html.contains("name=\"build-time\""));
        assert!(!info_html.contains("__VERSION__"));
        assert!(!info_html.contains("/api/admin"));
        let version_json = client
            .get(format!("{public_base}/version.json"))
            .send()
            .await
            .unwrap();
        assert_eq!(version_json.status(), 200);
        assert_eq!(
            version_json.headers().get(header::CONTENT_TYPE).unwrap(),
            "application/json; charset=utf-8"
        );
        let version_json: serde_json::Value = version_json.json().await.unwrap();
        assert_eq!(version_json["version"], env!("GUARD_VERSION"));
        assert_eq!(version_json["commit"], env!("GUARD_BUILD_COMMIT"));
        assert_eq!(version_json["copyright"], "Copyright (c) 2026 geekMus");
        let humans = client
            .get(format!("{public_base}/humans.txt"))
            .send()
            .await
            .unwrap();
        assert_eq!(humans.status(), 200);
        let humans_text = humans.text().await.unwrap();
        assert!(humans_text.contains("Copyright (c) 2026 geekMus"));
        assert!(humans_text.contains("https://github.com/geekMus/subconverter-guard"));

        // 2b. Public listener mirrors vanilla subconverter endpoints such as /version and CORS preflight.
        let version = client.get(format!("{public_base}/version")).send().await.unwrap();
        assert_eq!(version.status(), 200);
        assert_eq!(
            version.headers().get(header::ACCESS_CONTROL_ALLOW_ORIGIN).unwrap(),
            "*"
        );
        assert_eq!(version.headers().get(header::CONTENT_TYPE).unwrap(), "text/plain; charset=utf-8");
        let version_text = version.text().await.unwrap();
        assert_eq!(
            version_text,
            format!(
                "subconverter v{} backend provided by mus\n",
                env!("GUARD_VERSION")
            )
        );
        assert!(!version_text.contains("mock"), "/version must not be proxied upstream");
        let head_version = client.head(format!("{public_base}/version")).send().await.unwrap();
        assert_eq!(head_version.status(), 200);
        let preflight = client
            .request(reqwest::Method::OPTIONS, format!("{public_base}/sub"))
            .header("access-control-request-headers", "Content-Type,Authorization")
            .send()
            .await
            .unwrap();
        assert_eq!(preflight.status(), 200);
        assert_eq!(
            preflight.headers().get(header::ACCESS_CONTROL_ALLOW_METHODS).unwrap(),
            "GET,HEAD"
        );
        assert_eq!(
            preflight.headers().get(header::ACCESS_CONTROL_ALLOW_ORIGIN).unwrap(),
            "*"
        );
        let convert_preflight = client
            .request(reqwest::Method::OPTIONS, format!("{public_base}/convert"))
            .send()
            .await
            .unwrap();
        assert_eq!(convert_preflight.status(), 200);
        assert_eq!(
            convert_preflight.headers().get(header::ACCESS_CONTROL_ALLOW_METHODS).unwrap(),
            "GET"
        );
        let options_hidden = client
            .request(reqwest::Method::OPTIONS, format!("{public_base}/admin/"))
            .send()
            .await
            .unwrap();
        assert_eq!(options_hidden.status(), 404);

        // 3. Admin API requires password login; the console shell and /me stay reachable.
        let unauth_stats = client
            .get(format!("{admin_base}/api/admin/stats"))
            .send()
            .await
            .unwrap();
        assert_eq!(unauth_stats.status(), 401);
        let unauth_metrics = client
            .get(format!("{admin_base}/metrics"))
            .send()
            .await
            .unwrap();
        assert_eq!(unauth_metrics.status(), 401);
        let me: serde_json::Value = client
            .get(format!("{admin_base}/api/admin/me"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(me["authenticated"], false);
        assert_eq!(me["authRequired"], true);
        assert!(me["expiresAt"].is_null());

        let wrong_login = client
            .post(format!("{admin_base}/api/admin/login"))
            .json(&json!({ "password": "wrong" }))
            .send()
            .await
            .unwrap();
        assert_eq!(wrong_login.status(), 401);

        let login = client
            .post(format!("{admin_base}/api/admin/login"))
            .json(&json!({ "password": "test-admin-secret" }))
            .send()
            .await
            .unwrap();
        assert_eq!(login.status(), 200);
        let set_cookie = login
            .headers()
            .get(header::SET_COOKIE)
            .unwrap()
            .to_str()
            .unwrap()
            .to_string();
        assert!(set_cookie.contains("sg_session="));
        assert!(set_cookie.contains("HttpOnly"));
        assert!(set_cookie.contains("SameSite=Strict"));
        let cookie_pair = set_cookie.split(';').next().unwrap().to_string();

        let me_authed: serde_json::Value = client
            .get(format!("{admin_base}/api/admin/me"))
            .header(header::COOKIE, &cookie_pair)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(me_authed["authenticated"], true);
        assert_eq!(me_authed["authRequired"], true);
        assert!(me_authed["expiresAt"].is_i64());
        assert_eq!(me_authed["version"], env!("GUARD_VERSION"));
        assert_eq!(me_authed["buildCommit"], env!("GUARD_BUILD_COMMIT"));
        assert!(me_authed["buildTime"].as_str().unwrap().ends_with('Z'));

        // Runtime settings can change /version branding without restart.
        let mut settings_json: serde_json::Value = client
            .get(format!("{admin_base}/api/admin/settings"))
            .header(header::COOKIE, &cookie_pair)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        settings_json["versionProvider"] = json!("integration-provider");
        settings_json["versionPrefix"] = json!("");
        settings_json["versionSuffix"] = json!("");
        let saved_settings = client
            .put(format!("{admin_base}/api/admin/settings"))
            .header(header::COOKIE, &cookie_pair)
            .json(&settings_json)
            .send()
            .await
            .unwrap();
        assert_eq!(saved_settings.status(), 200);
        let branded_version = client
            .get(format!("{public_base}/version"))
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap();
        assert_eq!(
            branded_version,
            format!(
                "subconverter v{} backend provided by integration-provider\n",
                env!("GUARD_VERSION")
            )
        );
        settings_json["versionProvider"] = json!("");
        settings_json["versionPrefix"] = json!("{provider} | ");
        let saved_custom = client
            .put(format!("{admin_base}/api/admin/settings"))
            .header(header::COOKIE, &cookie_pair)
            .json(&settings_json)
            .send()
            .await
            .unwrap();
        assert_eq!(saved_custom.status(), 200);
        let custom_version = client
            .get(format!("{public_base}/version"))
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap();
        assert_eq!(
            custom_version,
            format!(" | subconverter v{} backend\n", env!("GUARD_VERSION"))
        );

        let root = no_redirect
            .get(format!("{admin_base}/"))
            .send()
            .await
            .unwrap();
        assert_eq!(root.status(), 307);
        assert_eq!(root.headers().get(header::LOCATION).unwrap(), "/admin/");

        // 4. Allowed /sub request proxies cleanly on the public listener.
        let encoded_sub =
            "https%3A%2F%2Fairport.example.com%2Fapi%2Fv1%2Fsubscribe%3Ftoken%3Duser_token_99";
        let sub_res = client
            .get(format!("{public_base}/sub?target=clash&url={encoded_sub}"))
            .header("user-agent", "ClashVerge/2.0")
            .send()
            .await
            .unwrap();
        assert_eq!(sub_res.status(), 200);
        assert!(sub_res.text().await.unwrap().contains("mock-node"));

        // 5. Logs contain extracted sub_id, domain, and userinfo
        let logs_text = client
            .get(format!("{admin_base}/api/admin/logs?subId=user_token_99"))
            .header(header::COOKIE, &cookie_pair)
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap();
        let logs: PaginatedResponse<RequestLogRecord> = serde_json::from_str(&logs_text).unwrap();
        assert_eq!(logs.total, 1);
        assert!(logs.items[0].sub_ids.contains(&"user_token_99".into()));
        assert!(logs.items[0].sub_domains.contains(&"airport.example.com".into()));
        assert_eq!(logs.items[0].userinfo.as_ref().unwrap().total, Some(10000));

        // 6. Add blacklist rule by sub_id
        let ban_res = client
            .post(format!("{admin_base}/api/admin/blacklist"))
            .header(header::COOKIE, &cookie_pair)
            .header("content-type", "application/json")
            .body(
                serde_json::to_vec(&json!({
                    "type": "sub_id",
                    "pattern": "user_token_99",
                    "reason": "abuse test"
                }))
                .unwrap(),
            )
            .send()
            .await
            .unwrap();
        assert_eq!(ban_res.status(), 201);
        let rule: BlacklistEntry = serde_json::from_str(&ban_res.text().await.unwrap()).unwrap();
        assert_eq!(rule.pattern, "user_token_99");

        // 7. Repeat /sub is immediately blocked
        let blocked = client
            .get(format!("{public_base}/sub?target=clash&url={encoded_sub}"))
            .send()
            .await
            .unwrap();
        assert_eq!(blocked.status(), 403);

        // 8. Stats reflect both requests
        let stats_text = client
            .get(format!("{admin_base}/api/admin/stats?hours=24"))
            .header(header::COOKIE, &cookie_pair)
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap();
        let stats: DashboardStats = serde_json::from_str(&stats_text).unwrap();
        assert_eq!(stats.total_requests, 2);
        assert_eq!(stats.blocked_requests, 1);

        let storage: serde_json::Value = client
            .get(format!("{admin_base}/api/admin/logs/storage"))
            .header(header::COOKIE, &cookie_pair)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert!(storage["totalLogs"].as_i64().unwrap() >= 2);
        assert!(storage["oldestTs"].is_i64());
        assert!(storage["newestTs"].is_i64());
        assert!(storage["retentionDays"].as_i64().unwrap() >= 1);
        assert!(storage["maxRows"].as_i64().unwrap() >= 1_000);
        assert!(storage["cleanupIntervalSec"].as_u64().unwrap() >= 10);

        // 9. Backend action injects UPSTREAM_TOKEN server-side
        let action_res = client
            .post(format!("{admin_base}/api/admin/backend/action"))
            .header(header::COOKIE, &cookie_pair)
            .header("content-type", "application/json")
            .body(serde_json::to_vec(&json!({ "action": "readconf" })).unwrap())
            .send()
            .await
            .unwrap();
        assert_eq!(action_res.status(), 200);
        let action_json: serde_json::Value =
            serde_json::from_str(&action_res.text().await.unwrap()).unwrap();
        assert_eq!(action_json["ok"], true);
        assert_eq!(action_json["body"], "done");
    }

    #[tokio::test]
    async fn dev_frontend_url_redirects_admin_to_vite() {
        let mut cfg = ServerConfig::from_env();
        cfg.host = "127.0.0.1".into();
        cfg.port = 0;
        cfg.db_path = ":memory:".into();
        cfg.dev_frontend_url = Some("http://127.0.0.1:27102".into());
        cfg.default_settings.rate_limit_enabled = false;

        let state = AppState::new(cfg).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(
                listener,
                build_admin_router(state).into_make_service_with_connect_info::<SocketAddr>(),
            )
            .await
            .unwrap();
        });

        let client = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap();
        let base = format!("http://{addr}");

        let res = client.get(format!("{base}/admin")).send().await.unwrap();
        assert_eq!(res.status(), StatusCode::FOUND);
        assert_eq!(
            res.headers().get(header::LOCATION).unwrap().to_str().unwrap(),
            "http://127.0.0.1:27102/admin/"
        );

        let res = client
            .get(format!("{base}/admin/logs?tab=2&q=abc"))
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::FOUND);
        assert_eq!(
            res.headers().get(header::LOCATION).unwrap().to_str().unwrap(),
            "http://127.0.0.1:27102/admin/logs?tab=2&q=abc"
        );

        let res = client.get(format!("{base}/")).send().await.unwrap();
        assert_eq!(res.status(), StatusCode::FOUND);
        assert_eq!(
            res.headers().get(header::LOCATION).unwrap().to_str().unwrap(),
            "http://127.0.0.1:27102/admin/"
        );

        // API endpoints are unaffected by the dev redirect.
        let res = client.get(format!("{base}/healthz")).send().await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn multi_backend_failover_cache_admin_apis_and_backup() {
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering as AtomicOrdering};

        let hits = Arc::new(AtomicUsize::new(0));
        let healthy_ok = Arc::new(AtomicBool::new(true));
        let hits_h = Arc::clone(&hits);
        let ok_h = Arc::clone(&healthy_ok);
        let healthy_router = Router::new()
            .route("/version", axum_get(|| async { "subconverter v1.0" }))
            .route("/readconf", axum_get(|| async { "done" }))
            .route(
                "/sub",
                axum_get(move || {
                    let hits = Arc::clone(&hits_h);
                    let ok = Arc::clone(&ok_h);
                    async move {
                        hits.fetch_add(1, AtomicOrdering::SeqCst);
                        tokio::time::sleep(Duration::from_millis(80)).await;
                        if ok.load(AtomicOrdering::SeqCst) {
                            Response::builder()
                                .status(200)
                                .header("content-type", "text/plain")
                                .header(
                                    "subscription-userinfo",
                                    "upload=1; download=2; total=100; expire=1893456000",
                                )
                                .body(Body::from("proxies:\n  - name: ok\n"))
                                .unwrap()
                        } else {
                            Response::builder()
                                .status(503)
                                .body(Body::from("upstream temporarily down"))
                                .unwrap()
                        }
                    }
                }),
            );
        let failing_router = Router::new()
            .route("/version", axum_get(|| async { "subconverter v0.9" }))
            .route("/readconf", axum_get(|| async { "failed" }))
            .route(
                "/sub",
                axum_get(|| async { (StatusCode::INTERNAL_SERVER_ERROR, "boom") }),
            );

        let healthy_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let healthy_addr = healthy_listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(healthy_listener, healthy_router).await.unwrap();
        });
        let failing_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let failing_addr = failing_listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(failing_listener, failing_router).await.unwrap();
        });

        let backup_dir = std::env::temp_dir().join(format!("scg-test-backups-{}", crate::db::now_ms()));
        let mut cfg = ServerConfig::from_env();
        cfg.host = "127.0.0.1".into();
        cfg.port = 0;
        cfg.db_path = ":memory:".into();
        cfg.upstream_url = "http://127.0.0.1:9".into();
        cfg.upstream_token = String::new();
        cfg.admin_password = Some("test-admin-secret".into());
        cfg.secret_key = Some("test-master-key".into());
        cfg.alert_webhook_url = None;
        cfg.backup_dir = backup_dir.to_string_lossy().to_string();
        cfg.dev_frontend_url = None;
        cfg.default_settings = RuntimeSettings {
            rate_limit_enabled: false,
            ..RuntimeSettings::default()
        };

        let state = AppState::new(cfg).unwrap();
        let (public_base, admin_base) = spawn_dual(state).await;
        let base = admin_base;
        let client = Client::new();
        // Authenticate admin API calls with the configured admin password.
        let auth = |req: reqwest::RequestBuilder| req.bearer_auth("test-admin-secret");

        // Seeded legacy backend exists initially; add failing + healthy backends.
        let list: serde_json::Value = auth(client.get(format!("{base}/api/admin/backends")))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let seeded_id = list["items"][0]["id"].as_i64().unwrap();

        let create_failing = auth(client.post(format!("{base}/api/admin/backends")))
            .json(&json!({
                "name": "failing",
                "url": format!("http://{failing_addr}"),
                "token": "failing-secret-token",
                "weight": 1,
                "enabled": true
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(create_failing.status(), StatusCode::CREATED);
        let create_failing_text = create_failing.text().await.unwrap();
        assert!(!create_failing_text.contains("failing-secret-token"));
        let create_failing_json: serde_json::Value =
            serde_json::from_str(&create_failing_text).unwrap();
        let _failing_id = create_failing_json["backend"]["id"].as_i64().unwrap();
        assert_eq!(create_failing_json["backend"]["hasToken"], true);

        let create_healthy = auth(client.post(format!("{base}/api/admin/backends")))
            .json(&json!({
                "name": "healthy",
                "url": format!("http://{healthy_addr}"),
                "weight": 1,
                "enabled": true
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(create_healthy.status(), StatusCode::CREATED);
        let healthy_json: serde_json::Value = create_healthy.json().await.unwrap();
        let healthy_id = healthy_json["backend"]["id"].as_i64().unwrap();

        // Remove the seeded unreachable backend (3 -> 2 backends).
        let del = auth(client.delete(format!("{base}/api/admin/backends/{seeded_id}")))
            .send()
            .await
            .unwrap();
        assert_eq!(del.status(), StatusCode::OK);

        // 1) Failover: failing backend returns 500, healthy backend serves the request.
        let sub_url = format!(
            "{public_base}/sub?target=clash&url=https%3A%2F%2Fairport.example.com%2Fsub%3Ftoken%3Dsubtest1"
        );
        let res = client.get(&sub_url).send().await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(res.headers().get("x-guard-attempts").unwrap(), "2");
        assert_eq!(res.headers().get("x-guard-action").unwrap(), "allow");
        assert!(res.text().await.unwrap().contains("ok"));

        let logs: serde_json::Value = auth(client.get(format!("{base}/api/admin/logs?pageSize=5")))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let latest = &logs["items"][0];
        assert_eq!(latest["backendName"], "healthy");
        assert_eq!(latest["attemptCount"], 2);
        assert_eq!(latest["failover"], true);
        assert_eq!(latest["attempts"].as_array().unwrap().len(), 2);
        assert_eq!(latest["attempts"][0]["outcome"], "http_5xx");
        assert_eq!(latest["attempts"][0]["status"], 500);
        assert_eq!(latest["attempts"][1]["outcome"], "success");

        // 2) Probe + per-backend action + routing update.
        let probe: serde_json::Value =
            auth(client.post(format!("{base}/api/admin/backends/{healthy_id}/probe")))
                .send()
                .await
                .unwrap()
                .json()
                .await
                .unwrap();
        assert_eq!(probe["ok"], true);
        assert_eq!(probe["version"], "subconverter v1.0");
        assert_eq!(probe["backend"]["online"], true);

        let action: serde_json::Value = auth(
            client.post(format!("{base}/api/admin/backends/{healthy_id}/action")),
        )
        .json(&json!({ "action": "readconf" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        assert_eq!(action["ok"], true);
        assert_eq!(action["body"], "done");

        let routing: serde_json::Value = auth(client.put(format!("{base}/api/admin/routing")))
            .json(&json!({
                "cacheEnabled": true,
                "cacheTtlSec": 1,
                "failureThreshold": 5,
                "maxAttempts": 2
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(routing["cacheEnabled"], true);
        assert_eq!(routing["failureThreshold"], 5);

        // 3) Singleflight + cache: 6 concurrent identical requests hit upstream only once.
        hits.store(0, AtomicOrdering::SeqCst);
        let cache_url = format!(
            "{public_base}/sub?target=clash&url=https%3A%2F%2Fcache.example.com%2Fsub%3Ftoken%3Dcachetoken"
        );
        let mut set = tokio::task::JoinSet::new();
        for _ in 0..6 {
            let c = client.clone();
            let u = cache_url.clone();
            set.spawn(async move {
                let r = c.get(&u).send().await.unwrap();
                let status = r.status().as_u16();
                let tag = r
                    .headers()
                    .get("x-guard-cache")
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("")
                    .to_string();
                (status, tag, r.text().await.unwrap())
            });
        }
        let mut tags = Vec::new();
        while let Some(joined) = set.join_next().await {
            let (status, tag, body) = joined.unwrap();
            assert_eq!(status, 200);
            assert!(body.contains("ok"));
            tags.push(tag);
        }
        assert_eq!(hits.load(AtomicOrdering::SeqCst), 1, "singleflight should coalesce");
        assert!(tags.iter().any(|t| t == "coalesced" || t == "miss"), "tags: {tags:?}");

        let cached = client.get(&cache_url).send().await.unwrap();
        assert_eq!(cached.headers().get("x-guard-cache").unwrap(), "hit");
        assert_eq!(hits.load(AtomicOrdering::SeqCst), 1);

        // 4) Stale-if-error: expire TTL, break all upstreams, still get last good response.
        tokio::time::sleep(Duration::from_millis(1150)).await;
        healthy_ok.store(false, AtomicOrdering::SeqCst);
        let stale = client.get(&cache_url).send().await.unwrap();
        assert_eq!(stale.status(), 200);
        assert_eq!(stale.headers().get("x-guard-cache").unwrap(), "stale");
        assert!(stale.text().await.unwrap().contains("proxies"));
        healthy_ok.store(true, AtomicOrdering::SeqCst);

        // 5) Convert test console pinned to healthy backend.
        let convert: serde_json::Value = auth(client.post(format!("{base}/api/admin/convert-test")))
            .json(&json!({
                "url": "https://example.com/sub?token=demo",
                "target": "clash",
                "backendId": healthy_id
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(convert["ok"], true);
        assert_eq!(convert["status"], 200);
        assert_eq!(convert["backendName"], "healthy");
        assert!(convert["preview"].as_str().unwrap().contains("proxies"));

        // 6) Subscriptions insight, audit, metrics, export/import, backup.
        let subs: serde_json::Value =
            auth(client.get(format!("{base}/api/admin/subscriptions?hours=24")))
                .send()
                .await
                .unwrap()
                .json()
                .await
                .unwrap();
        assert!(subs.as_array().unwrap().iter().any(|s| s["subId"] == "subtest1"));

        let audit: serde_json::Value =
            auth(client.get(format!("{base}/api/admin/audit?pageSize=50")))
                .send()
                .await
                .unwrap()
                .json()
                .await
                .unwrap();
        let actions: Vec<&str> = audit["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|i| i["action"].as_str())
            .collect();
        assert!(actions.contains(&"backend.create"));
        assert!(actions.contains(&"routing.update"));

        let metrics = client
            .get(format!("{base}/metrics"))
            .bearer_auth("test-admin-secret")
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap();
        assert!(metrics.contains("guard_backends_total 2"));
        assert!(metrics.contains("guard_failover_requests_total"));
        assert!(metrics.contains("guard_cache_entries"));

        let exported: serde_json::Value = auth(client.get(format!("{base}/api/admin/config/export")))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(exported["backends"].as_array().unwrap().len(), 2);
        assert!(exported["backends"][0].get("token").is_none());
        let imported: serde_json::Value = auth(client.post(format!("{base}/api/admin/config/import")))
            .json(&exported)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(imported["ok"], true);
        assert_eq!(imported["importedBackends"], 2);

        let backup: serde_json::Value = auth(client.post(format!("{base}/api/admin/backups")))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(backup["ok"], true);
        let backup_file = backup["backup"]["file"].as_str().unwrap();
        assert!(std::path::Path::new(&cfg_backup_dir_for_test(&backup_dir, backup_file)).exists());
        let _ = std::fs::remove_dir_all(&backup_dir);
    }

    fn cfg_backup_dir_for_test(dir: &std::path::Path, file: &str) -> std::path::PathBuf {
        dir.join(file)
    }

    #[tokio::test]
    async fn public_port_hides_admin_surface_and_admin_requires_login() {
        let mut cfg = ServerConfig::from_env();
        cfg.host = "127.0.0.1".into();
        cfg.port = 0;
        cfg.admin_host = "127.0.0.1".into();
        cfg.admin_port = 0;
        cfg.db_path = ":memory:".into();
        cfg.upstream_url = "http://127.0.0.1:9".into();
        cfg.upstream_token = String::new();
        cfg.admin_password = Some("test-admin-secret".into());
        cfg.dev_frontend_url = None;
        cfg.default_settings = RuntimeSettings {
            rate_limit_enabled: false,
            ..RuntimeSettings::default()
        };
        let state = AppState::new(cfg).unwrap();
        let (public_base, admin_base) = spawn_dual(state).await;
        let client = Client::new();
        let no_redirect = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap();

        // Public listener: conversion entry points, minimal project info page and /healthz only.
        assert_eq!(
            client
                .get(format!("{public_base}/healthz"))
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::OK
        );
        let public_info = client
            .get(format!("{public_base}/"))
            .send()
            .await
            .unwrap();
        assert_eq!(public_info.status(), StatusCode::OK);
        assert!(public_info.text().await.unwrap().contains("Copyright (c) 2026 geekMus"));
        for path in [
            "/admin",
            "/admin/",
            "/admin/assets/app.js",
            "/api/admin/me",
            "/api/admin/backends",
            "/api/admin/login",
            "/metrics",
            "/favicon.ico",
        ] {
            let res = client
                .get(format!("{public_base}{path}"))
                .send()
                .await
                .unwrap();
            assert_eq!(
                res.status(),
                StatusCode::NOT_FOUND,
                "public listener must not expose {path}"
            );
        }
        let local_version = client
            .get(format!("{public_base}/version"))
            .send()
            .await
            .unwrap();
        assert_eq!(local_version.status(), StatusCode::OK);
        assert_eq!(
            local_version.text().await.unwrap(),
            format!("subconverter v{} backend\n", env!("GUARD_VERSION"))
        );
        for path in ["/readconf", "/updateconf", "/refreshrules", "/flushcache"] {
            let res = client
                .get(format!("{public_base}{path}"))
                .send()
                .await
                .unwrap();
            assert_eq!(res.status(), StatusCode::FORBIDDEN, "blocked path {path}");
        }
        // /sub stays reachable on the public listener (502 because the seeded upstream is unreachable).
        let sub = client
            .get(format!(
                "{public_base}/sub?target=clash&url=https%3A%2F%2Fexample.com%2Fsub%3Ftoken%3Dabc"
            ))
            .send()
            .await
            .unwrap();
        assert!(
            !matches!(sub.status(), StatusCode::NOT_FOUND | StatusCode::FORBIDDEN),
            "/sub must be routed on the public listener, got {}",
            sub.status()
        );

        // Admin listener: console shell + login endpoints are public, API and metrics require login.
        assert_eq!(
            client
                .get(format!("{admin_base}/healthz"))
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::OK
        );
        let root = no_redirect
            .get(format!("{admin_base}/"))
            .send()
            .await
            .unwrap();
        assert_eq!(root.status(), StatusCode::TEMPORARY_REDIRECT);
        assert_eq!(root.headers().get(header::LOCATION).unwrap(), "/admin/");
        let admin = no_redirect
            .get(format!("{admin_base}/admin"))
            .send()
            .await
            .unwrap();
        assert_eq!(admin.status(), StatusCode::TEMPORARY_REDIRECT);
        assert_eq!(admin.headers().get(header::LOCATION).unwrap(), "/admin/");
        let ui = client.get(format!("{admin_base}/admin/")).send().await.unwrap();
        assert_eq!(ui.status(), StatusCode::OK);
        assert!(ui.text().await.unwrap().contains("Subconverter Guard"));

        let me: serde_json::Value = client
            .get(format!("{admin_base}/api/admin/me"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(me["authenticated"], false);
        assert_eq!(me["authRequired"], true);
        assert!(me["expiresAt"].is_null());
        for path in ["/api/admin/backends", "/api/admin/stats", "/metrics"] {
            let res = client
                .get(format!("{admin_base}{path}"))
                .send()
                .await
                .unwrap();
            assert_eq!(res.status(), StatusCode::UNAUTHORIZED, "auth required for {path}");
        }
        let wrong_login = client
            .post(format!("{admin_base}/api/admin/login"))
            .json(&json!({ "password": "wrong" }))
            .send()
            .await
            .unwrap();
        assert_eq!(wrong_login.status(), StatusCode::UNAUTHORIZED);

        let login = client
            .post(format!("{admin_base}/api/admin/login"))
            .json(&json!({ "password": "test-admin-secret" }))
            .send()
            .await
            .unwrap();
        assert_eq!(login.status(), StatusCode::OK);
        let set_cookie = login
            .headers()
            .get(header::SET_COOKIE)
            .unwrap()
            .to_str()
            .unwrap()
            .to_string();
        assert!(set_cookie.contains("sg_session="));
        assert!(set_cookie.contains("HttpOnly"));
        assert!(set_cookie.contains("SameSite=Strict"));
        let cookie_pair = set_cookie.split(';').next().unwrap().to_string();

        let me_authed: serde_json::Value = client
            .get(format!("{admin_base}/api/admin/me"))
            .header(header::COOKIE, &cookie_pair)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(me_authed["authenticated"], true);
        assert_eq!(me_authed["authRequired"], true);
        assert!(me_authed["expiresAt"].is_i64());
        assert_eq!(
            client
                .get(format!("{admin_base}/api/admin/backends"))
                .header(header::COOKIE, &cookie_pair)
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::OK
        );
        assert_eq!(
            client
                .get(format!("{admin_base}/api/admin/stats"))
                .header(header::COOKIE, &cookie_pair)
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::OK
        );
        let metrics = client
            .get(format!("{admin_base}/metrics"))
            .header(header::COOKIE, &cookie_pair)
            .send()
            .await
            .unwrap();
        assert_eq!(metrics.status(), StatusCode::OK);
        let metrics_text = metrics.text().await.unwrap();
        assert!(metrics_text.contains("guard_backends_total"));
        assert!(metrics_text.contains("guard_logs_total"));
        assert!(metrics_text.contains("guard_logs_retention_days"));
        let metrics_bearer = client
            .get(format!("{admin_base}/metrics"))
            .bearer_auth("test-admin-secret")
            .send()
            .await
            .unwrap();
        assert_eq!(metrics_bearer.status(), StatusCode::OK);

        // Logout invalidates the server-side session and clears the cookie.
        let logout = client
            .post(format!("{admin_base}/api/admin/logout"))
            .header(header::COOKIE, &cookie_pair)
            .send()
            .await
            .unwrap();
        assert_eq!(logout.status(), StatusCode::OK);
        let cleared_cookie = logout
            .headers()
            .get(header::SET_COOKIE)
            .unwrap()
            .to_str()
            .unwrap()
            .to_string();
        assert!(cleared_cookie.contains("Max-Age=0"));
        let me_after_logout: serde_json::Value = client
            .get(format!("{admin_base}/api/admin/me"))
            .header(header::COOKIE, &cookie_pair)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(me_after_logout["authenticated"], false);
        assert_eq!(
            client
                .get(format!("{admin_base}/api/admin/backends"))
                .header(header::COOKIE, &cookie_pair)
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::UNAUTHORIZED
        );

        // Conversion and metadata endpoints are not served on the admin listener.
        let admin_sub = client
            .get(format!(
                "{admin_base}/sub?target=clash&url=https%3A%2F%2Fexample.com%2Fsub%3Ftoken%3Dabc"
            ))
            .send()
            .await
            .unwrap();
        assert_eq!(admin_sub.status(), StatusCode::NOT_FOUND);
        let admin_version = client
            .get(format!("{admin_base}/version"))
            .send()
            .await
            .unwrap();
        assert_eq!(admin_version.status(), StatusCode::NOT_FOUND);
    }

    #[test]
    fn version_branding_is_configurable() {
        let v = env!("GUARD_VERSION");
        assert_eq!(render_public_version("", "", ""), format!("subconverter v{v} backend\n"));
        assert_eq!(
            render_public_version("mus", "", ""),
            format!("subconverter v{v} backend provided by mus\n")
        );
        assert_eq!(
            render_public_version("mus", "mus :: ", " | v{version}"),
            format!("mus :: subconverter v{v} backend | v{v}\n")
        );
        // Version follows <YYYY.MM.DD>[.N][+dev].
        assert!(!v.contains('-'), "version must be date-only");
        let date = v.trim_end_matches("+dev");
        let segs: Vec<&str> = date.split('.').collect();
        assert!(segs.len() == 3 || segs.len() == 4);
        assert_eq!(segs[0].len(), 4);
        assert_eq!(segs[1].len(), 2);
        assert_eq!(segs[2].len(), 2);
    }

    #[tokio::test]
    async fn login_rate_limit_blocks_after_five_failures() {
        let mut cfg = ServerConfig::from_env();
        cfg.host = "127.0.0.1".into();
        cfg.port = 0;
        cfg.admin_host = "127.0.0.1".into();
        cfg.admin_port = 0;
        cfg.admin_password = Some("right-secret".into());
        cfg.db_path = ":memory:".into();
        cfg.upstream_url = "http://127.0.0.1:9".into();
        cfg.upstream_token = String::new();
        cfg.dev_frontend_url = None;
        cfg.default_settings = RuntimeSettings {
            rate_limit_enabled: false,
            ..RuntimeSettings::default()
        };
        let state = AppState::new(cfg).unwrap();
        let (_public_base, admin_base) = spawn_dual(state).await;
        let client = Client::new();
        for _ in 0..5 {
            let res = client
                .post(format!("{admin_base}/api/admin/login"))
                .json(&json!({ "password": "wrong" }))
                .send()
                .await
                .unwrap();
            assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
        }
        let blocked = client
            .post(format!("{admin_base}/api/admin/login"))
            .json(&json!({ "password": "right-secret" }))
            .send()
            .await
            .unwrap();
        assert_eq!(blocked.status(), StatusCode::TOO_MANY_REQUESTS);
        assert!(blocked.headers().contains_key(header::RETRY_AFTER));
    }

    #[tokio::test]
    async fn admin_login_locked_when_password_not_configured() {
        let mut cfg = ServerConfig::from_env();
        cfg.host = "127.0.0.1".into();
        cfg.port = 0;
        cfg.admin_host = "127.0.0.1".into();
        cfg.admin_port = 0;
        cfg.admin_password = None;
        cfg.db_path = ":memory:".into();
        cfg.upstream_url = "http://127.0.0.1:9".into();
        cfg.upstream_token = String::new();
        cfg.dev_frontend_url = None;
        cfg.default_settings = RuntimeSettings {
            rate_limit_enabled: false,
            ..RuntimeSettings::default()
        };
        let state = AppState::new(cfg).unwrap();
        let (_public_base, admin_base) = spawn_dual(state).await;
        let client = Client::new();
        let login = client
            .post(format!("{admin_base}/api/admin/login"))
            .json(&json!({ "password": "anything" }))
            .send()
            .await
            .unwrap();
        assert_eq!(login.status(), StatusCode::SERVICE_UNAVAILABLE);
        let me: serde_json::Value = client
            .get(format!("{admin_base}/api/admin/me"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(me["authenticated"], false);
        assert_eq!(me["authRequired"], true);
        assert_eq!(
            client
                .get(format!("{admin_base}/api/admin/stats"))
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::UNAUTHORIZED
        );
    }
}
