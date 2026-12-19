use std::net::SocketAddr;
use std::sync::atomic::AtomicU64;
use std::sync::{Arc, RwLock};
use std::time::Duration;

use axum::body::Body;
use axum::extract::{ConnectInfo, State};
use axum::http::{header, HeaderMap, HeaderName, HeaderValue, Method, Request, StatusCode};
use axum::middleware::{Next, map_response};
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
                let _ = state.db.cleanup_expired_remember_tokens();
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
    // Public/admin health probes only need a liveness signal; no build or host metadata.
    body_response(
        StatusCode::OK,
        "application/json; charset=utf-8",
        "{\"ok\":true}\n".into(),
        false,
        "no-store",
    )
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
  <meta name="color-scheme" content="light dark" />
  <meta name="robots" content="__ROBOTS__" />
  <meta name="theme-color" media="(prefers-color-scheme: light)" content="#f2f5fa" />
  <meta name="theme-color" media="(prefers-color-scheme: dark)" content="#070d16" />
  <title>__PAGE_TITLE__</title>
  <link rel="icon" href="data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='32' height='32' viewBox='0 0 32 32'%3E%3Crect width='32' height='32' rx='9' fill='%230961e8'/%3E%3Cpath fill='%23fff' fill-rule='evenodd' d='M12.94 6.01 Q13.91 5.71 14.03 4.42 L14.1 3.61 Q14.22 2.31 15.52 2.31 L16.48 2.31 Q17.78 2.31 17.9 3.61 L17.97 4.42 Q18.09 5.71 19.06 6.01 L19.06 6.01 Q20.02 6.3 20.91 6.77 L20.91 6.77 Q21.8 7.24 22.8 6.41 L23.42 5.9 Q24.42 5.07 25.34 5.99 L26.01 6.66 Q26.93 7.58 26.1 8.58 L25.59 9.2 Q24.76 10.2 25.23 11.09 L25.23 11.09 Q25.7 11.98 25.99 12.94 L25.99 12.94 Q26.29 13.91 27.58 14.03 L28.39 14.1 Q29.69 14.22 29.69 15.52 L29.69 16.48 Q29.69 17.78 28.39 17.9 L27.58 17.97 Q26.29 18.09 25.99 19.06 L25.99 19.06 Q25.7 20.02 25.23 20.91 L25.23 20.91 Q24.76 21.8 25.59 22.8 L26.1 23.42 Q26.93 24.42 26.01 25.34 L25.34 26.01 Q24.42 26.93 23.42 26.1 L22.8 25.59 Q21.8 24.76 20.91 25.23 L20.91 25.23 Q20.02 25.7 19.06 25.99 L19.06 25.99 Q18.09 26.29 17.97 27.58 L17.9 28.39 Q17.78 29.69 16.48 29.69 L15.52 29.69 Q14.22 29.69 14.1 28.39 L14.03 27.58 Q13.91 26.29 12.94 25.99 L12.94 25.99 Q11.98 25.7 11.09 25.23 L11.09 25.23 Q10.2 24.76 9.2 25.59 L8.58 26.1 Q7.58 26.93 6.66 26.01 L5.99 25.34 Q5.07 24.42 5.9 23.42 L6.41 22.8 Q7.24 21.8 6.77 20.91 L6.77 20.91 Q6.3 20.02 6.01 19.06 L6.01 19.06 Q5.71 18.09 4.42 17.97 L3.61 17.9 Q2.31 17.78 2.31 16.48 L2.31 15.52 Q2.31 14.22 3.61 14.1 L4.42 14.03 Q5.71 13.91 6.01 12.94 L6.01 12.94 Q6.3 11.98 6.77 11.09 L6.77 11.09 Q7.24 10.2 6.41 9.2 L5.9 8.58 Q5.07 7.58 5.99 6.66 L6.66 5.99 Q7.58 5.07 8.58 5.9 L9.2 6.41 Q10.2 7.24 11.09 6.77 L11.09 6.77 Q11.98 6.3 12.94 6.01 Z M10.6 11.7L17.6 11.7L17.6 9.7L21.8 13L17.6 16.3L17.6 14.3L10.6 14.3Z M21.4 17.7L14.4 17.7L14.4 15.7L10.2 19L14.4 22.3L14.4 20.3L21.4 20.3Z'/%3E%3C/svg%3E" />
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
    .brand-sub { font-size: 11px; font-weight: 600; letter-spacing: .02em; color: var(--muted); white-space: nowrap; }
    .top-sp { flex: 1 1 auto; }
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
      .brand-sub { display: none; }
      .top { gap: 8px; }
      #theme { height: 38px; padding: 0 11px; font-size: 12px; }
    }
  </style>
</head>
<body>
<div class="shell">
  <div class="ambient" aria-hidden="true"><span class="halo halo-a"></span><span class="halo halo-b"></span><span class="ring"></span></div>
  <header class="top">
    <a class="home" href="/" title="回到首页" aria-label="Subconverter 首页">
      <span class="mark" aria-hidden="true"><svg viewBox="0 0 32 32" fill="currentColor"><path fill-rule="evenodd" d="M12.94 6.01 Q13.91 5.71 14.03 4.42 L14.1 3.61 Q14.22 2.31 15.52 2.31 L16.48 2.31 Q17.78 2.31 17.9 3.61 L17.97 4.42 Q18.09 5.71 19.06 6.01 L19.06 6.01 Q20.02 6.3 20.91 6.77 L20.91 6.77 Q21.8 7.24 22.8 6.41 L23.42 5.9 Q24.42 5.07 25.34 5.99 L26.01 6.66 Q26.93 7.58 26.1 8.58 L25.59 9.2 Q24.76 10.2 25.23 11.09 L25.23 11.09 Q25.7 11.98 25.99 12.94 L25.99 12.94 Q26.29 13.91 27.58 14.03 L28.39 14.1 Q29.69 14.22 29.69 15.52 L29.69 16.48 Q29.69 17.78 28.39 17.9 L27.58 17.97 Q26.29 18.09 25.99 19.06 L25.99 19.06 Q25.7 20.02 25.23 20.91 L25.23 20.91 Q24.76 21.8 25.59 22.8 L26.1 23.42 Q26.93 24.42 26.01 25.34 L25.34 26.01 Q24.42 26.93 23.42 26.1 L22.8 25.59 Q21.8 24.76 20.91 25.23 L20.91 25.23 Q20.02 25.7 19.06 25.99 L19.06 25.99 Q18.09 26.29 17.97 27.58 L17.9 28.39 Q17.78 29.69 16.48 29.69 L15.52 29.69 Q14.22 29.69 14.1 28.39 L14.03 27.58 Q13.91 26.29 12.94 25.99 L12.94 25.99 Q11.98 25.7 11.09 25.23 L11.09 25.23 Q10.2 24.76 9.2 25.59 L8.58 26.1 Q7.58 26.93 6.66 26.01 L5.99 25.34 Q5.07 24.42 5.9 23.42 L6.41 22.8 Q7.24 21.8 6.77 20.91 L6.77 20.91 Q6.3 20.02 6.01 19.06 L6.01 19.06 Q5.71 18.09 4.42 17.97 L3.61 17.9 Q2.31 17.78 2.31 16.48 L2.31 15.52 Q2.31 14.22 3.61 14.1 L4.42 14.03 Q5.71 13.91 6.01 12.94 L6.01 12.94 Q6.3 11.98 6.77 11.09 L6.77 11.09 Q7.24 10.2 6.41 9.2 L5.9 8.58 Q5.07 7.58 5.99 6.66 L6.66 5.99 Q7.58 5.07 8.58 5.9 L9.2 6.41 Q10.2 7.24 11.09 6.77 L11.09 6.77 Q11.98 6.3 12.94 6.01 Z M10.6 11.7L17.6 11.7L17.6 9.7L21.8 13L17.6 16.3L17.6 14.3L10.6 14.3Z M21.4 17.7L14.4 17.7L14.4 15.7L10.2 19L14.4 22.3L14.4 20.3L21.4 20.3Z"/></svg></span>
      <span class="brand">Subconverter</span>
      <span class="brand-sub">订阅转换防护</span>
    </a>
    <span class="top-sp"></span>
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

fn render_public_page(robots: &str, title: &str, body: &str) -> String {
    PUBLIC_PAGE_TEMPLATE
        .replace("__ROBOTS__", robots)
        .replace("__PAGE_TITLE__", title)
        .replace("__PAGE_BODY__", body)
}

fn render_public_info_page() -> String {
    render_public_page("index,follow", "Subconverter · 订阅转换防护", PUBLIC_HOME_BODY)
}

fn render_public_error_page(status: StatusCode) -> String {
    let (heading, _) = match status {
        StatusCode::FORBIDDEN => ("禁止访问", "Forbidden"),
        StatusCode::NOT_FOUND => ("页面不存在", "Not Found"),
        StatusCode::METHOD_NOT_ALLOWED => ("请求不受支持", "Method Not Allowed"),
        _ => ("请求失败", "Request Failed"),
    };
    let code = status.as_u16();
    let body = format!(
        r##"<main class="stage"><section class="error-panel anim"><div class="err-code">{code}</div><h1>{heading}</h1><a class="back-btn" href="/">返回首页</a></section></main>"##
    );
    let title = format!("{code} · Subconverter");
    render_public_page("noindex,nofollow", &title, &body)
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
        StatusCode::METHOD_NOT_ALLOWED => "Method Not Allowed",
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

const CSP_PUBLIC: &str = "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data:; base-uri 'none'; frame-ancestors 'none'; form-action 'none'";
const CSP_ADMIN: &str = "default-src 'self'; script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; font-src 'self' data:; connect-src 'self'; frame-ancestors 'none'; base-uri 'self'; form-action 'self'";

fn apply_security_headers(headers: &mut HeaderMap, admin: bool) {
    headers
        .entry(HeaderName::from_static("x-content-type-options"))
        .or_insert(HeaderValue::from_static("nosniff"));
    headers
        .entry(HeaderName::from_static("x-frame-options"))
        .or_insert(HeaderValue::from_static("DENY"));
    headers
        .entry(HeaderName::from_static("referrer-policy"))
        .or_insert(HeaderValue::from_static("no-referrer"));
    headers
        .entry(HeaderName::from_static("permissions-policy"))
        .or_insert(HeaderValue::from_static("camera=(), microphone=(), geolocation=()"));
    headers
        .entry(HeaderName::from_static("cross-origin-opener-policy"))
        .or_insert(HeaderValue::from_static("same-origin"));
    headers
        .entry(header::CONTENT_SECURITY_POLICY)
        .or_insert(HeaderValue::from_static(if admin { CSP_ADMIN } else { CSP_PUBLIC }));
    if admin {
        headers
            .entry(HeaderName::from_static("x-robots-tag"))
            .or_insert(HeaderValue::from_static("noindex, nofollow, noarchive"));
    }
}

/// Original subconverter sends `Access-Control-Allow-Origin: *` on public responses.
/// No build metadata or custom headers are exposed.
async fn public_cors_headers(mut res: Response) -> Response {
    let headers = res.headers_mut();
    headers
        .entry(header::ACCESS_CONTROL_ALLOW_ORIGIN)
        .or_insert(HeaderValue::from_static("*"));
    apply_security_headers(headers, false);
    res
}

async fn admin_security_headers(req: Request<Body>, next: Next) -> Response {
    let is_api = req.uri().path().starts_with("/api/");
    let mut res = next.run(req).await;
    let headers = res.headers_mut();
    apply_security_headers(headers, true);
    if is_api {
        headers
            .entry(header::CACHE_CONTROL)
            .or_insert(HeaderValue::from_static("no-store"));
    }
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
        let mut res = Response::builder()
            .status(StatusCode::OK)
            .body(Body::empty())
            .unwrap();
        res.headers_mut().insert(
            header::ACCESS_CONTROL_ALLOW_METHODS,
            HeaderValue::from_static(methods),
        );
        res.headers_mut().insert(
            header::ACCESS_CONTROL_ALLOW_HEADERS,
            HeaderValue::from_static("Accept, Content-Type, Authorization"),
        );
        res.headers_mut().insert(
            header::ACCESS_CONTROL_MAX_AGE,
            HeaderValue::from_static("600"),
        );
        return res;
    }

    if is_guarded_path(&path) {
        let method = req.method().clone();
        let allowed = public_allowed_methods(&path).unwrap_or("");
        let method_allowed = match method {
            Method::GET => allowed.contains("GET"),
            Method::HEAD => allowed.contains("HEAD"),
            _ => false,
        };
        if !method_allowed {
            let mut res = public_error_response(&req, StatusCode::METHOD_NOT_ALLOWED);
            if let Ok(value) = HeaderValue::from_str(allowed) {
                res.headers_mut().insert(header::ALLOW, value);
            }
            return res;
        }
        let headers = req.headers().clone();
        let client_ip = resolve_client_ip(
            &headers,
            Some(addr.ip()),
            state.config.trust_proxy,
            &state.config.trusted_proxies,
        );
        // Guarded public endpoints are read-only (GET/HEAD); never buffer client bodies.
        return handle_guarded_proxy(
            &state,
            method,
            &path,
            &query_raw,
            &headers,
            Vec::new(),
            client_ip,
        )
        .await;
    }

    public_error_response(&req, StatusCode::NOT_FOUND)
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
    let protected_routes: Router<AppState> = Router::new()
        .route("/metrics", get(admin::metrics))
        .route(
            "/api/admin/password",
            put(admin::change_password),
        )
        .route("/api/admin/stats", get(admin::stats))
        .route("/api/admin/events", get(admin::events))
        .route(
            "/api/admin/logs",
            get(admin::list_logs).delete(admin::delete_logs),
        )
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
        .route(
            "/api/admin/subscriptions",
            get(admin::list_subscriptions_handler),
        )
        .route(
            "/api/admin/convert-test",
            post(admin::convert_test_handler),
        )
        .route(
            "/api/admin/config/export",
            get(admin::export_config_handler),
        )
        .route(
            "/api/admin/config/import",
            post(admin::import_config_handler),
        )
        .route(
            "/api/admin/backups",
            get(admin::list_backups_handler).post(admin::create_backup_handler),
        )
        .route("/api/admin/alerts/test", post(admin::test_alert_handler))
        .route_layer(axum::middleware::from_fn_with_state(
            state.clone(),
            admin::require_admin_auth,
        ));

    Router::new()
        .route("/healthz", get(healthz))
        .route("/api/admin/me", get(admin::me))
        .route("/api/admin/login", post(admin::login))
        .route("/api/admin/logout", post(admin::logout))
        .merge(protected_routes)
        .fallback(admin_fallback_handler)
        .layer(axum::middleware::from_fn(admin_security_headers))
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
        assert!(ui_res.text().await.unwrap().contains("<title>Subconverter · 订阅转换防护后台</title>"));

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
            info_page.headers().get(header::ACCESS_CONTROL_ALLOW_ORIGIN).unwrap(),
            "*"
        );
        assert!(info_page.headers().get("x-subconverter-guard-version").is_none());
        assert!(info_page.headers().get("x-subconverter-guard-commit").is_none());
        assert!(info_page.headers().get("x-subconverter-guard-source").is_none());
        assert!(info_page.headers().get(header::ACCESS_CONTROL_EXPOSE_HEADERS).is_none());
        assert_eq!(info_page.headers().get("x-content-type-options").unwrap(), "nosniff");
        assert_eq!(info_page.headers().get("x-frame-options").unwrap(), "DENY");
        assert!(info_page.headers().get("content-security-policy").is_some());
        let info_html = info_page.text().await.unwrap();
        assert!(info_html.contains("<title>Subconverter · 订阅转换防护</title>"));
        assert!(info_html.contains("订阅转换防护"));
        assert!(!info_html.contains("github.com/geekMus"));
        assert!(!info_html.contains("class=\"repo\""));
        assert!(info_html.contains("id=\"theme\""));
        assert!(info_html.contains("id=\"entry-url\""));
        assert!(!info_html.contains("<h1"));
        assert!(!info_html.contains("class=\"foot"));
        assert!(!info_html.contains("class=\"quick"));
        assert!(!info_html.contains("app-version-info"));
        assert!(!info_html.contains("build-commit"));
        assert!(!info_html.contains("build-time"));
        assert!(!info_html.contains("build-branch"));
        assert!(!info_html.contains("data-page="));
        assert!(!info_html.contains("__SUBCONVERTER_GUARD"));
        assert!(!info_html.contains(env!("GUARD_VERSION")));
        assert!(!info_html.contains(env!("GUARD_BUILD_COMMIT")));
        assert!(!info_html.contains("humans.txt"));
        assert!(!info_html.contains("version.json"));
        assert!(!info_html.contains("console.log"));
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
        assert!(not_found_html.contains("404 · Subconverter"));
        assert!(not_found_html.contains("页面不存在"));
        assert!(not_found_html.contains("noindex,nofollow"));
        assert!(!not_found_html.contains("app-version-info"));
        assert!(!not_found_html.contains("__SUBCONVERTER_GUARD"));
        assert!(!not_found_html.contains("内部管理端口"));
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
        assert!(forbidden_html.contains("403 · Subconverter"));
        assert!(forbidden_html.contains("禁止访问"));
        assert!(!forbidden_html.contains("app-version-info"));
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
        for removed in ["/version.json", "/humans.txt"] {
            let res = client
                .get(format!("{public_base}{removed}"))
                .send()
                .await
                .unwrap();
            assert_eq!(res.status(), StatusCode::NOT_FOUND, "{removed} must not be exposed");
        }
        let method_not_allowed = client
            .post(format!("{public_base}/sub?target=clash&url=https%3A%2F%2Fexample.com"))
            .send()
            .await
            .unwrap();
        assert_eq!(method_not_allowed.status(), StatusCode::METHOD_NOT_ALLOWED);
        assert_eq!(method_not_allowed.headers().get(header::ALLOW).unwrap(), "GET,HEAD");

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
        assert!(me_authed.get("buildCommit").is_none());
        assert!(me_authed.get("buildBranch").is_none());
        assert!(me_authed.get("buildTime").is_none());
        assert!(me_authed.get("release").is_none());
        assert!(me_authed.get("version").is_some());
        // Admin API responses must not be cached by browsers/proxies.
        let me_headers = client
            .get(format!("{admin_base}/api/admin/me"))
            .header(header::COOKIE, &cookie_pair)
            .send()
            .await
            .unwrap();
        assert_eq!(me_headers.headers().get(header::CACHE_CONTROL).unwrap(), "no-store");
        assert_eq!(me_headers.headers().get("x-content-type-options").unwrap(), "nosniff");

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
        assert_eq!(logs.items[0].response_kind.as_deref(), Some("subscription"));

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
        assert_eq!(health_json, json!({ "ok": true }));
        let public_info = client
            .get(format!("{public_base}/"))
            .send()
            .await
            .unwrap();
        assert_eq!(public_info.status(), StatusCode::OK);
        let public_html = public_info.text().await.unwrap();
        assert!(public_html.contains("<title>Subconverter · 订阅转换防护</title>"));
        assert!(!public_html.contains(env!("GUARD_VERSION")));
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
        assert!(ui.text().await.unwrap().contains("<title>Subconverter · 订阅转换防护后台</title>"));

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
        // Auth must run before body extractors: incomplete bodies from
        // unauthenticated callers get 401 rather than 422 validation errors.
        for (method, path) in [
            (reqwest::Method::PUT, "/api/admin/password"),
            (reqwest::Method::POST, "/api/admin/convert-test"),
            (reqwest::Method::POST, "/api/admin/config/import"),
            (reqwest::Method::POST, "/api/admin/backends"),
        ] {
            let res = client
                .request(method, format!("{admin_base}{path}"))
                .json(&json!({}))
                .send()
                .await
                .unwrap();
            assert_eq!(
                res.status(),
                StatusCode::UNAUTHORIZED,
                "auth must run before body validation for {path}"
            );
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
        assert!(home.contains("<title>Subconverter · 订阅转换防护</title>"));
        assert!(home.contains("id=\"entry-url\""));
        assert!(!home.contains("class=\"repo\""));
        assert!(!home.contains("github.com/geekMus"));
        assert!(!home.contains("app-version-info"));
        assert!(!home.contains("build-commit"));
        assert!(!home.contains(env!("GUARD_VERSION")));
        assert!(!home.contains("humans.txt"));
        assert!(!home.contains("version.json"));
        assert!(!home.contains("__PAGE_BODY__"));
        let not_found_page = render_public_error_page(StatusCode::NOT_FOUND);
        assert!(not_found_page.contains("404 · Subconverter"));
        assert!(not_found_page.contains("页面不存在"));
        assert!(not_found_page.contains("noindex,nofollow"));
        assert!(!not_found_page.contains("内部管理端口"));
        let forbidden_page = render_public_error_page(StatusCode::FORBIDDEN);
        assert!(forbidden_page.contains("禁止访问"));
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

    #[tokio::test]
    async fn remember_login_persists_renews_and_revokes() {
        let db_path = std::env::temp_dir().join(format!("scg-remember-{}.db", crate::db::now_ms()));
        let db_path_str = db_path.to_string_lossy().to_string();
        let make_cfg = |path: String| {
            let mut cfg = ServerConfig::from_env();
            cfg.host = "127.0.0.1".into();
            cfg.port = 0;
            cfg.admin_host = "127.0.0.1".into();
            cfg.admin_port = 0;
            cfg.admin_password = Some("remember-secret".into());
            cfg.session_ttl_hours = 1;
            cfg.db_path = path;
            cfg.upstream_url = "http://127.0.0.1:9".into();
            cfg.upstream_token = String::new();
            cfg.dev_frontend_url = None;
            cfg.default_settings = RuntimeSettings {
                rate_limit_enabled: false,
                ..RuntimeSettings::default()
            };
            cfg
        };

        let state = AppState::new(make_cfg(db_path_str.clone())).unwrap();
        let (_public_base, admin_base) = spawn_dual(state).await;
        let client = Client::new();

        let login = client
            .post(format!("{admin_base}/api/admin/login"))
            .json(&json!({ "password": "remember-secret", "remember": true }))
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
        assert!(
            set_cookie.contains("Max-Age=2592000"),
            "remember cookie should live 30 days: {set_cookie}"
        );
        let cookie_pair = set_cookie.split(';').next().unwrap().to_string();
        let token = cookie_pair
            .strip_prefix("sg_session=")
            .unwrap()
            .to_string();
        let first_json: serde_json::Value = login.json().await.unwrap();
        let first_expires = first_json["expiresAt"].as_i64().unwrap();
        assert!(first_expires > crate::db::now_ms() + 29 * 86_400_000);

        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        let me = client
            .get(format!("{admin_base}/api/admin/me"))
            .header(header::COOKIE, &cookie_pair)
            .send()
            .await
            .unwrap();
        assert_eq!(me.status(), StatusCode::OK);
        let renewed_cookie = me
            .headers()
            .get(header::SET_COOKIE)
            .and_then(|value| value.to_str().ok())
            .unwrap_or("")
            .to_string();
        assert!(
            renewed_cookie.contains("Max-Age=2592000"),
            "sliding renewal should reissue a 30-day cookie: {renewed_cookie}"
        );
        let me_json: serde_json::Value = me.json().await.unwrap();
        assert_eq!(me_json["authenticated"], true);
        let renewed_expires = me_json["expiresAt"].as_i64().unwrap();
        assert!(
            renewed_expires > first_expires,
            "visit should extend expiry: {first_expires} -> {renewed_expires}"
        );

        // Simulate a process restart with the same database: memory sessions are gone,
        // so authentication must fall back to the persisted remember token.
        let state2 = AppState::new(make_cfg(db_path_str.clone())).unwrap();
        let (_public_base2, admin_base2) = spawn_dual(state2).await;
        let me_after_restart = client
            .get(format!("{admin_base2}/api/admin/me"))
            .header(header::COOKIE, &cookie_pair)
            .send()
            .await
            .unwrap();
        assert_eq!(me_after_restart.status(), StatusCode::OK);
        let restarted_json: serde_json::Value = me_after_restart.json().await.unwrap();
        assert_eq!(restarted_json["authenticated"], true);
        let stats = client
            .get(format!("{admin_base2}/api/admin/stats"))
            .header(header::COOKIE, &cookie_pair)
            .send()
            .await
            .unwrap();
        assert_eq!(stats.status(), StatusCode::OK);

        // Logout removes the remember token from memory and SQLite.
        let logout = client
            .post(format!("{admin_base2}/api/admin/logout"))
            .header(header::COOKIE, &cookie_pair)
            .send()
            .await
            .unwrap();
        assert_eq!(logout.status(), StatusCode::OK);
        let db = crate::db::GuardDatabase::open(&db_path_str).unwrap();
        assert!(
            db.validate_remember_token(&crate::auth::sha256_hex(&token))
                .is_none()
        );
        let after_logout: serde_json::Value = client
            .get(format!("{admin_base2}/api/admin/me"))
            .header(header::COOKIE, &cookie_pair)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(after_logout["authenticated"], false);

        // Without remember, the cookie keeps the configured short session TTL.
        let short_login = client
            .post(format!("{admin_base2}/api/admin/login"))
            .json(&json!({ "password": "remember-secret" }))
            .send()
            .await
            .unwrap();
        assert_eq!(short_login.status(), StatusCode::OK);
        let short_cookie = short_login
            .headers()
            .get(header::SET_COOKIE)
            .unwrap()
            .to_str()
            .unwrap()
            .to_string();
        assert!(short_cookie.contains("Max-Age=3600"), "{short_cookie}");

        // Changing the admin password revokes every persisted remember token,
        // while a freshly issued cookie keeps the remembered 30-day behavior.
        let remember_login2 = client
            .post(format!("{admin_base2}/api/admin/login"))
            .json(&json!({ "password": "remember-secret", "remember": true }))
            .send()
            .await
            .unwrap();
        assert_eq!(remember_login2.status(), StatusCode::OK);
        let cookie2 = remember_login2
            .headers()
            .get(header::SET_COOKIE)
            .unwrap()
            .to_str()
            .unwrap()
            .split(';')
            .next()
            .unwrap()
            .to_string();
        let token2 = cookie2
            .strip_prefix("sg_session=")
            .unwrap()
            .to_string();
        let changed = client
            .put(format!("{admin_base2}/api/admin/password"))
            .header(header::COOKIE, &cookie2)
            .json(&json!({
                "currentPassword": "remember-secret",
                "newPassword": "remember-new-secret-123"
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(changed.status(), StatusCode::OK);
        let changed_cookie_header = changed
            .headers()
            .get(header::SET_COOKIE)
            .unwrap()
            .to_str()
            .unwrap()
            .to_string();
        assert!(
            changed_cookie_header.contains("Max-Age=2592000"),
            "password change should preserve remember mode: {changed_cookie_header}"
        );
        let rotated_cookie = changed_cookie_header.split(';').next().unwrap().to_string();
        assert_ne!(cookie2, rotated_cookie);
        assert!(
            db.validate_remember_token(&crate::auth::sha256_hex(&token2))
                .is_none()
        );
        assert_eq!(
            client
                .get(format!("{admin_base2}/api/admin/stats"))
                .header(header::COOKIE, &cookie2)
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            client
                .get(format!("{admin_base2}/api/admin/stats"))
                .header(header::COOKIE, &rotated_cookie)
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::OK
        );

        let _ = std::fs::remove_file(&db_path);
    }
}
