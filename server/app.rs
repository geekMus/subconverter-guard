use std::net::SocketAddr;
use std::sync::atomic::AtomicU64;
use std::sync::{Arc, RwLock};
use std::time::Duration;

use axum::body::{to_bytes, Body};
use axum::extract::{ConnectInfo, State};
use axum::http::{header, HeaderName, HeaderValue, Method, Request, StatusCode};
use axum::middleware::map_response;
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{get, patch, post, put};
use axum::Router;
use reqwest::Client;
use serde_json::json;
use tokio::sync::broadcast;

use crate::admin;
use crate::alert::AlertManager;
use crate::assets::serve_admin_asset;
use crate::auth::{AdminCredential, SessionStore, generate_admin_password, hash_secret};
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
    admin_auth: Arc<RwLock<AdminCredential>>,
    generated_admin_password: Option<String>,
    settings: Arc<RwLock<RuntimeSettings>>,
}

impl AppState {
    pub fn new(config: ServerConfig) -> rusqlite::Result<Self> {
        let db = Arc::new(GuardDatabase::open(&config.db_path)?);
        let (admin_auth, generated_admin_password) =
            if let Some(hash) = db.load_admin_password_hash() {
                (AdminCredential::Hashed(hash), None)
            } else if let Some(plain) = config.admin_password.clone() {
                (AdminCredential::Plain(plain), None)
            } else {
                let generated = generate_admin_password();
                (
                    AdminCredential::Plain(generated.clone()),
                    Some(generated),
                )
            };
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
            admin_auth: Arc::new(RwLock::new(admin_auth)),
            generated_admin_password,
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

    pub fn verify_admin_password(&self, candidate: &str) -> bool {
        self.admin_auth
            .read()
            .map(|credential| credential.verify(candidate))
            .unwrap_or(false)
    }

    pub fn generated_admin_password(&self) -> Option<String> {
        self.generated_admin_password.clone()
    }

    pub fn update_admin_password(&self, new_password: &str) -> Result<(), String> {
        let hash = hash_secret(new_password);
        self.db
            .save_admin_password_hash(&hash)
            .map_err(|error| error.to_string())?;
        let mut credential = self
            .admin_auth
            .write()
            .map_err(|_| "admin auth lock poisoned".to_string())?;
        *credential = AdminCredential::Hashed(hash);
        Ok(())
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

async fn healthz() -> Response {
    let mut info = build_version_info();
    if let Some(obj) = info.as_object_mut() {
        obj.insert("ok".to_string(), json!(true));
    }
    let body = format!(
        "{}\n",
        serde_json::to_string(&info).unwrap_or_else(|_| "{\"ok\":true}".into())
    );
    body_response(StatusCode::OK, "application/json; charset=utf-8", body, false, "no-store")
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

/// Shared public project metadata, also exposed by /version.json, /humans.txt and response headers.
const PUBLIC_DESCRIPTION: &str = "部署在 subconverter 前面的监控网关，提供请求日志、黑名单和多个后端节点管理。";
const PUBLIC_REPOSITORY: &str = "https://github.com/geekMus/subconverter-guard";
const PUBLIC_DOCS: &str = "https://github.com/geekMus/subconverter-guard/blob/main/docs/GUIDE.md";
const PUBLIC_RELEASES: &str = "https://github.com/geekMus/subconverter-guard/releases";
const PUBLIC_ISSUES: &str = "https://github.com/geekMus/subconverter-guard/issues";
fn public_copyright() -> String {
    let year = (chrono::Utc::now() + chrono::Duration::hours(8))
        .format("%Y")
        .to_string();
    format!("Copyright (c) {year} geekMus")
}

/// Public homepage content: one quiet stage with the public entry and essential endpoints.
const PUBLIC_HOME_BODY: &str = r##"<main class="stage">
  <section class="entry-panel anim">
    <div class="endpoint-row">
      <code id="entry-url" class="endpoint" aria-label="订阅转换入口地址">/sub</code>
      <button id="copy" type="button" aria-live="polite">
        <svg viewBox="0 0 16 16" width="15" height="15" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="5.5" y="5.5" width="8" height="8" rx="1.6"/><path d="M10.5 5.5V4.2A1.7 1.7 0 0 0 8.8 2.5H4.2A1.7 1.7 0 0 0 2.5 4.2v4.6a1.7 1.7 0 0 0 1.7 1.7h1.3"/></svg>
        <span id="copy-label">复制地址</span>
      </button>
    </div>
  </section>
</main>"##;

/// Shared shell for every browser-facing public page (home and error pages).
/// All styling, icons and scripts are inline: zero external assets, zero CDN requests.
const PUBLIC_PAGE_TEMPLATE: &str = r##"<!doctype html>
<html lang="zh-CN" data-theme="auto">
<head>
  <meta charset="utf-8" />
  <meta name="viewport" content="width=device-width, initial-scale=1" />
  <!--
    subconverter-guard — Subconverter Guard
    __COPYRIGHT__
    源码仓库: https://github.com/geekMus/subconverter-guard
  -->
  <meta name="color-scheme" content="light dark" />
  <meta name="robots" content="__ROBOTS__" />
  <meta name="description" content="__DESCRIPTION__" />
  <meta name="author" content="geekMus" />
  <meta name="copyright" content="__COPYRIGHT__" />
  <meta name="source" content="https://github.com/geekMus/subconverter-guard" />
  <meta name="generator" content="subconverter-guard" />
  <meta name="version" content="__VERSION__" />
  <meta name="release" content="__RELEASE__" />
  <meta name="build-commit" content="__COMMIT__" />
  <meta name="build-branch" content="__BRANCH__" />
  <meta name="build-time" content="__BUILD_TIME__" />
  <meta name="page-type" content="__PAGE_TYPE__" />
  <meta name="http-status" content="__STATUS__" />
  <meta name="theme-color" media="(prefers-color-scheme: light)" content="#f2f5fa" />
  <meta name="theme-color" media="(prefers-color-scheme: dark)" content="#070d16" />
  <link rel="author" href="/humans.txt" type="text/plain" />
  <link rel="alternate" type="application/json" href="/version.json" title="版本信息 JSON" />
  <title>__PAGE_TITLE__</title>
  <link rel="icon" href="data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 32 32'%3E%3Crect width='32' height='32' rx='8' fill='%230961e8'/%3E%3Cpath d='M16 5.5 25.5 9v6.5c0 5-3.4 8.8-9.5 10.8-6.1-2-9.5-5.8-9.5-10.8V9L16 5.5z' fill='none' stroke='%23fff' stroke-width='1.8' stroke-linejoin='round'/%3E%3Cpath d='M11.7 16.4h3.2l1.5-3.4 2.4 6.8 1.2-3.4h2.3' fill='none' stroke='%23fff' stroke-width='1.8' stroke-linecap='round' stroke-linejoin='round'/%3E%3C/svg%3E" />
  <script type="application/ld+json">
    {
      "@context": "https://schema.org",
      "@type": "SoftwareApplication",
      "name": "subconverter-guard",
      "alternateName": "Subconverter Guard",
      "description": "__DESCRIPTION__",
      "applicationCategory": "WebApplication",
      "codeRepository": "https://github.com/geekMus/subconverter-guard",
      "softwareVersion": "__VERSION__",
      "copyrightHolder": { "@type": "Person", "name": "geekMus" },
      "author": { "@type": "Person", "name": "geekMus" }
    }
  </script>
  <script type="application/json" id="app-version-info">__VERSION_INFO_JSON__</script>
  <script>
    (function () {
      var root = document.documentElement;
      var t = "auto";
      try { var s = localStorage.getItem("scg.theme"); if (s === "light" || s === "dark") t = s; } catch (e) {}
      root.setAttribute("data-theme", t);
    })();
  </script>
  <style>
    *, *::before, *::after { box-sizing: border-box; }
    :root {
      color-scheme: light;
      --bg: #f2f5fa;
      --card: rgba(255, 255, 255, .74);
      --field: #ffffff;
      --ink: #0b1524;
      --ink-2: #334155;
      --muted: #607086;
      --accent: #0961e8;
      --accent-2: #328cff;
      --accent-ink: #ffffff;
      --ok: #15803d;
      --line: #dfe6f0;
      --line-strong: #cbd7e6;
      --glow-a: rgba(9, 97, 232, .20);
      --glow-b: rgba(86, 173, 255, .16);
      --ring: rgba(9, 97, 232, .13);
      --ring-faint: rgba(9, 97, 232, .045);
      --shadow: 0 28px 70px -38px rgba(12, 31, 64, .38), 0 2px 6px rgba(12, 31, 64, .04);
      --shadow-soft: 0 10px 30px -22px rgba(12, 31, 64, .35);
    }
    @media (prefers-color-scheme: dark) {
      :root:not([data-theme="light"]) {
        color-scheme: dark;
        --bg: #070d16;
        --card: rgba(15, 24, 38, .74);
        --field: #0a121e;
        --ink: #edf4fd;
        --ink-2: #c5d2e3;
        --muted: #8ea1b8;
        --accent: #4cb5ff;
        --accent-2: #2f8cff;
        --accent-ink: #04131f;
        --ok: #55c295;
        --line: #1c2a3d;
        --line-strong: #2b3d56;
        --glow-a: rgba(47, 140, 255, .24);
        --glow-b: rgba(76, 181, 255, .13);
        --ring: rgba(126, 190, 255, .13);
        --ring-faint: rgba(126, 190, 255, .045);
        --shadow: 0 34px 90px -40px rgba(0, 0, 0, .8), 0 2px 8px rgba(0, 0, 0, .25);
        --shadow-soft: 0 12px 36px -24px rgba(0, 0, 0, .7);
      }
    }
    :root[data-theme="dark"] {
      color-scheme: dark;
      --bg: #070d16;
      --card: rgba(15, 24, 38, .74);
      --field: #0a121e;
      --ink: #edf4fd;
      --ink-2: #c5d2e3;
      --muted: #8ea1b8;
      --accent: #4cb5ff;
      --accent-2: #2f8cff;
      --accent-ink: #04131f;
      --ok: #55c295;
      --line: #1c2a3d;
      --line-strong: #2b3d56;
      --glow-a: rgba(47, 140, 255, .24);
      --glow-b: rgba(76, 181, 255, .13);
      --ring: rgba(126, 190, 255, .13);
      --ring-faint: rgba(126, 190, 255, .045);
      --shadow: 0 34px 90px -40px rgba(0, 0, 0, .8), 0 2px 8px rgba(0, 0, 0, .25);
      --shadow-soft: 0 12px 36px -24px rgba(0, 0, 0, .7);
    }
    :root[data-theme="light"] { color-scheme: light; }
    html { -webkit-text-size-adjust: 100%; text-size-adjust: 100%; }
    body {
      margin: 0;
      min-height: 100svh;
      background: var(--bg);
      color: var(--ink);
      font: 400 16px/1.65 -apple-system, BlinkMacSystemFont, "Segoe UI", "PingFang SC", "Hiragino Sans GB", "Microsoft YaHei", "Noto Sans SC", sans-serif;
      -webkit-font-smoothing: antialiased;
      text-rendering: optimizeLegibility;
    }
    .ambient { position: fixed; inset: 0; z-index: 0; overflow: hidden; pointer-events: none; }
    .ambient .halo { position: absolute; border-radius: 50%; }
    .ambient .halo-a {
      width: min(760px, 80vw);
      height: min(760px, 80vw);
      right: -18vw;
      top: -34vh;
      background: radial-gradient(circle at center, var(--glow-a) 0%, transparent 68%);
    }
    .ambient .halo-b {
      width: min(620px, 70vw);
      height: min(620px, 70vw);
      left: -22vw;
      bottom: -38vh;
      background: radial-gradient(circle at center, var(--glow-b) 0%, transparent 70%);
    }
    .ambient .ring {
      position: absolute;
      width: min(720px, 76vw);
      height: min(720px, 76vw);
      right: -16vw;
      top: -28vh;
      border-radius: 50%;
      border: 1px solid var(--ring);
      box-shadow: 0 0 0 64px var(--ring-faint), 0 0 0 156px var(--ring-faint);
    }
    .shell {
      position: relative;
      z-index: 1;
      min-height: 100svh;
      max-width: 1120px;
      margin: 0 auto;
      padding: clamp(14px, 2.4vw, 24px) clamp(16px, 4vw, 44px);
      display: flex;
      flex-direction: column;
    }
    .top { display: flex; align-items: center; gap: 10px; flex: 0 0 auto; }
    .home { display: inline-flex; align-items: center; gap: 10px; color: inherit; text-decoration: none; padding: 2px 4px; margin: -2px -4px; }
    .home:hover .brand { color: var(--accent); }
    .mark {
      width: 34px;
      height: 34px;
      flex: 0 0 auto;
      border-radius: 11px;
      background: linear-gradient(145deg, var(--accent), var(--accent-2));
      color: var(--accent-ink);
      display: grid;
      place-items: center;
      box-shadow: 0 10px 22px -12px var(--accent);
    }
    .mark svg { width: 20px; height: 20px; display: block; }
    .brand { font-size: 15px; font-weight: 700; letter-spacing: -.02em; color: var(--ink); transition: color .18s ease; white-space: nowrap; }
    .top-sp { flex: 1 1 auto; }
    .repo {
      flex: 0 1 auto;
      min-width: 0;
      display: inline-flex;
      align-items: center;
      gap: 7px;
      height: 40px;
      padding: 0 13px;
      border-radius: 999px;
      color: var(--ink-2);
      background: var(--card);
      text-decoration: none;
      border: 1px solid var(--line);
      box-shadow: var(--shadow-soft);
      transition: color .18s ease, border-color .18s ease, transform .18s ease;
    }
    .repo svg { width: 16px; height: 16px; flex: 0 0 auto; display: block; fill: currentColor; }
    .repo-address {
      overflow: hidden;
      text-overflow: ellipsis;
      white-space: nowrap;
      font: 500 11.5px/1 ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
      letter-spacing: -.01em;
    }
    .repo:hover { color: var(--accent); border-color: var(--line-strong); transform: translateY(-1px); }
    #theme {
      flex: 0 0 auto;
      display: inline-flex;
      align-items: center;
      justify-content: center;
      gap: 6px;
      height: 40px;
      padding: 0 13px;
      color: var(--ink-2);
      background: var(--card);
      border: 1px solid var(--line);
      border-radius: 999px;
      cursor: pointer;
      font: inherit;
      font-size: 12.5px;
      box-shadow: var(--shadow-soft);
      transition: color .18s ease, border-color .18s ease, transform .18s ease;
      white-space: nowrap;
    }
    #theme:hover { color: var(--accent); border-color: var(--line-strong); transform: translateY(-1px); }
    .ti { display: none; line-height: 0; }
    .tl { display: none; }
    :root[data-theme="auto"] .ti-auto, :root[data-theme="auto"] .tl-auto { display: inline-flex; }
    :root[data-theme="light"] .ti-light, :root[data-theme="light"] .tl-light { display: inline-flex; }
    :root[data-theme="dark"] .ti-dark, :root[data-theme="dark"] .tl-dark { display: inline-flex; }
    .stage { flex: 1 1 auto; display: flex; align-items: center; justify-content: center; padding: clamp(24px, 5vh, 56px) 0; }
    .entry-panel {
      width: min(640px, 100%);
      padding: 18px;
      border-radius: 24px;
      background: var(--card);
      border: 1px solid var(--line);
      box-shadow: var(--shadow);
      backdrop-filter: blur(18px);
      -webkit-backdrop-filter: blur(18px);
    }
    .endpoint-row { display: flex; align-items: stretch; gap: 10px; }
    .endpoint {
      flex: 1 1 auto;
      min-width: 0;
      min-height: 56px;
      display: flex;
      align-items: center;
      padding: 0 18px;
      border-radius: 16px;
      border: 1px solid var(--line);
      background: var(--field);
      color: var(--ink);
      font: 500 14.5px/1.45 ui-monospace, SFMono-Regular, Menlo, Consolas, "Liberation Mono", monospace;
      word-break: break-all;
      user-select: all;
      box-shadow: inset 0 1px 2px rgba(15, 23, 42, .04);
    }
    #copy {
      flex: 0 0 auto;
      display: inline-flex;
      align-items: center;
      justify-content: center;
      gap: 8px;
      min-width: 142px;
      min-height: 56px;
      padding: 0 18px;
      border: 0;
      border-radius: 16px;
      background: var(--accent);
      color: var(--accent-ink);
      font: inherit;
      font-size: 14px;
      font-weight: 650;
      cursor: pointer;
      box-shadow: 0 14px 28px -16px var(--accent);
      transition: filter .18s ease, transform .18s ease;
      white-space: nowrap;
    }
    #copy:hover { filter: brightness(1.06); transform: translateY(-1px); }
    #copy:active { transform: translateY(0); }
    #copy.done { filter: saturate(.82); }
    .error-panel {
      width: min(620px, 100%);
      margin: 0 auto;
      padding: 32px;
      border-radius: 24px;
      background: var(--card);
      border: 1px solid var(--line);
      box-shadow: var(--shadow);
      backdrop-filter: blur(18px);
      -webkit-backdrop-filter: blur(18px);
    }
    .err-code {
      display: inline-flex;
      align-items: center;
      justify-content: center;
      margin-bottom: 16px;
      padding: 5px 11px;
      border-radius: 999px;
      background: var(--ring-faint);
      border: 1px solid var(--line);
      color: var(--accent);
      font: 600 12px/1.3 ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
      letter-spacing: .12em;
    }
    .error-panel h1 {
      margin: 0 0 14px;
      font-size: clamp(28px, 3.6vw, 40px);
      line-height: 1.1;
      letter-spacing: -.04em;
      font-weight: 720;
    }
    .error-panel .lede {
      margin: 0 0 24px;
      color: var(--muted);
      font-size: 15.5px;
      line-height: 1.72;
    }
    .back-btn {
      display: inline-flex;
      align-items: center;
      justify-content: center;
      height: 46px;
      padding: 0 20px;
      border-radius: 13px;
      background: var(--accent);
      color: var(--accent-ink);
      font-size: 14px;
      font-weight: 650;
      text-decoration: none;
      box-shadow: 0 14px 28px -16px var(--accent);
      transition: filter .18s ease, transform .18s ease;
    }
    .back-btn:hover { filter: brightness(1.06); transform: translateY(-1px); text-decoration: none; color: var(--accent-ink); }
    a:focus-visible, button:focus-visible { outline: 2px solid var(--accent); outline-offset: 2px; }
    ::selection { background: var(--accent); color: var(--accent-ink); }
    @media (prefers-reduced-motion: no-preference) {
      .anim { animation: in .52s cubic-bezier(.2, .7, .2, 1) both; }
      .anim.d1 { animation-delay: .06s; }
      @keyframes in { from { opacity: 0; transform: translateY(10px); } to { opacity: 1; transform: none; } }
    }
    @media (prefers-reduced-motion: reduce) {
      * { animation: none !important; transition: none !important; }
    }
    @media (max-width: 760px) {
      .repo { width: 40px; padding: 0; justify-content: center; }
      .repo-address { display: none; }
      .ambient .ring { right: -38vw; top: -16vh; }
    }
    @media (max-width: 620px) {
      .endpoint-row { flex-direction: column; }
      .endpoint { min-height: 52px; font-size: 13.5px; padding: 0 15px; }
      #copy { width: 100%; min-height: 50px; }
      .entry-panel { padding: 14px; border-radius: 20px; }
      .error-panel { padding: 26px 22px; }
    }
    @media (max-width: 420px) {
      .shell { padding-left: 16px; padding-right: 16px; }
      .brand { font-size: 14px; }
      .top { gap: 8px; }
      .repo { width: 38px; height: 38px; }
      #theme { height: 38px; padding: 0 11px; font-size: 12px; }
    }
  </style>
</head>
<body data-app="subconverter-guard" data-page="__PAGE_TYPE__" data-status="__STATUS__" data-source="https://github.com/geekMus/subconverter-guard" data-description="__DESCRIPTION__" data-copyright="__COPYRIGHT__" data-version="__VERSION__" data-commit="__COMMIT__" data-branch="__BRANCH__" data-build-time="__BUILD_TIME__" data-release="__RELEASE__">
<div class="shell">
  <div class="ambient" aria-hidden="true"><span class="halo halo-a"></span><span class="halo halo-b"></span><span class="ring"></span></div>
  <header class="top">
    <a class="home" href="/" title="回到首页" aria-label="Subconverter Guard 首页">
      <span class="mark" aria-hidden="true"><svg viewBox="0 0 32 32" fill="none"><path d="M16 3.5 27 7.4v8.3c0 6.5-4.4 11.5-11 13.8C9.4 27.2 5 22.2 5 15.7V7.4L16 3.5Z" stroke="currentColor" stroke-width="2.1" stroke-linejoin="round"/><path d="M10.5 16.2h4l1.9-4.3 3 8.6 1.5-4.3h2.6" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"/></svg></span>
      <span class="brand">Subconverter Guard</span>
    </a>
    <span class="top-sp"></span>
    <a class="repo" href="https://github.com/geekMus/subconverter-guard" target="_blank" rel="noopener noreferrer" title="https://github.com/geekMus/subconverter-guard" aria-label="GitHub 仓库：https://github.com/geekMus/subconverter-guard">
      <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M8 0C3.58 0 0 3.58 0 8c0 3.54 2.29 6.53 5.47 7.59.4.07.55-.17.55-.38 0-.19-.01-.82-.01-1.49-2.01.37-2.53-.49-2.69-.94-.09-.23-.48-.94-.82-1.13-.28-.15-.68-.52-.01-.53.63-.01 1.08.58 1.23.82.72 1.21 1.87.87 2.33.66.07-.52.28-.87.51-1.07-1.78-.2-3.64-.89-3.64-3.95 0-.87.31-1.59.82-2.15-.08-.2-.36-1.02.08-2.12 0 0 .67-.21 2.2.82.64-.18 1.32-.27 2-.27s1.36.09 2 .27c1.53-1.04 2.2-.82 2.2-.82.44 1.1.16 1.92.08 2.12.51.56.82 1.27.82 2.15 0 3.07-1.87 3.75-3.65 3.95.29.25.54.73.54 1.48 0 1.07-.01 1.93-.01 2.2 0 .21.15.46.55.38A8.012 8.012 0 0 0 16 8c0-4.42-3.58-8-8-8z"/></svg>
      <span class="repo-address">github.com/geekMus/subconverter-guard</span>
    </a>
    <button id="theme" type="button" aria-label="切换主题（跟随系统 / 亮色 / 暗色）" title="切换主题">
      <span class="ti ti-auto" aria-hidden="true"><svg viewBox="0 0 16 16" width="15" height="15" fill="none" stroke="currentColor" stroke-width="1.4"><rect x="1.5" y="2.5" width="13" height="9" rx="1"/><path d="M5.5 13.5h5M8 11.5v2" stroke-linecap="round"/></svg></span>
      <span class="ti ti-light" aria-hidden="true"><svg viewBox="0 0 16 16" width="15" height="15" fill="none" stroke="currentColor" stroke-width="1.4"><circle cx="8" cy="8" r="3"/><path d="M8 1v1.5M8 13.5V15M1 8h1.5M13.5 8H15M2.9 2.9l1.1 1.1M12 12l1.1 1.1M13.1 2.9L12 4M4 12l-1.1 1.1" stroke-linecap="round"/></svg></span>
      <span class="ti ti-dark" aria-hidden="true"><svg viewBox="0 0 16 16" width="15" height="15" fill="none" stroke="currentColor" stroke-width="1.4"><path d="M13 9.8A5.6 5.6 0 0 1 6.2 3a5.6 5.6 0 1 0 6.8 6.8Z" stroke-linejoin="round"/></svg></span>
      <span class="tl tl-auto">跟随系统</span><span class="tl tl-light">亮色</span><span class="tl tl-dark">暗色</span>
    </button>
  </header>
  __PAGE_BODY__
</div>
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
    var page = {
      type: document.body.getAttribute("data-page") || "home",
      status: Number(document.body.getAttribute("data-status") || "0")
    };
    Object.defineProperty(window, "__SUBCONVERTER_GUARD_PAGE__", {
      value: Object.freeze(page),
      writable: false,
      configurable: false,
      enumerable: false
    });
    var badge = "background:#0961e8;color:#fff;font-weight:600;padding:2px 6px;border-radius:4px";
    var plain = "color:#6b7280";
    var label = "color:#9ca3af";
    var value = "color:#0961e8;text-decoration:underline";
    var versionLabel = info.version && info.version.charAt(0) === "v" ? info.version : "v" + (info.version || "__VERSION__");
    var commit = info.commit || "unknown";
    var branch = info.branch || "unknown";
    var release = info.release ? "release" : "development";
    console.log("%cSubconverter Guard%c " + versionLabel + " (" + commit + ") · " + release + " · " + (info.copyright || "__COPYRIGHT__"), badge, plain);
    console.log("%c说明%c " + (info.description || "") + " · 源码 " + (info.repository || ""), label, value);
    console.log("%c链接%c 文档 " + (info.docs || "") + " · 更新 " + (info.releases || "") + " · 反馈 " + (info.issues || ""), label, value);
    console.log("%c构建%c branch " + branch + " · " + (info.buildTime || "unknown") + " · 页面 " + page.type + " · HTTP " + page.status, label, plain);
    console.log("%c版本接口%c /version · /version.json · /humans.txt · 控制台输入 __SUBCONVERTER_GUARD_ATTRIBUTION__ 查看结构化项目信息。", label, value);
    var root = document.documentElement;
    var btn = document.getElementById("theme");
    if (btn) {
      var K = "scg.theme";
      function cur() {
        var t = root.getAttribute("data-theme");
        return (t === "light" || t === "dark") ? t : "auto";
      }
      btn.addEventListener("click", function () {
        var next = { auto: "light", light: "dark", dark: "auto" }[cur()];
        root.setAttribute("data-theme", next);
        try { localStorage.setItem(K, next); } catch (e) {}
      });
    }
    var entry = document.getElementById("entry-url");
    var copy = document.getElementById("copy");
    if (entry) {
      var base = location.origin + "/sub";
      entry.textContent = base;
      if (copy) {
        var copyLabel = document.getElementById("copy-label") || copy;
        function setCopyLabel(text) {
          if (copyLabel === copy) copy.textContent = text;
          else copyLabel.textContent = text;
        }
        var timer = null;
        function done() {
          setCopyLabel("已复制");
          copy.classList.add("done");
          if (timer) clearTimeout(timer);
          timer = setTimeout(function () {
            setCopyLabel("复制地址");
            copy.classList.remove("done");
          }, 1600);
        }
        copy.addEventListener("click", function () {
          var text = entry.textContent || base;
          function fallback() {
            try {
              var ta = document.createElement("textarea");
              ta.value = text;
              ta.setAttribute("readonly", "");
              ta.style.position = "fixed";
              ta.style.top = "-1000px";
              ta.style.opacity = "0";
              document.body.appendChild(ta);
              ta.select();
              var ok = document.execCommand("copy");
              document.body.removeChild(ta);
              if (ok) {
                done();
                return;
              }
            } catch (e) {}
            try {
              var range = document.createRange();
              range.selectNodeContents(entry);
              var sel = window.getSelection();
              sel.removeAllRanges();
              sel.addRange(range);
            } catch (e) {}
            setCopyLabel("请手动复制");
            copy.classList.add("done");
            if (timer) clearTimeout(timer);
            timer = setTimeout(function () {
              setCopyLabel("复制地址");
              copy.classList.remove("done");
            }, 2000);
          }
          if (navigator.clipboard && navigator.clipboard.writeText) {
            navigator.clipboard.writeText(text).then(done).catch(fallback);
          } else {
            fallback();
          }
        });
      }
    }
  })();
</script>
</body>
</html>"##;

fn public_version_label(version: &str) -> String {
    if version.starts_with('v') {
        version.to_string()
    } else {
        format!("v{version}")
    }
}

fn body_response(
    status: StatusCode,
    content_type: &'static str,
    body: String,
    head_only: bool,
    cache_control: &'static str,
) -> Response {
    let len = body.len();
    let payload = if head_only { String::new() } else { body };
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, content_type)
        .header(header::CONTENT_LENGTH, len)
        .header(header::CACHE_CONTROL, cache_control)
        .body(Body::from(payload))
        .unwrap()
}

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
        "description": PUBLIC_DESCRIPTION,
        "author": "geekMus",
        "copyright": public_copyright(),
        "repository": PUBLIC_REPOSITORY,
        "docs": PUBLIC_DOCS,
        "releases": PUBLIC_RELEASES,
        "issues": PUBLIC_ISSUES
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
        "/* TEAM */\n  维护者: geekMus\n  仓库: {}\n\n/* SITE */\n  名称: Subconverter Guard\n  版本: {}\n  提交: {}\n  分支: {}\n  构建时间: {}\n  版权: {}\n  说明: {}\n  文档: {}\n  更新记录: {}\n  问题反馈: {}\n",
        PUBLIC_REPOSITORY,
        env!("GUARD_VERSION"),
        env!("GUARD_BUILD_COMMIT"),
        env!("GUARD_BUILD_BRANCH"),
        env!("GUARD_BUILD_TIME"),
        public_copyright(),
        PUBLIC_DESCRIPTION,
        PUBLIC_DOCS,
        PUBLIC_RELEASES,
        PUBLIC_ISSUES,
    )
}

fn render_public_page(
    page_type: &str,
    status: u16,
    robots: &str,
    title: &str,
    body: &str,
) -> String {
    let version = env!("GUARD_VERSION");
    let version_label = public_version_label(version);
    let info_json = serde_json::to_string(&build_version_info())
        .unwrap_or_else(|_| "{}".into())
        .replace("</", "<\\/");
    let release = if env!("GUARD_VERSION_RELEASE") == "true" {
        "true"
    } else {
        "false"
    };
    let status_text = status.to_string();
    let copyright = public_copyright();
    PUBLIC_PAGE_TEMPLATE
        .replace("__ROBOTS__", robots)
        .replace("__COPYRIGHT__", &copyright)
        .replace("__PAGE_TITLE__", title)
        .replace("__PAGE_TYPE__", page_type)
        .replace("__STATUS__", &status_text)
        .replace("__DESCRIPTION__", PUBLIC_DESCRIPTION)
        .replace("__VERSION_INFO_JSON__", &info_json)
        .replace("__VERSION_LABEL__", &version_label)
        .replace("__VERSION__", version)
        .replace("__COMMIT__", env!("GUARD_BUILD_COMMIT"))
        .replace("__BRANCH__", env!("GUARD_BUILD_BRANCH"))
        .replace("__BUILD_TIME__", env!("GUARD_BUILD_TIME"))
        .replace("__RELEASE__", release)
        .replace("__PAGE_BODY__", body)
}

fn render_public_info_page() -> String {
    render_public_page(
        "home",
        200,
        "index,follow",
        "Subconverter Guard · 订阅转换网关",
        PUBLIC_HOME_BODY,
    )
}

fn render_public_error_page(status: StatusCode) -> String {
    let (heading, text) = match status {
        StatusCode::FORBIDDEN => (
            "该操作不对外开放",
            "该操作仅在受信的管理环境提供，公网入口不开放。返回首页可使用公开转换入口。",
        ),
        StatusCode::NOT_FOUND => (
            "这里没有页面",
            "请求的地址不存在，或只在内部管理端口提供。返回首页可使用公开转换入口。",
        ),
        _ => (
            "请求无法完成",
            "当前请求无法处理，请返回首页重试。",
        ),
    };
    let code = status.as_u16();
    let body = format!(
        r##"<main class="stage"><section class="error-panel anim"><div class="err-code">{code}</div><h1>{heading}</h1><p class="lede">{text}</p><a class="back-btn" href="/">返回首页</a></section></main>"##
    );
    let page_type = match status {
        StatusCode::FORBIDDEN => "forbidden",
        StatusCode::NOT_FOUND => "not-found",
        _ => "error",
    };
    let title = format!("{code} · Subconverter Guard");
    render_public_page(page_type, code, "noindex,follow", &title, &body)
}

fn wants_html(req: &Request<Body>) -> bool {
    if req.method() != Method::GET && req.method() != Method::HEAD {
        return false;
    }
    req.headers()
        .get(header::ACCEPT)
        .and_then(|value| value.to_str().ok())
        .map(|value| value.split(',').any(|part| part.trim().starts_with("text/html")))
        .unwrap_or(false)
}

fn public_error_response(req: &Request<Body>, status: StatusCode) -> Response {
    let head_only = req.method() == Method::HEAD;
    if wants_html(req) {
        let body = render_public_error_page(status);
        return body_response(
            status,
            "text/html; charset=utf-8",
            body,
            head_only,
            "no-store",
        );
    }
    let text = match status {
        StatusCode::FORBIDDEN => "Forbidden",
        StatusCode::NOT_FOUND => "Not Found",
        _ => "Request Failed",
    };
    body_response(
        status,
        "text/plain; charset=utf-8",
        text.to_string(),
        head_only,
        "no-store",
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
/// Every public response also carries the gateway version, commit and source attribution.
async fn public_cors_headers(mut res: Response) -> Response {
    let headers = res.headers_mut();
    headers
        .entry(header::ACCESS_CONTROL_ALLOW_ORIGIN)
        .or_insert(HeaderValue::from_static("*"));
    headers
        .entry(HeaderName::from_static("x-subconverter-guard-version"))
        .or_insert(HeaderValue::from_static(env!("GUARD_VERSION")));
    headers
        .entry(HeaderName::from_static("x-subconverter-guard-commit"))
        .or_insert(HeaderValue::from_static(env!("GUARD_BUILD_COMMIT")));
    headers
        .entry(HeaderName::from_static("x-subconverter-guard-source"))
        .or_insert(HeaderValue::from_static(PUBLIC_REPOSITORY));
    headers
        .entry(header::ACCESS_CONTROL_EXPOSE_HEADERS)
        .or_insert(HeaderValue::from_static(
            "X-Subconverter-Guard-Version, X-Subconverter-Guard-Commit, X-Subconverter-Guard-Source",
        ));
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
    let path = req.uri().path().trim().to_string();
    let query_raw = req.uri().query().unwrap_or("").trim().to_string();

    if is_blocked_public_admin_path(&path) {
        return public_error_response(&req, StatusCode::FORBIDDEN);
    }

    if path == "/" {
        if req.method() != Method::GET && req.method() != Method::HEAD {
            return public_error_response(&req, StatusCode::NOT_FOUND);
        }
        return body_response(
            StatusCode::OK,
            "text/html; charset=utf-8",
            render_public_info_page(),
            req.method() == Method::HEAD,
            "no-cache",
        );
    }

    if path == "/version.json" {
        if req.method() != Method::GET && req.method() != Method::HEAD {
            return public_error_response(&req, StatusCode::NOT_FOUND);
        }
        return body_response(
            StatusCode::OK,
            "application/json; charset=utf-8",
            render_public_version_json(),
            req.method() == Method::HEAD,
            "no-store",
        );
    }

    if path == "/humans.txt" {
        if req.method() != Method::GET && req.method() != Method::HEAD {
            return public_error_response(&req, StatusCode::NOT_FOUND);
        }
        return body_response(
            StatusCode::OK,
            "text/plain; charset=utf-8",
            render_public_humans_txt(),
            req.method() == Method::HEAD,
            "no-cache",
        );
    }

    if path == "/version" {
        if req.method() != Method::GET && req.method() != Method::HEAD {
            return public_error_response(&req, StatusCode::NOT_FOUND);
        }
        let settings = state.get_settings();
        let body = render_public_version(
            &settings.version_provider,
            &settings.version_prefix,
            &settings.version_suffix,
        );
        return body_response(
            StatusCode::OK,
            "text/plain; charset=utf-8",
            body,
            req.method() == Method::HEAD,
            "no-store",
        );
    }

    if req.method() == Method::OPTIONS {
        let Some(methods) = public_allowed_methods(&path) else {
            return public_error_response(&req, StatusCode::NOT_FOUND);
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

    public_error_response(&req, StatusCode::NOT_FOUND)
}

/// Admin listener fallback: serves the embedded web console or redirects to the Vite dev server.
async fn admin_fallback_handler(State(state): State<AppState>, req: Request<Body>) -> Response {
    let path = req.uri().path().to_string();
    let query_raw = req.uri().query().unwrap_or("").to_string();

    if path == "/admin/humans.txt" || path == "/humans.txt" {
        if req.method() != Method::GET && req.method() != Method::HEAD {
            return not_found();
        }
        return body_response(
            StatusCode::OK,
            "text/plain; charset=utf-8",
            render_public_humans_txt(),
            req.method() == Method::HEAD,
            "no-cache",
        );
    }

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
        .route("/api/admin/password", put(admin::change_password))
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
                axum_get(
                    |axum::extract::Query(q): axum::extract::Query<
                        std::collections::HashMap<String, String>,
                    >| async move {
                        if q.get("token").map(String::as_str) != Some("up-secret") {
                            return Response::builder()
                                .status(StatusCode::FORBIDDEN)
                                .header("content-type", "text/plain; charset=utf-8")
                                .body(Body::from("Unauthorized: missing upstream token"))
                                .unwrap();
                        }
                        Response::builder()
                            .status(StatusCode::OK)
                            .header("content-type", "text/plain; charset=utf-8")
                            .header(
                                "subscription-userinfo",
                                "upload=100; download=200; total=10000; expire=1893456000",
                            )
                            .body(Body::from("proxies:\n  - name: mock-node\n"))
                            .unwrap()
                    },
                ),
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
        assert_eq!(
            info_page.headers().get("x-subconverter-guard-version").unwrap(),
            env!("GUARD_VERSION")
        );
        assert_eq!(
            info_page.headers().get("x-subconverter-guard-commit").unwrap(),
            env!("GUARD_BUILD_COMMIT")
        );
        assert_eq!(
            info_page.headers().get("x-subconverter-guard-source").unwrap(),
            "https://github.com/geekMus/subconverter-guard"
        );
        assert_eq!(
            info_page
                .headers()
                .get(header::ACCESS_CONTROL_EXPOSE_HEADERS)
                .unwrap(),
            "X-Subconverter-Guard-Version, X-Subconverter-Guard-Commit, X-Subconverter-Guard-Source"
        );
        let info_html = info_page.text().await.unwrap();
        assert!(info_html.contains("Subconverter Guard"));
        assert!(info_html.contains(&public_copyright()));
        assert!(info_html.contains("https://github.com/geekMus/subconverter-guard"));
        assert!(info_html.contains(env!("GUARD_VERSION")));
        assert!(info_html.contains("class=\"repo\""));
        assert!(info_html.contains("id=\"theme\""));
        assert!(info_html.contains("id=\"entry-url\""));
        assert!(!info_html.contains("<h1"));
        assert!(!info_html.contains("class=\"foot"));
        assert!(!info_html.contains("class=\"quick"));
        assert!(info_html.contains("id=\"app-version-info\""));
        assert!(info_html.contains("name=\"build-commit\""));
        assert!(info_html.contains("name=\"build-time\""));
        assert!(info_html.contains("name=\"build-branch\""));
        assert!(info_html.contains("data-page=\"home\""));
        assert!(info_html.contains("id=\"entry-url\""));
        assert!(info_html.contains("__SUBCONVERTER_GUARD_ATTRIBUTION__"));
        assert!(info_html.contains("__SUBCONVERTER_GUARD_PAGE__"));
        assert!(!info_html.contains("__VERSION__"));
        assert!(!info_html.contains("__PAGE_BODY__"));
        assert!(!info_html.contains("__BRANCH__"));
        assert!(!info_html.contains("/api/admin"));
        let browser_404 = client
            .get(format!("{public_base}/admin"))
            .header(header::ACCEPT, "text/html")
            .send()
            .await
            .unwrap();
        assert_eq!(browser_404.status(), StatusCode::NOT_FOUND);
        assert_eq!(
            browser_404.headers().get(header::CONTENT_TYPE).unwrap(),
            "text/html; charset=utf-8"
        );
        let not_found_html = browser_404.text().await.unwrap();
        assert!(not_found_html.contains("data-page=\"not-found\""));
        assert!(not_found_html.contains("name=\"http-status\" content=\"404\""));
        assert!(not_found_html.contains(&public_copyright()));
        assert!(not_found_html.contains("id=\"app-version-info\""));
        assert!(not_found_html.contains("__SUBCONVERTER_GUARD_ATTRIBUTION__"));
        assert!(!not_found_html.contains("/api/admin"));
        let browser_403 = client
            .get(format!("{public_base}/readconf"))
            .header(header::ACCEPT, "text/html")
            .send()
            .await
            .unwrap();
        assert_eq!(browser_403.status(), StatusCode::FORBIDDEN);
        assert_eq!(
            browser_403.headers().get(header::CONTENT_TYPE).unwrap(),
            "text/html; charset=utf-8"
        );
        let forbidden_html = browser_403.text().await.unwrap();
        assert!(forbidden_html.contains("data-page=\"forbidden\""));
        assert!(forbidden_html.contains("name=\"http-status\" content=\"403\""));
        assert!(forbidden_html.contains(&public_copyright()));
        let plain_404 = client
            .get(format!("{public_base}/missing-page"))
            .send()
            .await
            .unwrap();
        assert_eq!(plain_404.status(), StatusCode::NOT_FOUND);
        assert_eq!(
            plain_404.headers().get(header::CONTENT_TYPE).unwrap(),
            "text/plain; charset=utf-8"
        );
        assert_eq!(plain_404.text().await.unwrap(), "Not Found");
        let head_page = client
            .head(format!("{public_base}/"))
            .header(header::ACCEPT, "text/html")
            .send()
            .await
            .unwrap();
        assert_eq!(head_page.status(), StatusCode::OK);
        assert_eq!(
            head_page.headers().get(header::CONTENT_TYPE).unwrap(),
            "text/html; charset=utf-8"
        );
        assert_eq!(head_page.text().await.unwrap(), "");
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
        assert_eq!(version_json["copyright"], json!(public_copyright()));
        let humans = client
            .get(format!("{public_base}/humans.txt"))
            .send()
            .await
            .unwrap();
        assert_eq!(humans.status(), 200);
        let humans_text = humans.text().await.unwrap();
        assert!(humans_text.contains(&public_copyright()));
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

        // Public listener: conversion entry points, project info page and /healthz only.
        let health_res = client
            .get(format!("{public_base}/healthz"))
            .send()
            .await
            .unwrap();
        assert_eq!(health_res.status(), StatusCode::OK);
        let health_json: serde_json::Value = health_res.json().await.unwrap();
        assert_eq!(health_json["ok"], true);
        assert_eq!(health_json["name"], "subconverter-guard");
        assert_eq!(health_json["version"], env!("GUARD_VERSION"));
        assert_eq!(health_json["commit"], env!("GUARD_BUILD_COMMIT"));
        assert_eq!(health_json["branch"], env!("GUARD_BUILD_BRANCH"));
        assert_eq!(health_json["copyright"], json!(public_copyright()));
        assert_eq!(
            health_json["repository"],
            "https://github.com/geekMus/subconverter-guard"
        );
        let public_info = client
            .get(format!("{public_base}/"))
            .send()
            .await
            .unwrap();
        assert_eq!(public_info.status(), StatusCode::OK);
        assert!(public_info.text().await.unwrap().contains(&public_copyright()));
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
        assert_eq!(sub.status(), StatusCode::BAD_GATEWAY);
        let sub_body = sub.text().await.unwrap();
        assert_eq!(sub_body, "Bad Gateway");
        assert!(!sub_body.contains("127.0.0.1"));
        assert!(!sub_body.contains("25500"));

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
        let home = render_public_info_page();
        assert!(home.contains("data-page=\"home\""));
        assert!(home.contains("id=\"entry-url\""));
        assert!(home.contains("name=\"build-branch\""));
        assert!(home.contains("__SUBCONVERTER_GUARD_PAGE__"));
        assert!(home.contains(&public_copyright()));
        assert!(!home.contains("__PAGE_BODY__"));
        assert!(!home.contains("__BRANCH__"));
        let not_found_page = render_public_error_page(StatusCode::NOT_FOUND);
        assert!(not_found_page.contains("404 · Subconverter Guard"));
        assert!(not_found_page.contains("data-page=\"not-found\""));
        assert!(not_found_page.contains("noindex,follow"));
        let forbidden_page = render_public_error_page(StatusCode::FORBIDDEN);
        assert!(forbidden_page.contains("data-page=\"forbidden\""));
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
    async fn admin_password_is_generated_when_not_configured_and_can_be_changed() {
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
        let initial_password = state
            .generated_admin_password()
            .expect("missing ADMIN_PASSWORD must generate a random admin password");
        assert_eq!(initial_password.len(), 24);
        assert!(initial_password.chars().all(|c| c.is_ascii_hexdigit()));
        assert!(state.verify_admin_password(&initial_password));
        assert!(!state.verify_admin_password("anything"));

        let (_public_base, admin_base) = spawn_dual(state).await;
        let client = Client::new();
        let denied = client
            .post(format!("{admin_base}/api/admin/login"))
            .json(&json!({ "password": "anything" }))
            .send()
            .await
            .unwrap();
        assert_eq!(denied.status(), StatusCode::UNAUTHORIZED);

        let login = client
            .post(format!("{admin_base}/api/admin/login"))
            .json(&json!({ "password": initial_password }))
            .send()
            .await
            .unwrap();
        assert_eq!(login.status(), StatusCode::OK);
        let old_cookie = login
            .headers()
            .get(header::SET_COOKIE)
            .unwrap()
            .to_str()
            .unwrap()
            .split(';')
            .next()
            .unwrap()
            .to_string();

        let weak = client
            .put(format!("{admin_base}/api/admin/password"))
            .header(header::COOKIE, &old_cookie)
            .json(&json!({ "currentPassword": initial_password, "newPassword": "short" }))
            .send()
            .await
            .unwrap();
        assert_eq!(weak.status(), StatusCode::BAD_REQUEST);

        let wrong_change = client
            .put(format!("{admin_base}/api/admin/password"))
            .header(header::COOKIE, &old_cookie)
            .json(&json!({ "currentPassword": "wrong", "newPassword": "new-admin-secret-123" }))
            .send()
            .await
            .unwrap();
        assert_eq!(wrong_change.status(), StatusCode::UNAUTHORIZED);

        let changed = client
            .put(format!("{admin_base}/api/admin/password"))
            .header(header::COOKIE, &old_cookie)
            .json(&json!({ "currentPassword": initial_password, "newPassword": "new-admin-secret-123" }))
            .send()
            .await
            .unwrap();
        assert_eq!(changed.status(), StatusCode::OK);
        let new_cookie = changed
            .headers()
            .get(header::SET_COOKIE)
            .unwrap()
            .to_str()
            .unwrap()
            .split(';')
            .next()
            .unwrap()
            .to_string();
        assert_ne!(old_cookie, new_cookie);
        assert_eq!(
            client
                .get(format!("{admin_base}/api/admin/stats"))
                .header(header::COOKIE, &old_cookie)
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            client
                .get(format!("{admin_base}/api/admin/stats"))
                .header(header::COOKIE, &new_cookie)
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::OK
        );
        let old_login = client
            .post(format!("{admin_base}/api/admin/login"))
            .json(&json!({ "password": initial_password }))
            .send()
            .await
            .unwrap();
        assert_eq!(old_login.status(), StatusCode::UNAUTHORIZED);
        let new_login = client
            .post(format!("{admin_base}/api/admin/login"))
            .json(&json!({ "password": "new-admin-secret-123" }))
            .send()
            .await
            .unwrap();
        assert_eq!(new_login.status(), StatusCode::OK);
    }

    #[test]
    fn persisted_admin_password_hash_overrides_env_after_restart() {
        let db_path = std::env::temp_dir().join(format!("scg-admin-pw-{}.db", crate::db::now_ms()));
        let db_path_str = db_path.to_string_lossy().to_string();

        let mut cfg = ServerConfig::from_env();
        cfg.host = "127.0.0.1".into();
        cfg.port = 0;
        cfg.admin_host = "127.0.0.1".into();
        cfg.admin_port = 0;
        cfg.db_path = db_path_str.clone();
        cfg.admin_password = None;
        cfg.upstream_url = "http://127.0.0.1:9".into();
        cfg.upstream_token = String::new();
        cfg.default_settings = RuntimeSettings {
            rate_limit_enabled: false,
            ..RuntimeSettings::default()
        };
        let state = AppState::new(cfg).unwrap();
        let generated = state.generated_admin_password().unwrap();
        assert!(state.verify_admin_password(&generated));
        state.update_admin_password("persisted-secret-123").unwrap();
        drop(state);

        let mut cfg2 = ServerConfig::from_env();
        cfg2.host = "127.0.0.1".into();
        cfg2.port = 0;
        cfg2.admin_host = "127.0.0.1".into();
        cfg2.admin_port = 0;
        cfg2.db_path = db_path_str;
        cfg2.admin_password = Some("env-password-123".into());
        cfg2.upstream_url = "http://127.0.0.1:9".into();
        cfg2.upstream_token = String::new();
        cfg2.default_settings = RuntimeSettings {
            rate_limit_enabled: false,
            ..RuntimeSettings::default()
        };
        let state2 = AppState::new(cfg2).unwrap();
        assert!(state2.generated_admin_password().is_none());
        assert!(state2.verify_admin_password("persisted-secret-123"));
        assert!(!state2.verify_admin_password("env-password-123"));
        assert!(!state2.verify_admin_password(&generated));
        drop(state2);
        let _ = std::fs::remove_file(&db_path);
    }
}
