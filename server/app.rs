use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use axum::body::Body;
use axum::extract::{ConnectInfo, State};
use axum::http::{header, HeaderMap, HeaderName, HeaderValue, Method, Request, StatusCode};
use axum::middleware::{Next, map_response};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{get, patch, post, put};
use axum::Router;
use reqwest::Client;
use tokio::sync::broadcast;

use crate::admin;
use crate::alert::{AlertManager, AlertSettings};
use crate::assets::serve_admin_asset;
use crate::auth::{AdminCredential, SessionStore, generate_admin_password, hash_secret};
use crate::cache::ResponseCache;
use crate::config::ServerConfig;
use crate::db::GuardDatabase;
use crate::geo::IpGeoResolver;
use crate::guard::GuardEngine;
use crate::ip::{parse_trusted_proxies, resolve_client_ip};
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
    pub empty_nodes_retries_total: AtomicU64,
    pub latency_buckets: [AtomicU64; 9],
    pub latency_sum_ms: AtomicU64,
    pub latency_count: AtomicU64,
}

impl Metrics {
    pub fn observe_latency(&self, latency_ms: u64) {
        const BOUNDS: [u64; 8] = [50, 100, 250, 500, 1000, 2500, 5000, 10000];
        let index = BOUNDS
            .iter()
            .position(|bound| latency_ms <= *bound)
            .unwrap_or(BOUNDS.len());
        self.latency_buckets[index].fetch_add(1, Ordering::Relaxed);
        self.latency_sum_ms.fetch_add(latency_ms, Ordering::Relaxed);
        self.latency_count.fetch_add(1, Ordering::Relaxed);
    }
}

#[derive(Clone)]
pub struct AppState {
    pub config: Arc<ServerConfig>,
    pub db: Arc<GuardDatabase>,
    pub guard: Arc<GuardEngine>,
    pub http: Client,
    pub geo: Arc<IpGeoResolver>,
    pub log_tx: broadcast::Sender<RequestLogRecord>,
    pub pool: Arc<BackendPool>,
    pub cache: Arc<ResponseCache>,
    pub alerts: Arc<AlertManager>,
    pub started_at: Instant,
    pub metrics: Arc<Metrics>,
    pub sessions: Arc<SessionStore>,
    pub converters: Arc<crate::converters::ConverterService>,
    admin_auth: Arc<RwLock<AdminCredential>>,
    generated_admin_password: Option<String>,
    settings: Arc<RwLock<RuntimeSettings>>,
    pending_totp: Arc<Mutex<Option<String>>>,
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
        let geo = Arc::new(IpGeoResolver::new(db.clone(), http.clone()));
        let saved_alert = db
            .get_app_setting(crate::alert::ALERT_SETTINGS_KEY)
            .and_then(|raw| serde_json::from_str::<AlertSettings>(&raw).ok());
        let initial_alert = saved_alert
            .or_else(|| AlertSettings::from_config(&config))
            .unwrap_or_else(|| AlertSettings::disabled_default(&config));
        let alerts = AlertManager::new(http.clone(), initial_alert);
        let total_timeout = config.upstream_timeout_ms.clamp(1_000, 300_000);
        let default_routing = RoutingSettings {
            total_timeout_ms: total_timeout,
            attempt_timeout_ms: (total_timeout / 2).clamp(500, 10_000),
            ..RoutingSettings::default()
        }
        .normalized();
        let routing = db.load_routing(&default_routing);
        crate::converters::reconcile_process_instances(&config, &db);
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
            Some(alerts.clone()),
        ));

        Ok(Self {
            config: Arc::new(config),
            db,
            guard,
            http,
            geo,
            log_tx,
            pool,
            cache: Arc::new(ResponseCache::new()),
            alerts,
            started_at: Instant::now(),
            metrics: Arc::new(Metrics::default()),
            sessions: Arc::new(SessionStore::new()),
            converters: Arc::new(crate::converters::ConverterService::new()),
            admin_auth: Arc::new(RwLock::new(admin_auth)),
            generated_admin_password,
            settings: Arc::new(RwLock::new(initial_settings)),
            pending_totp: Arc::new(Mutex::new(None)),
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

    pub fn admin_password_needs_rehash(&self) -> bool {
        self.admin_auth
            .read()
            .map(|credential| match &*credential {
                AdminCredential::Hashed(stored) => {
                    crate::auth::is_legacy_secret_hash(stored)
                }
                AdminCredential::Plain(_) => false,
            })
            .unwrap_or(false)
    }

    pub fn load_totp_secret(&self) -> Option<String> {
        let stored = self.db.get_app_setting("adminTotpSecret")?;
        let secret = crate::upstream::decrypt_token(&stored, self.config.secret_key.as_deref());
        (!secret.is_empty()).then_some(secret)
    }

    pub fn totp_enabled(&self) -> bool {
        self.load_totp_secret().is_some()
    }

    pub fn save_totp_secret(&self, secret_hex: &str) -> rusqlite::Result<()> {
        let stored = crate::upstream::encrypt_token(secret_hex, self.config.secret_key.as_deref());
        self.db.set_app_setting("adminTotpSecret", &stored)
    }

    pub fn clear_totp_secret(&self) -> rusqlite::Result<()> {
        self.set_pending_totp_secret(None);
        self.db.delete_app_setting("adminTotpSecret")
    }

    pub fn pending_totp_secret(&self) -> Option<String> {
        self.pending_totp
            .lock()
            .ok()
            .and_then(|guard| guard.clone())
    }

    pub fn set_pending_totp_secret(&self, secret: Option<String>) {
        if let Ok(mut guard) = self.pending_totp.lock() {
            *guard = secret;
        }
    }

    pub fn verify_totp_now(&self, code: &str) -> bool {
        let Some(secret) = self.load_totp_secret() else {
            return false;
        };
        crate::auth::verify_totp_code(&secret, code, (crate::db::now_ms() / 1000) as u64)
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
                let _ = state.db.prune_snapshots(
                    settings.snapshot_retention_days,
                    settings.snapshot_max_count,
                    settings.snapshot_max_total_mb.saturating_mul(1024 * 1024),
                );
                let _ = state.db.prune_audit(5000);
                let db = state.db.clone();
                let _ = tokio::task::spawn_blocking(move || {
                    db.reclaim_space_if_needed(8 * 1024 * 1024)
                })
                .await;
                state.guard.prune_memory_buckets();
                state.sessions.cleanup();
                let _ = state.db.cleanup_expired_remember_tokens();
            }
        })
    }

    /// Periodically probe every backend's /version endpoint and keep runtime
    /// health/version/latency data fresh.
    pub fn spawn_converter_task(&self) -> tokio::task::JoinHandle<()> {
        let state = self.clone();
        tokio::spawn(async move {
            loop {
                let interval_sec = state.config.converter_auto_update_check_sec.max(10);
                crate::converters::auto_update_sweep(&state).await;
                tokio::time::sleep(Duration::from_secs(interval_sec)).await;
            }
        })
    }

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
fn render_public_version(provider: &str) -> String {
    let version = env!("SUBGATE_VERSION");
    let provider = provider.trim();
    if provider.is_empty() {
        format!("subgate v{version}\n")
    } else {
        format!("subgate v{version} provided by {provider}\n")
    }
}

/// Public homepage content: entry endpoint plus a concise built-in usage guide.
const PUBLIC_HOME_BODY: &str = r##"<main class="stage home">
  <div class="content">
    <section class="entry-panel anim">
      <div class="entry-intro">
        <h2 class="entry-title">订阅转换入口</h2>
        <p class="entry-desc">复制入口地址，按下方说明拼接你的订阅链接即可使用。</p>
      </div>
      <div class="endpoint-row">
        <code id="entry-url" class="endpoint" aria-label="订阅转换入口地址">/sub</code>
        <button id="copy" type="button" aria-live="polite">
          <svg viewBox="0 0 16 16" width="15" height="15" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="5.5" y="5.5" width="8" height="8" rx="1.6"/><path d="M10.5 5.5V4.2A1.7 1.7 0 0 0 8.8 2.5H4.2A1.7 1.7 0 0 0 2.5 4.2v4.6a1.7 1.7 0 0 0 1.7 1.7h1.3"/></svg>
          <span id="copy-label">复制地址</span>
        </button>
      </div>
    </section>

    <section id="usage-guide" class="guide-grid anim" aria-label="使用说明">
      <article class="guide-card">
        <div class="guide-head">
          <span class="step-badge" aria-hidden="true">1</span>
          <h2>怎么拼 URL</h2>
        </div>
        <ol class="steps">
          <li>复制上方入口地址，在后面追加 <code class="k">?target=clash&amp;url=...</code>。</li>
          <li><code class="k">target</code> 填输出格式，<code class="k">url</code> 填你的订阅地址。</li>
          <li>把整个订阅地址做 URL 编码后作为 <code class="k">url</code> 的值；多个地址用 <code class="k">|</code> 分隔。</li>
        </ol>
        <div class="example">
          <div class="example-head">
            <span>转换地址示例</span>
            <button id="copy-example" type="button" class="copy-mini" aria-live="polite"><span id="copy-example-label">复制示例</span></button>
          </div>
          <code id="example-url" aria-label="转换地址示例">http://127.0.0.1:27100/sub?target=clash&amp;url=https%3A%2F%2Fexample.com%2Fsub</code>
        </div>
      </article>

      <article class="guide-card">
        <div class="guide-head">
          <span class="step-badge" aria-hidden="true">2</span>
          <h2>常用参数</h2>
        </div>
        <dl class="params">
          <div class="param">
            <dt><code class="k">target</code></dt>
            <dd><span class="req">必填</span> · 输出格式：clash、clashr、surge、v2ray、singbox、quan、mixed</dd>
          </div>
          <div class="param">
            <dt><code class="k">url</code></dt>
            <dd><span class="req">必填</span> · 你的订阅地址，整体需要 URL 编码；多个地址用 <code class="k">|</code> 分隔</dd>
          </div>
          <div class="param">
            <dt><code class="k">config</code></dt>
            <dd><span class="opt">可选</span> · 远程规则或配置地址</dd>
          </div>
        </dl>
        <p class="tip">提示：如果订阅地址自身带有 <code class="k">?</code> 或 <code class="k">&amp;</code>，整段做 URL 编码后再拼接，可避免参数被截断。</p>
      </article>
    </section>
  </div>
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
  <meta name="theme-color" media="(prefers-color-scheme: light)" content="#f1f3f8" />
  <meta name="theme-color" media="(prefers-color-scheme: dark)" content="#0a0a0a" />
  <title>__PAGE_TITLE__</title>
  <link rel="icon" href="data:image/png;base64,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" />
  <script>
    (function () {
      var root = document.documentElement;
      var t = "auto";
      try { var s = localStorage.getItem("sg_theme"); if (s === "light" || s === "dark") t = s; } catch (e) {}
      root.setAttribute("data-theme", t);
    })();
  </script>
  <style>
    *, *::before, *::after { box-sizing: border-box; }
    :root {
      color-scheme: light;
      --bg: #f1f3f8;
      --card: #ffffff;
      --field: #ffffff;
      --ink: #0b1220;
      --ink-2: #445166;
      --muted: #7b899d;
      --accent: #2563eb;
      --accent-ink: #ffffff;
      --line: #dfe5ef;
      --line-strong: #c6d0de;
      --shadow: 0 1px 2px rgba(15, 23, 42, .05), 0 12px 32px -20px rgba(15, 23, 42, .24);
      --card-shadow: 0 1px 2px rgba(15, 23, 42, .04);
      --teal: #0e9384;
      --teal-soft: rgba(14, 147, 132, .10);
      --accent-soft: rgba(37, 99, 235, .08);
    }
    @media (prefers-color-scheme: dark) {
      :root:not([data-theme="light"]) {
        color-scheme: dark;
        --bg: #0a0a0a;
        --card: #121212;
        --field: #121212;
        --ink: #f2f2f2;
        --ink-2: #b0b0b0;
        --muted: #808080;
        --accent: #3f70ca;
        --accent-ink: #ffffff;
        --line: #272727;
        --line-strong: #3b3b3b;
        --shadow: 0 2px 8px rgba(0, 0, 0, .5), 0 20px 48px -28px rgba(0, 0, 0, .95);
        --card-shadow: 0 1px 2px rgba(0, 0, 0, .4);
        --teal: #4fb3a6;
        --teal-soft: rgba(79, 179, 166, .12);
        --accent-soft: rgba(74, 112, 192, .18);
      }
    }
    :root[data-theme="dark"] {
      color-scheme: dark;
      --bg: #0a0a0a;
      --card: #121212;
      --field: #121212;
      --ink: #f2f2f2;
      --ink-2: #b0b0b0;
      --muted: #808080;
      --accent: #3f70ca;
      --accent-ink: #ffffff;
      --line: #272727;
      --line-strong: #3b3b3b;
      --shadow: 0 2px 8px rgba(0, 0, 0, .5), 0 20px 48px -28px rgba(0, 0, 0, .95);
      --card-shadow: 0 1px 2px rgba(0, 0, 0, .4);
      --teal: #4fb3a6;
      --teal-soft: rgba(79, 179, 166, .12);
      --accent-soft: rgba(74, 112, 192, .18);
    }
    :root[data-theme="light"] { color-scheme: light; }
    html { -webkit-text-size-adjust: 100%; text-size-adjust: 100%; }
    body {
      margin: 0;
      min-height: 100svh;
      background: var(--bg);
      color: var(--ink);
      font: 400 14px/1.5 -apple-system, BlinkMacSystemFont, "Segoe UI", "PingFang SC", "Hiragino Sans GB", "Microsoft YaHei", "Noto Sans SC", sans-serif;
      -webkit-font-smoothing: antialiased;
      text-rendering: optimizeLegibility;
    }
    .shell {
      position: relative;
      z-index: 1;
      display: flex;
      flex-direction: column;
      min-height: 100svh;
      max-width: 940px;
      margin: 0 auto;
      padding: 0 clamp(16px, 4vw, 40px) 32px;
    }
    .top { display: flex; align-items: center; gap: 10px; height: 56px; flex: 0 0 auto; }
    .home { display: inline-flex; align-items: center; gap: 8px; color: inherit; text-decoration: none; padding: 2px 4px; margin: -2px -4px; }
    .home:hover .brand { color: var(--accent); }
    .mark { width: 30px; height: 30px; flex: 0 0 auto; border-radius: 9px; overflow: hidden; background: #0b837a; display: block; }
    .mark img { width: 100%; height: 100%; display: block; object-fit: cover; }
    .brand { font-size: 14px; font-weight: 650; letter-spacing: -.02em; color: var(--ink); transition: color .15s ease; white-space: nowrap; }
    .top-sp { flex: 1 1 auto; }
    #theme {
      display: inline-flex; align-items: center; justify-content: center; gap: 5px;
      height: 30px; padding: 0 9px; border: 1px solid var(--line); border-radius: 6px;
      background: var(--card); color: var(--ink-2); font: inherit; font-size: 12px; cursor: pointer;
      transition: background-color .15s ease, color .15s ease, border-color .15s ease;
    }
    #theme:hover { background: var(--bg); color: var(--ink); border-color: var(--line-strong); }
    .ti { display: none; line-height: 0; }
    .tl { display: none; }
    :root[data-theme="auto"] .ti-auto, :root[data-theme="auto"] .tl-auto { display: inline-flex; }
    :root[data-theme="light"] .ti-light, :root[data-theme="light"] .tl-light { display: inline-flex; }
    :root[data-theme="dark"] .ti-dark, :root[data-theme="dark"] .tl-dark { display: inline-flex; }
    .stage { flex: 1 1 auto; display: flex; align-items: center; justify-content: center; padding: 24px 0 48px; }
    .stage.home { align-items: flex-start; padding: clamp(24px, 6vh, 56px) 0 48px; }
    .content { display: flex; flex-direction: column; gap: 12px; width: min(860px, 100%); }
    .entry-panel {
      width: 100%;
      padding: 14px;
      border: 1px solid var(--line);
      border-top: 2px solid var(--teal);
      border-radius: 12px;
      background: var(--card);
      box-shadow: var(--shadow);
    }
    .entry-intro { display: flex; flex-direction: column; gap: 3px; margin-bottom: 10px; }
    .entry-title { margin: 0; color: var(--ink); font-size: 15px; font-weight: 650; letter-spacing: -.01em; }
    .entry-desc { margin: 0; color: var(--ink-2); font-size: 12px; line-height: 1.5; }
    .endpoint-row { display: flex; align-items: center; gap: 8px; }
    .endpoint {
      display: flex; align-items: center; flex: 1 1 auto; min-width: 0; height: 40px; padding: 0 12px;
      border: 1px solid var(--line); border-radius: 6px; background: var(--field); color: var(--ink);
      font-family: ui-monospace, "SF Mono", Menlo, Consolas, monospace; font-size: 12.5px;
      white-space: nowrap; overflow: hidden; text-overflow: ellipsis; user-select: all;
    }
    #copy {
      display: inline-flex; align-items: center; justify-content: center; gap: 6px;
      height: 40px; padding: 0 15px; border: 0; border-radius: 6px;
      background: var(--accent); color: var(--accent-ink); font: inherit; font-size: 12.5px; font-weight: 600;
      white-space: nowrap; cursor: pointer; transition: filter .15s ease;
    }
    #copy:hover { filter: brightness(1.06); }
    #copy:active { transform: translateY(1px); }
    #copy.done { filter: saturate(.85); }
    .guide-grid { display: grid; grid-template-columns: minmax(0, 1.15fr) minmax(0, 1fr); gap: 12px; }
    .guide-card {
      min-width: 0; padding: 16px; border: 1px solid var(--line); border-radius: 12px;
      background: var(--card); box-shadow: var(--card-shadow);
    }
    .guide-head { display: flex; align-items: center; gap: 8px; margin-bottom: 12px; }
    .guide-head h2 { margin: 0; color: var(--ink); font-size: 13.5px; font-weight: 650; }
    .step-badge {
      display: inline-grid; flex: none; place-items: center; width: 24px; height: 24px;
      border-radius: 7px; background: var(--teal-soft); color: var(--teal);
      font-family: ui-monospace, "SF Mono", Menlo, Consolas, monospace; font-size: 11px; font-weight: 700;
    }
    .steps { display: flex; flex-direction: column; gap: 8px; margin: 0; padding: 0; list-style: none; counter-reset: step; }
    .steps li { position: relative; padding-left: 24px; color: var(--ink-2); font-size: 12px; line-height: 1.65; }
    .steps li::before {
      counter-increment: step; content: counter(step); position: absolute; top: 2px; left: 0;
      display: grid; place-items: center; width: 17px; height: 17px; border-radius: 999px;
      background: var(--teal-soft); color: var(--teal); font-family: ui-monospace, "SF Mono", Menlo, Consolas, monospace;
      font-size: 10px; font-weight: 700; line-height: 1;
    }
    .k {
      padding: 1px 4px; border: 1px solid var(--line); border-radius: 4px; background: var(--bg);
      color: var(--ink); font-family: ui-monospace, "SF Mono", Menlo, Consolas, monospace;
      font-size: 11px; line-height: 1.45; white-space: nowrap;
    }
    .example { margin-top: 12px; border: 1px solid var(--line); border-radius: 9px; background: var(--bg); overflow: hidden; }
    .example-head {
      display: flex; align-items: center; justify-content: space-between; gap: 8px;
      padding: 6px 8px 6px 10px; border-bottom: 1px solid var(--line); color: var(--muted); font-size: 11px;
    }
    .copy-mini {
      padding: 3px 6px; border: 0; border-radius: 5px; background: transparent; color: var(--accent);
      font: inherit; font-size: 11.5px; font-weight: 600; cursor: pointer;
      transition: background-color .15s ease, color .15s ease;
    }
    .copy-mini:hover { background: var(--accent-soft); }
    .copy-mini.done { color: var(--teal); }
    #example-url {
      display: block; padding: 10px 11px; color: var(--ink);
      font-family: ui-monospace, "SF Mono", Menlo, Consolas, monospace; font-size: 11.5px;
      line-height: 1.65; word-break: break-all; user-select: all;
    }
    .params { display: flex; flex-direction: column; margin: 0; }
    .param {
      display: grid; grid-template-columns: 68px minmax(0, 1fr); gap: 10px;
      padding: 9px 0; border-top: 1px solid var(--line); font-size: 12px; line-height: 1.55;
    }
    .param:first-child { padding-top: 0; border-top: 0; }
    .param:last-child { padding-bottom: 0; }
    .param dt, .param dd { margin: 0; }
    .param dt { padding-top: 1px; }
    .param dd { color: var(--ink-2); }
    .req { color: var(--ink); font-weight: 600; }
    .opt { color: var(--muted); font-weight: 500; }
    .tip {
      margin: 12px 0 0; padding: 8px 10px; border-radius: 8px;
      background: var(--teal-soft); color: var(--ink-2); font-size: 11.5px; line-height: 1.6;
    }
    .error-panel {
      display: flex; flex-direction: column; align-items: center; gap: 8px;
      width: min(420px, 100%); padding: 28px 24px; text-align: center;
      border: 1px solid var(--line); border-radius: 10px; background: var(--card); box-shadow: var(--shadow);
    }
    .err-code { font-family: ui-monospace, "SF Mono", Menlo, Consolas, monospace; font-size: 40px; font-weight: 700; letter-spacing: -.04em; line-height: 1; color: var(--ink); }
    .error-panel h1 { margin: 0; font-size: 15px; font-weight: 600; color: var(--ink-2); }
    .back-btn {
      display: inline-flex; align-items: center; justify-content: center; height: 34px; padding: 0 14px; margin-top: 6px;
      border-radius: 6px; background: var(--accent); color: var(--accent-ink); font-size: 12.5px; font-weight: 600;
      text-decoration: none; transition: filter .15s ease;
    }
    .back-btn:hover { filter: brightness(1.06); text-decoration: none; }
    a:focus-visible, button:focus-visible { outline: 2px solid var(--accent); outline-offset: 2px; }
    ::selection { background: var(--accent); color: var(--accent-ink); }
    @media (prefers-reduced-motion: reduce) {
      * { animation: none !important; transition: none !important; }
    }
    @media (max-width: 760px) {
      .guide-grid { grid-template-columns: minmax(0, 1fr); }
    }
    @media (max-width: 620px) {
      .stage.home { padding-top: 16px; }
      .endpoint-row { flex-direction: column; align-items: stretch; }
      .endpoint { height: 40px; font-size: 12px; }
      #copy { width: 100%; height: 40px; }
      .entry-panel { padding: 12px; }
      .guide-card { padding: 14px; }
      .param { grid-template-columns: 60px minmax(0, 1fr); gap: 8px; }
      .error-panel { padding: 24px 18px; }
    }
    @media (max-width: 420px) {
      .shell { padding-left: 16px; padding-right: 16px; }
      .brand { font-size: 13.5px; }
      .top { gap: 8px; }
      #theme { width: 30px; padding: 0; }
      #theme .tl { display: none !important; }
    }
  </style>
</head>
<body>
<div class="shell">
  <header class="top">
    <a class="home" href="/" title="回到首页" aria-label="Subgate 首页">
      <span class="mark" aria-hidden="true"><img src="data:image/png;base64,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" alt="" width="30" height="30" draggable="false" /></span>
      <span class="brand">Subgate</span>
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
      var K = "sg_theme";
      function cur() {
        var t = root.getAttribute("data-theme");
        return (t === "light" || t === "dark") ? t : "auto";
      }
      btn.addEventListener("click", function () {
        // 与后台主题偏好保持一致：localStorage 使用 system / light / dark。
        var next = { auto: "light", light: "dark", dark: "system" }[cur()];
        root.setAttribute("data-theme", next === "system" ? "auto" : next);
        try { localStorage.setItem(K, next); } catch (e) {}
      });
    }
    function bindCopy(button, source, labelId, idleLabel) {
      if (!button || !source) return;
      var label = labelId ? document.getElementById(labelId) : null;
      if (!label) label = button;
      var timer = null;
      function setLabel(text) {
        if (label === button) button.textContent = text;
        else label.textContent = text;
      }
      function reset() {
        setLabel(idleLabel);
        button.classList.remove("done");
      }
      function done(text, ms) {
        setLabel(text);
        button.classList.add("done");
        if (timer) clearTimeout(timer);
        timer = setTimeout(reset, ms);
      }
      button.addEventListener("click", function () {
        var text = source.textContent || "";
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
              done("已复制", 1600);
              return;
            }
          } catch (e) {}
          try {
            var range = document.createRange();
            range.selectNodeContents(source);
            var sel = window.getSelection();
            sel.removeAllRanges();
            sel.addRange(range);
          } catch (e) {}
          done("请手动复制", 2000);
        }
        if (navigator.clipboard && navigator.clipboard.writeText) {
          navigator.clipboard.writeText(text).then(function () {
            done("已复制", 1600);
          }).catch(fallback);
        } else {
          fallback();
        }
      });
    }
    var base = location.origin + "/sub";
    var entry = document.getElementById("entry-url");
    if (entry) {
      entry.textContent = base;
      bindCopy(document.getElementById("copy"), entry, "copy-label", "复制地址");
    }
    var example = document.getElementById("example-url");
    if (example) {
      example.textContent = base + "?target=clash&url=" + encodeURIComponent("https://example.com/sub");
      bindCopy(document.getElementById("copy-example"), example, "copy-example-label", "复制示例");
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
    render_public_page("index,follow", "Subgate · 订阅转换防护", PUBLIC_HOME_BODY)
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
    let title = format!("{code} · Subgate");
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
const CSP_ADMIN: &str = "default-src 'self'; script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; font-src 'self' data:; connect-src 'self' https://cdn.jsdelivr.net https://raw.githubusercontent.com; frame-src https://sub.geekmus.com https://cdn.jsdelivr.net; frame-ancestors 'none'; base-uri 'self'; form-action 'self'";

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
        let body = render_public_version(&settings.version_provider);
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
        let settings = state.get_settings();
        let trusted_proxies = parse_trusted_proxies(&settings.trusted_proxies).unwrap_or_default();
        let client_ip = resolve_client_ip(
            &headers,
            Some(addr.ip()),
            settings.trust_proxy,
            &trusted_proxies,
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
        let accept_gzip = req
            .headers()
            .get(header::ACCEPT_ENCODING)
            .and_then(|value| value.to_str().ok())
            .is_some_and(|value| value.to_ascii_lowercase().contains("gzip"));
        return serve_admin_asset(&path, accept_gzip);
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
            .body(Body::from("subgate admin"))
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
        .route("/api/admin/storage", get(admin::storage_overview))
        .route("/api/admin/storage/cleanup", post(admin::cleanup_storage))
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
        .route("/api/admin/security/totp", get(admin::totp_status_handler))
        .route(
            "/api/admin/security/totp/setup",
            post(admin::totp_setup_handler),
        )
        .route(
            "/api/admin/security/totp/enable",
            post(admin::totp_enable_handler),
        )
        .route(
            "/api/admin/security/totp/disable",
            post(admin::totp_disable_handler),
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
            "/api/admin/backends/{id}/capabilities/probe",
            post(admin::probe_backend_capabilities_handler),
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
            "/api/admin/routing/simulate",
            post(admin::simulate_route_handler),
        )
        .route(
            "/api/admin/backends/weight-suggestions",
            get(crate::converters::weight_suggestions_handler),
        )
        .route(
            "/api/admin/converters/catalog",
            get(crate::converters::catalog_handler),
        )
        .route(
            "/api/admin/converters/settings",
            get(crate::converters::get_settings_handler).put(crate::converters::save_settings_handler),
        )
        .route(
            "/api/admin/converters/settings/test",
            post(crate::converters::test_settings_handler),
        )
        .route(
            "/api/admin/converters/docker/networks",
            get(crate::converters::docker_networks_handler),
        )
        .route(
            "/api/admin/converters",
            get(crate::converters::list_instances_handler).post(crate::converters::install_instance_handler),
        )
        .route(
            "/api/admin/converters/auto-update/run",
            post(crate::converters::auto_update_sweep_handler),
        )
        .route(
            "/api/admin/converters/{id}",
            get(crate::converters::get_instance_handler)
                .patch(crate::converters::patch_instance_handler)
                .delete(crate::converters::delete_instance_handler),
        )
        .route(
            "/api/admin/converters/{id}/start",
            post(crate::converters::start_instance_handler),
        )
        .route(
            "/api/admin/converters/{id}/stop",
            post(crate::converters::stop_instance_handler),
        )
        .route(
            "/api/admin/converters/{id}/restart",
            post(crate::converters::restart_instance_handler),
        )
        .route(
            "/api/admin/converters/{id}/check-update",
            post(crate::converters::check_update_handler),
        )
        .route(
            "/api/admin/converters/{id}/update",
            post(crate::converters::update_instance_handler),
        )
        .route(
            "/api/admin/converters/{id}/rollback",
            post(crate::converters::rollback_instance_handler),
        )
        .route(
            "/api/admin/converters/{id}/logs",
            get(crate::converters::logs_instance_handler),
        )
        .route(
            "/api/admin/converters/{id}/bind-backend",
            post(crate::converters::bind_backend_handler),
        )
        .route(
            "/api/admin/cache",
            get(admin::get_cache_handler).delete(admin::purge_cache_handler),
        )
        .route(
            "/api/admin/audit/export",
            get(admin::export_audit_logs_handler),
        )
        .route("/api/admin/audit", get(admin::list_audit_handler))
        .route(
            "/api/admin/subscriptions/export",
            get(admin::export_subscriptions_handler),
        )
        .route(
            "/api/admin/subscriptions",
            get(admin::list_subscriptions_handler),
        )
        .route(
            "/api/admin/subscriptions/{sub_id}/snapshots",
            get(admin::list_subscription_snapshots_handler),
        )
        .route(
            "/api/admin/subscription-snapshots",
            get(admin::list_recent_snapshots_handler),
        )
        .route(
            "/api/admin/subscription-snapshots/{id}",
            get(admin::get_snapshot_detail_handler).delete(admin::delete_snapshot_handler),
        )
        .route(
            "/api/admin/subscription-snapshots/{id}/download",
            get(admin::download_snapshot_handler),
        )
        .route(
            "/api/admin/subscription-snapshots/{id}/diff",
            get(admin::snapshot_diff_handler),
        )
        .route("/api/admin/ip-geo", get(admin::ip_geo_handler))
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
            "/api/admin/alerts/settings",
            get(admin::get_alert_settings_handler).put(admin::save_alert_settings_handler),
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
    use serde_json::json;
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
                        if q.get("simulate").map(String::as_str) == Some("other") {
                            return Response::builder()
                                .status(StatusCode::OK)
                                .header("content-type", "text/html; charset=utf-8")
                                .body(Body::from("<!doctype html><html><body>Not a subscription</body></html>"))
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
        assert!(ui_res.text().await.unwrap().contains("<title>Subgate · 订阅转换防护后台</title>"));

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
        assert!(info_page.headers().get("x-subgate-version").is_none());
        assert!(info_page.headers().get("x-subgate-commit").is_none());
        assert!(info_page.headers().get("x-subgate-source").is_none());
        assert!(info_page.headers().get(header::ACCESS_CONTROL_EXPOSE_HEADERS).is_none());
        assert_eq!(info_page.headers().get("x-content-type-options").unwrap(), "nosniff");
        assert_eq!(info_page.headers().get("x-frame-options").unwrap(), "DENY");
        assert!(info_page.headers().get("content-security-policy").is_some());
        let info_html = info_page.text().await.unwrap();
        assert!(info_html.contains("<title>Subgate · 订阅转换防护</title>"));
        assert!(info_html.contains("订阅转换防护"));
        assert!(!info_html.contains("github.com/geekMus"));
        assert!(!info_html.contains("class=\"repo\""));
        assert!(info_html.contains("id=\"theme\""));
        assert!(info_html.contains("id=\"entry-url\""));
        assert!(info_html.contains("id=\"usage-guide\""));
        assert!(info_html.contains("id=\"example-url\""));
        assert!(info_html.contains("id=\"copy-example\""));
        assert!(info_html.contains("怎么拼 URL"));
        assert!(info_html.contains("URL 编码"));
        assert!(!info_html.contains("<h1"));
        assert!(!info_html.contains("class=\"foot"));
        assert!(!info_html.contains("class=\"quick"));
        assert!(!info_html.contains("app-version-info"));
        assert!(!info_html.contains("build-commit"));
        assert!(!info_html.contains("build-time"));
        assert!(!info_html.contains("build-branch"));
        assert!(!info_html.contains("data-page="));
        assert!(!info_html.contains("__SUBCONVERTER_GUARD"));
        assert!(!info_html.contains(env!("SUBGATE_VERSION")));
        assert!(!info_html.contains(env!("SUBGATE_BUILD_COMMIT")));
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
        assert!(not_found_html.contains("404 · Subgate"));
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
        assert!(forbidden_html.contains("403 · Subgate"));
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
                "subgate v{} provided by mus\n",
                env!("SUBGATE_VERSION")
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
        assert_eq!(me_authed["version"], env!("SUBGATE_VERSION"));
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
        settings_json["trustProxy"] = json!(true);
        settings_json["trustedProxies"] = json!("not-an-ip");
        let bad_trusted = client
            .put(format!("{admin_base}/api/admin/settings"))
            .header(header::COOKIE, &cookie_pair)
            .json(&settings_json)
            .send()
            .await
            .unwrap();
        assert_eq!(bad_trusted.status(), StatusCode::BAD_REQUEST);
        settings_json["trustedProxies"] = json!("127.0.0.1, 10.0.0.0/8,127.0.0.1");
        let normalized_trusted = client
            .put(format!("{admin_base}/api/admin/settings"))
            .header(header::COOKIE, &cookie_pair)
            .json(&settings_json)
            .send()
            .await
            .unwrap();
        assert_eq!(normalized_trusted.status(), StatusCode::OK);
        let normalized_trusted_json: serde_json::Value = normalized_trusted.json().await.unwrap();
        assert_eq!(normalized_trusted_json["trustProxy"], json!(true));
        assert_eq!(
            normalized_trusted_json["trustedProxies"],
            json!("127.0.0.1,10.0.0.0/8")
        );
        settings_json["trustProxy"] = json!(false);
        settings_json["trustedProxies"] = json!("127.0.0.1,::1,10.0.0.0/8,172.16.0.0/12,192.168.0.0/16");
        settings_json["versionProvider"] = json!("integration-provider");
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
                "subgate v{} provided by integration-provider\n",
                env!("SUBGATE_VERSION")
            )
        );
        settings_json["versionProvider"] = json!("");
        let saved_default = client
            .put(format!("{admin_base}/api/admin/settings"))
            .header(header::COOKIE, &cookie_pair)
            .json(&settings_json)
            .send()
            .await
            .unwrap();
        assert_eq!(saved_default.status(), 200);
        let default_version = client
            .get(format!("{public_base}/version"))
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap();
        assert_eq!(
            default_version,
            format!("subgate v{}\n", env!("SUBGATE_VERSION"))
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
        assert_eq!(logs.items[0].node_count, Some(1));
        let log_detail_text = client
            .get(format!("{admin_base}/api/admin/logs/{}", logs.items[0].id))
            .header(header::COOKIE, &cookie_pair)
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap();
        let log_detail: RequestLogRecord = serde_json::from_str(&log_detail_text).unwrap();
        assert_eq!(log_detail.node_count, Some(1));

        let csv_export = client
            .get(format!(
                "{admin_base}/api/admin/logs/export?format=csv&subId=user_token_99"
            ))
            .header(header::COOKIE, &cookie_pair)
            .send()
            .await
            .unwrap();
        assert_eq!(csv_export.status(), 200);
        let csv_body = csv_export.text().await.unwrap();
        assert!(csv_body.lines().next().unwrap().contains("node_count"));
        assert!(csv_body.contains("user_token_99"));
        let json_export: Vec<RequestLogRecord> = client
            .get(format!(
                "{admin_base}/api/admin/logs/export?format=json&subId=user_token_99"
            ))
            .header(header::COOKIE, &cookie_pair)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(json_export.len(), 1);
        assert_eq!(json_export[0].node_count, Some(1));

        // 5b. Non-subscription responses never record subscription identity or analytics.
        let encoded_non_sub =
            "https%3A%2F%2Fairport.example.com%2Fsub%3Ftoken%3Dnot_a_subscription_token";
        let non_sub_res = client
            .get(format!(
                "{public_base}/sub?target=clash&simulate=other&url={encoded_non_sub}"
            ))
            .send()
            .await
            .unwrap();
        assert_eq!(non_sub_res.status(), 200);
        let non_sub_logs_text = client
            .get(format!(
                "{admin_base}/api/admin/logs?q=not_a_subscription_token"
            ))
            .header(header::COOKIE, &cookie_pair)
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap();
        let non_sub_logs: PaginatedResponse<RequestLogRecord> =
            serde_json::from_str(&non_sub_logs_text).unwrap();
        assert_eq!(non_sub_logs.total, 1);
        assert_eq!(non_sub_logs.items[0].response_kind.as_deref(), Some("other"));
        assert_eq!(non_sub_logs.items[0].node_count, None);
        assert!(non_sub_logs.items[0].query_raw.contains("not_a_subscription_token"));
        assert!(non_sub_logs.items[0].sub_urls.is_empty());
        assert!(non_sub_logs.items[0].sub_domains.is_empty());
        assert!(non_sub_logs.items[0].sub_ids.is_empty());
        assert!(non_sub_logs.items[0].userinfo.is_none());

        let subs_text = client
            .get(format!("{admin_base}/api/admin/subscriptions?hours=24"))
            .header(header::COOKIE, &cookie_pair)
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap();
        let subs: Vec<serde_json::Value> = serde_json::from_str(&subs_text).unwrap();
        assert_eq!(subs.len(), 1);
        assert_eq!(subs[0]["subId"], "user_token_99");
        assert_eq!(subs[0]["nodeCount"], 1);
        assert_eq!(subs[0]["latestLogId"], logs.items[0].id);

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
        assert_eq!(stats.total_requests, 3);
        assert_eq!(stats.blocked_requests, 1);
        assert_eq!(stats.top_sub_ids.len(), 1);
        assert_eq!(stats.top_sub_ids[0].value, "user_token_99");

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

        // 10. Storage overview and cleanup endpoints
        let unauth_storage = client
            .get(format!("{admin_base}/api/admin/storage"))
            .send()
            .await
            .unwrap();
        assert_eq!(unauth_storage.status(), 401);

        let before_logs = storage["totalLogs"].as_i64().unwrap();
        let storage_overview: serde_json::Value = client
            .get(format!("{admin_base}/api/admin/storage"))
            .header(header::COOKIE, &cookie_pair)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(storage_overview["logStorage"]["totalLogs"], before_logs);
        assert!(storage_overview["logicalBytes"].as_i64().unwrap() > 0);
        assert!(storage_overview["diskBytes"].as_i64().unwrap() >= 0);
        assert!(storage_overview["cacheEntries"].is_i64());
        let tables = storage_overview["tables"].as_array().unwrap();
        let table_rows = |key: &str| {
            tables
                .iter()
                .find(|item| item["key"] == key)
                .and_then(|item| item["rows"].as_i64())
                .unwrap()
        };
        assert_eq!(table_rows("request_logs"), before_logs);
        assert!(table_rows("admin_audit") >= 1);
        assert!(table_rows("blacklist") >= 1);
        assert!(table_rows("backends") >= 1);
        let request_log_bytes = tables
            .iter()
            .find(|item| item["key"] == "request_logs")
            .and_then(|item| item["bytes"].as_i64())
            .unwrap();
        assert!(request_log_bytes > 0);

        let bad_cleanup = client
            .post(format!("{admin_base}/api/admin/storage/cleanup"))
            .header(header::COOKIE, &cookie_pair)
            .json(&json!({ "targets": ["unknownTarget"] }))
            .send()
            .await
            .unwrap();
        assert_eq!(bad_cleanup.status(), 400);
        let empty_cleanup = client
            .post(format!("{admin_base}/api/admin/storage/cleanup"))
            .header(header::COOKIE, &cookie_pair)
            .json(&json!({ "targets": [] }))
            .send()
            .await
            .unwrap();
        assert_eq!(empty_cleanup.status(), 400);

        let cleanup_res = client
            .post(format!("{admin_base}/api/admin/storage/cleanup"))
            .header(header::COOKIE, &cookie_pair)
            .json(&json!({ "targets": ["requestLogs", "ipGeoCache", "responseCache"] }))
            .send()
            .await
            .unwrap();
        assert_eq!(cleanup_res.status(), 200);
        let cleanup_json: serde_json::Value = cleanup_res.json().await.unwrap();
        assert_eq!(cleanup_json["clearedRequestLogs"], before_logs);
        assert!(cleanup_json["clearedIpGeo"].as_i64().unwrap() >= 0);
        assert!(cleanup_json["purgedCacheEntries"].as_i64().unwrap() >= 0);
        assert_eq!(cleanup_json["vacuumed"], true);
        assert_eq!(cleanup_json["storage"]["logStorage"]["totalLogs"], 0);
        let cleanup_tables = cleanup_json["storage"]["tables"].as_array().unwrap();
        let cleanup_rows = |key: &str| {
            cleanup_tables
                .iter()
                .find(|item| item["key"] == key)
                .and_then(|item| item["rows"].as_i64())
                .unwrap()
        };
        assert_eq!(cleanup_rows("request_logs"), 0);
        assert!(cleanup_rows("blacklist") >= 1);
        assert!(cleanup_rows("backends") >= 1);

        let audit_res = client
            .post(format!("{admin_base}/api/admin/storage/cleanup"))
            .header(header::COOKIE, &cookie_pair)
            .json(&json!({ "targets": ["auditLogs"] }))
            .send()
            .await
            .unwrap();
        assert_eq!(audit_res.status(), 200);
        let audit_json: serde_json::Value = audit_res.json().await.unwrap();
        assert!(audit_json["clearedAuditLogs"].as_i64().unwrap() >= 2);
        let audit_tables = audit_json["storage"]["tables"].as_array().unwrap();
        let audit_rows = audit_tables
            .iter()
            .find(|item| item["key"] == "admin_audit")
            .and_then(|item| item["rows"].as_i64())
            .unwrap();
        assert_eq!(audit_rows, 1);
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
    async fn multi_backend_failover_cache_admin_apis() {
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

        let mut cfg = ServerConfig::from_env();
        cfg.host = "127.0.0.1".into();
        cfg.port = 0;
        cfg.db_path = ":memory:".into();
        cfg.upstream_url = "http://127.0.0.1:9".into();
        cfg.upstream_token = String::new();
        cfg.admin_password = Some("test-admin-secret".into());
        cfg.secret_key = Some("test-master-key".into());
        cfg.alert_webhook_url = None;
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
        assert_eq!(res.headers().get("x-subgate-attempts").unwrap(), "2");
        assert_eq!(res.headers().get("x-subgate-action").unwrap(), "allow");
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
                    .get("x-subgate-cache")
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
        assert_eq!(cached.headers().get("x-subgate-cache").unwrap(), "hit");
        assert_eq!(hits.load(AtomicOrdering::SeqCst), 1);

        // 4) Stale-if-error: expire TTL, break all upstreams, still get last good response.
        tokio::time::sleep(Duration::from_millis(1150)).await;
        healthy_ok.store(false, AtomicOrdering::SeqCst);
        let stale = client.get(&cache_url).send().await.unwrap();
        assert_eq!(stale.status(), 200);
        assert_eq!(stale.headers().get("x-subgate-cache").unwrap(), "stale");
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

        // 6) Subscriptions insight, audit, metrics, export/import.
        let subs: serde_json::Value =
            auth(client.get(format!("{base}/api/admin/subscriptions?hours=24")))
                .send()
                .await
                .unwrap()
                .json()
                .await
                .unwrap();
        assert!(subs.as_array().unwrap().iter().any(|s| s["subId"] == "subtest1"));

        let subs_csv = auth(client.get(format!(
            "{base}/api/admin/subscriptions/export?hours=24&limit=500&format=csv"
        )))
        .send()
        .await
        .unwrap();
        assert_eq!(subs_csv.status(), StatusCode::OK);
        assert!(
            subs_csv
                .headers()
                .get("content-type")
                .and_then(|value| value.to_str().ok())
                .unwrap_or("")
                .contains("text/csv")
        );
        let subs_csv_body = subs_csv.text().await.unwrap();
        assert!(
            subs_csv_body.starts_with("sub_id,sub_urls,domains,requests,node_count,upload,download,total,expire,first_seen,last_seen,latest_log_id\n"),
            "{}",
            subs_csv_body.chars().take(160).collect::<String>()
        );
        assert!(subs_csv_body.contains("subtest1"), "{subs_csv_body}");
        let subs_json: Vec<serde_json::Value> = auth(client.get(format!(
            "{base}/api/admin/subscriptions/export?hours=24&limit=500&format=json"
        )))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        let exported_sub = subs_json
            .iter()
            .find(|item| item["subId"] == "subtest1")
            .expect("exported subscription json should contain subtest1");
        assert!(exported_sub["subUrls"].as_array().is_some_and(|urls| !urls.is_empty()));
        let unauth_subs_export = client
            .get(format!("{base}/api/admin/subscriptions/export?format=csv"))
            .send()
            .await
            .unwrap();
        assert_eq!(unauth_subs_export.status(), StatusCode::UNAUTHORIZED);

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
        assert!(metrics.contains("subgate_build_info{version=\""), "{metrics}");
        assert!(metrics.contains("subgate_uptime_seconds "), "{metrics}");
        assert!(metrics.contains("subgate_alert_configured 0"), "{metrics}");
        assert!(metrics.contains("subgate_backends_total 2"));
        assert!(metrics.contains("subgate_converters_total 0"));
        assert!(metrics.contains("subgate_converters_running 0"));
        assert!(metrics.contains("subgate_failover_requests_total"));
        assert!(metrics.contains("subgate_cache_entries"));
        assert!(metrics.contains("subgate_requests_latency_ms_bucket{le=\"50\"}"));
        assert!(metrics.contains("subgate_requests_latency_ms_count"));
        assert!(metrics.contains("subgate_database_disk_bytes"));
        assert!(metrics.contains("subgate_empty_nodes_retries_total"));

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

        // A later invalid section must not partially apply earlier sections.
        let before_backends: serde_json::Value =
            auth(client.get(format!("{base}/api/admin/backends")))
                .send()
                .await
                .unwrap()
                .json()
                .await
                .unwrap();
        let before_names: Vec<String> = before_backends["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["name"].as_str().unwrap().to_string())
            .collect();
        let bad_import = json!({
            "backends": [{ "name": "should-not-apply", "url": "http://127.0.0.1:9" }],
            "settings": { "trustProxy": true, "trustedProxies": "definitely-not-an-ip" }
        });
        let bad_res = auth(client.post(format!("{base}/api/admin/config/import")))
            .json(&bad_import)
            .send()
            .await
            .unwrap();
        assert_eq!(bad_res.status(), StatusCode::BAD_REQUEST);
        let after_backends: serde_json::Value =
            auth(client.get(format!("{base}/api/admin/backends")))
                .send()
                .await
                .unwrap()
                .json()
                .await
                .unwrap();
        let after_names: Vec<String> = after_backends["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["name"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(after_names, before_names);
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
        assert!(public_html.contains("<title>Subgate · 订阅转换防护</title>"));
        assert!(!public_html.contains(env!("SUBGATE_VERSION")));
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
            format!("subgate v{}\n", env!("SUBGATE_VERSION"))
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
        let admin_csp = ui
            .headers()
            .get(header::CONTENT_SECURITY_POLICY)
            .unwrap()
            .to_str()
            .unwrap()
            .to_string();
        assert!(admin_csp.contains("frame-src https://sub.geekmus.com https://cdn.jsdelivr.net"));
        assert!(admin_csp.contains("connect-src 'self' https://cdn.jsdelivr.net https://raw.githubusercontent.com"));
        assert!(ui.text().await.unwrap().contains("<title>Subgate · 订阅转换防护后台</title>"));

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
        assert!(metrics_text.contains("subgate_backends_total"));
        assert!(metrics_text.contains("subgate_logs_total"));
        assert!(metrics_text.contains("subgate_logs_retention_days"));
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
        let v = env!("SUBGATE_VERSION");
        assert_eq!(render_public_version(""), format!("subgate v{v}\n"));
        assert_eq!(
            render_public_version("mus"),
            format!("subgate v{v} provided by mus\n")
        );
        let home = render_public_info_page();
        assert!(home.contains("<title>Subgate · 订阅转换防护</title>"));
        assert!(home.contains("id=\"entry-url\""));
        assert!(home.contains("id=\"usage-guide\""));
        assert!(home.contains("id=\"example-url\""));
        assert!(home.contains("id=\"copy-example\""));
        assert!(!home.contains("class=\"repo\""));
        assert!(!home.contains("github.com/geekMus"));
        assert!(!home.contains("app-version-info"));
        assert!(!home.contains("build-commit"));
        assert!(!home.contains(env!("SUBGATE_VERSION")));
        assert!(!home.contains("humans.txt"));
        assert!(!home.contains("version.json"));
        assert!(!home.contains("__PAGE_BODY__"));
        let not_found_page = render_public_error_page(StatusCode::NOT_FOUND);
        assert!(not_found_page.contains("404 · Subgate"));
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
        let retry_after: u64 = blocked
            .headers()
            .get(header::RETRY_AFTER)
            .unwrap()
            .to_str()
            .unwrap()
            .parse()
            .unwrap();
        assert!(
            (1..=60).contains(&retry_after),
            "retry_after should be within one minute, got {retry_after}"
        );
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
            .json(&json!({ "currentPassword": initial_password, "newPassword": "  new-admin-secret-123  " }))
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
        let logout = client
            .post(format!("{admin_base}/api/admin/logout"))
            .header(header::COOKIE, &new_cookie)
            .send()
            .await
            .unwrap();
        assert_eq!(logout.status(), StatusCode::OK);
        let old_login = client
            .post(format!("{admin_base}/api/admin/login"))
            .json(&json!({ "password": initial_password }))
            .send()
            .await
            .unwrap();
        assert_eq!(old_login.status(), StatusCode::UNAUTHORIZED);
        let new_login = client
            .post(format!("{admin_base}/api/admin/login"))
            .json(&json!({ "password": "  new-admin-secret-123  " }))
            .send()
            .await
            .unwrap();
        assert_eq!(new_login.status(), StatusCode::OK);
    }

    #[test]
    fn persisted_admin_password_hash_overrides_env_after_restart() {
        let db_path = std::env::temp_dir().join(format!("subgate-admin-pw-{}.db", crate::db::now_ms()));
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
        let db_path = std::env::temp_dir().join(format!("subgate-remember-{}.db", crate::db::now_ms()));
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
    #[tokio::test]
    async fn bearer_auth_rate_limit_and_legacy_password_hash_upgrade() {
        let db_path =
            std::env::temp_dir().join(format!("subgate-legacy-hash-{}.db", crate::db::now_ms()));
        let db_path_str = db_path.to_string_lossy().into_owned();
        {
            let db = GuardDatabase::open(&db_path_str).unwrap();
            let salt = "00112233445566778899aabbccddeeff";
            let legacy = format!(
                "{salt}:{}",
                crate::auth::sha256_hex(&format!("{salt}test-admin-secret"))
            );
            db.save_admin_password_hash(&legacy).unwrap();
        }
        let mut cfg = ServerConfig::from_env();
        cfg.host = "127.0.0.1".into();
        cfg.port = 0;
        cfg.admin_host = "127.0.0.1".into();
        cfg.admin_port = 0;
        cfg.admin_password = Some("ignored-env-password".into());
        cfg.db_path = db_path_str.clone();
        cfg.default_settings.rate_limit_enabled = false;
        let state = AppState::new(cfg).unwrap();
        let (_public_base, admin_base) = spawn_dual(state.clone()).await;
        let client = Client::new();

        let valid = client
            .get(format!("{admin_base}/api/admin/stats"))
            .bearer_auth("test-admin-secret")
            .send()
            .await
            .unwrap();
        assert_eq!(valid.status(), StatusCode::OK);

        for _ in 0..5 {
            let res = client
                .get(format!("{admin_base}/api/admin/stats"))
                .bearer_auth("wrong-token")
                .send()
                .await
                .unwrap();
            assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
        }
        let locked = client
            .get(format!("{admin_base}/api/admin/stats"))
            .bearer_auth("test-admin-secret")
            .send()
            .await
            .unwrap();
        assert_eq!(locked.status(), StatusCode::TOO_MANY_REQUESTS);
        assert!(locked.headers().contains_key(header::RETRY_AFTER));

        state.sessions.clear_all_login_failures();
        let login = client
            .post(format!("{admin_base}/api/admin/login"))
            .json(&json!({ "password": "test-admin-secret" }))
            .send()
            .await
            .unwrap();
        assert_eq!(login.status(), StatusCode::OK);
        let stored = state.db.load_admin_password_hash().unwrap();
        assert!(stored.starts_with("argon2id$"));
        let _ = std::fs::remove_file(&db_path);
    }

    #[tokio::test]
    async fn totp_is_required_for_login_and_can_be_disabled() {
        let mut cfg = ServerConfig::from_env();
        cfg.host = "127.0.0.1".into();
        cfg.port = 0;
        cfg.admin_host = "127.0.0.1".into();
        cfg.admin_port = 0;
        cfg.db_path = ":memory:".into();
        cfg.admin_password = Some("test-admin-secret".into());
        cfg.default_settings.rate_limit_enabled = false;
        let state = AppState::new(cfg).unwrap();
        let (_public_base, admin_base) = spawn_dual(state.clone()).await;
        let client = Client::new();

        let status: serde_json::Value = client
            .get(format!("{admin_base}/api/admin/security/totp"))
            .bearer_auth("test-admin-secret")
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(status["enabled"], false);

        let setup: serde_json::Value = client
            .post(format!("{admin_base}/api/admin/security/totp/setup"))
            .bearer_auth("test-admin-secret")
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert!(setup["otpauthUri"].as_str().unwrap().starts_with("otpauth://totp/"));
        assert!(!setup["secret"].as_str().unwrap().is_empty());
        let secret_hex = state.pending_totp_secret().expect("pending TOTP secret");
        let code = crate::auth::totp_code(&secret_hex, (crate::db::now_ms() / 1000) as u64)
            .expect("TOTP code");
        let enabled = client
            .post(format!("{admin_base}/api/admin/security/totp/enable"))
            .bearer_auth("test-admin-secret")
            .json(&json!({ "code": code }))
            .send()
            .await
            .unwrap();
        assert_eq!(enabled.status(), StatusCode::OK);

        let missing = client
            .post(format!("{admin_base}/api/admin/login"))
            .json(&json!({ "password": "test-admin-secret" }))
            .send()
            .await
            .unwrap();
        assert_eq!(missing.status(), StatusCode::UNAUTHORIZED);
        let missing_json: serde_json::Value = missing.json().await.unwrap();
        assert_eq!(missing_json["totpRequired"], true);

        let current_code =
            crate::auth::totp_code(&secret_hex, (crate::db::now_ms() / 1000) as u64).unwrap();
        let login_ok = client
            .post(format!("{admin_base}/api/admin/login"))
            .json(&json!({ "password": "test-admin-secret", "totp": current_code }))
            .send()
            .await
            .unwrap();
        assert_eq!(login_ok.status(), StatusCode::OK);

        let disable_code =
            crate::auth::totp_code(&secret_hex, (crate::db::now_ms() / 1000) as u64).unwrap();
        let disabled = client
            .post(format!("{admin_base}/api/admin/security/totp/disable"))
            .bearer_auth("test-admin-secret")
            .json(&json!({ "currentPassword": "test-admin-secret", "code": disable_code }))
            .send()
            .await
            .unwrap();
        assert_eq!(disabled.status(), StatusCode::OK);
        let status_after: serde_json::Value = client
            .get(format!("{admin_base}/api/admin/security/totp"))
            .bearer_auth("test-admin-secret")
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(status_after["enabled"], false);
        let login_without_totp = client
            .post(format!("{admin_base}/api/admin/login"))
            .json(&json!({ "password": "test-admin-secret" }))
            .send()
            .await
            .unwrap();
        assert_eq!(login_without_totp.status(), StatusCode::OK);
    }
    #[tokio::test]
    async fn logs_export_streams_all_rows_beyond_5000() {
        use crate::models::{NewRequestLog, RequestAction};
        let mut cfg = ServerConfig::from_env();
        cfg.host = "127.0.0.1".into();
        cfg.port = 0;
        cfg.admin_host = "127.0.0.1".into();
        cfg.admin_port = 0;
        cfg.db_path = ":memory:".into();
        cfg.admin_password = Some("test-admin-secret".into());
        cfg.default_settings.rate_limit_enabled = false;
        let state = AppState::new(cfg).unwrap();
        let now = crate::db::now_ms();
        for i in 0..5001_i64 {
            state
                .db
                .insert_log(NewRequestLog {
                    ts: now - i,
                    client_ip: "127.0.0.1".into(),
                    user_agent: "export-test".into(),
                    method: "GET".into(),
                    path: "/sub".into(),
                    query_raw: String::new(),
                    target: "clash".into(),
                    config_url: String::new(),
                    sub_urls: Vec::new(),
                    sub_domains: Vec::new(),
                    sub_ids: Vec::new(),
                    status_code: 200,
                    upstream_status: Some(200),
                    latency_ms: 1,
                    response_bytes: 1,
                    action: RequestAction::Allow,
                    matched_rule_id: None,
                    matched_rule_type: None,
                    matched_rule_value: None,
                    error_message: None,
                    userinfo: None,
                    response_kind: Some("subscription".into()),
                    node_count: Some(1),
                    backend_id: None,
                    backend_name: None,
                    attempt_count: 1,
                    failover: false,
                    attempts: Vec::new(),
                    cache_status: None,
                    route_rule: None,
                    route_reason: None,
                })
                .unwrap();
        }
        let (_public_base, admin_base) = spawn_dual(state).await;
        let body = Client::new()
            .get(format!("{admin_base}/api/admin/logs/export?format=csv"))
            .bearer_auth("test-admin-secret")
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap();
        assert_eq!(body.lines().count(), 5002);
        assert!(body.lines().next().unwrap().contains("node_count"));
    }

    #[tokio::test]
    async fn subscription_snapshot_capture_download_dedupe_and_cleanup_flow() {
        let yaml_body = "proxies:\n  - name: HK 01\n    type: vmess\n    server: hk.example.com\n    port: 443\n    uuid: test-uuid\n  - name: JP 02\n    type: trojan\n    server: jp.example.com\n    port: 8443\n";
        let upstream_body = yaml_body.to_string();
        let upstream_router = Router::new().route(
            "/sub",
            axum_get(move || {
                let body = upstream_body.clone();
                async move {
                    Response::builder()
                        .status(StatusCode::OK)
                        .header("content-type", "text/yaml; charset=utf-8")
                        .header(
                            "subscription-userinfo",
                            "upload=100; download=200; total=10000; expire=1893456000",
                        )
                        .body(Body::from(body))
                        .unwrap()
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
        cfg.admin_host = "127.0.0.1".into();
        cfg.admin_port = 0;
        cfg.upstream_url = format!("http://{up_addr}");
        cfg.upstream_token = "up-secret".into();
        cfg.admin_password = Some("test-admin-secret".into());
        cfg.secret_key = Some("snapshot-test-secret".into());
        cfg.db_path = ":memory:".into();
        cfg.dev_frontend_url = None;
        cfg.default_settings.rate_limit_enabled = false;

        let state = AppState::new(cfg).unwrap();
        let (public_base, admin_base) = spawn_dual(state).await;
        let client = Client::new();
        let target_url = format!(
            "{public_base}/sub?target=clash&url=https%3A%2F%2Fsub.example.com%2Fapi%2Fv1%2Fclient%2Fsubscribe%3Ftoken%3Dtok_alpha123"
        );

        let res = client
            .get(&target_url)
            .header("user-agent", "snapshot-test/1")
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let returned = res.text().await.unwrap();
        assert_eq!(returned, yaml_body);

        let mut snapshots: Vec<serde_json::Value> = Vec::new();
        for _ in 0..80 {
            let list: Vec<serde_json::Value> = client
                .get(format!("{admin_base}/api/admin/subscription-snapshots"))
                .bearer_auth("test-admin-secret")
                .send()
                .await
                .unwrap()
                .json()
                .await
                .unwrap();
            if !list.is_empty() {
                snapshots = list;
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        assert!(!snapshots.is_empty(), "subscription snapshot was not captured in time");
        let snapshot = &snapshots[0];
        let snapshot_id = snapshot["id"].as_i64().unwrap();
        let sub_id = snapshot["subIds"][0].as_str().unwrap();
        assert_eq!(sub_id, "tok_alpha123");
        assert_eq!(snapshot["subKey"].as_str(), Some("tok_alpha123"));
        assert_eq!(snapshot["nodeCount"].as_i64(), Some(2));
        assert_eq!(snapshot["parseStatus"].as_str(), Some("ok"));
        assert_eq!(snapshot["parserFormat"].as_str(), Some("clash"));
        assert_eq!(snapshot["target"].as_str(), Some("clash"));
        assert_eq!(snapshot["seenCount"].as_i64(), Some(1));
        assert_eq!(snapshot["originalBytes"].as_i64(), Some(yaml_body.len() as i64));
        assert!(
            snapshot["encoding"].as_str().unwrap_or("").contains("aesgcm"),
            "configured SUBGATE_SECRET_KEY must encrypt snapshots"
        );

        let by_sub_id: Vec<serde_json::Value> = client
            .get(format!(
                "{admin_base}/api/admin/subscriptions/{sub_id}/snapshots"
            ))
            .bearer_auth("test-admin-secret")
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(by_sub_id.len(), 1);
        assert_eq!(by_sub_id[0]["id"].as_i64(), Some(snapshot_id));

        let detail: serde_json::Value = client
            .get(format!(
                "{admin_base}/api/admin/subscription-snapshots/{snapshot_id}"
            ))
            .bearer_auth("test-admin-secret")
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let nodes = detail["nodes"].as_array().unwrap();
        assert_eq!(nodes.len(), 2);
        assert_eq!(nodes[0]["name"].as_str(), Some("HK 01"));
        assert_eq!(nodes[0]["protocol"].as_str(), Some("vmess"));
        assert_eq!(nodes[0]["server"].as_str(), Some("hk.example.com"));
        assert_eq!(nodes[0]["port"].as_u64(), Some(443));
        assert_eq!(nodes[0]["detail"]["uuid"].as_str(), Some("test-uuid"));
        assert_eq!(nodes[1]["name"].as_str(), Some("JP 02"));
        assert_eq!(nodes[1]["protocol"].as_str(), Some("trojan"));

        let unauth = client
            .get(format!(
                "{admin_base}/api/admin/subscription-snapshots/{snapshot_id}/download"
            ))
            .send()
            .await
            .unwrap();
        assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);

        let download = client
            .get(format!(
                "{admin_base}/api/admin/subscription-snapshots/{snapshot_id}/download"
            ))
            .bearer_auth("test-admin-secret")
            .send()
            .await
            .unwrap();
        assert_eq!(download.status(), StatusCode::OK);
        assert!(
            download
                .headers()
                .get(header::CONTENT_TYPE)
                .and_then(|value| value.to_str().ok())
                .unwrap_or("")
                .contains("yaml")
        );
        let disposition = download
            .headers()
            .get(header::CONTENT_DISPOSITION)
            .and_then(|value| value.to_str().ok())
            .unwrap_or("")
            .to_string();
        assert!(disposition.contains("attachment"));
        assert!(disposition.contains(".yaml"));
        assert_eq!(download.text().await.unwrap(), yaml_body);

        // 相同内容再次进入：去重更新 seenCount/lastSeenAt，不新增快照。
        let second = client
            .get(&target_url)
            .header("user-agent", "snapshot-test/2")
            .send()
            .await
            .unwrap();
        assert_eq!(second.status(), StatusCode::OK);
        let _ = second.text().await.unwrap();
        let mut updated: Vec<serde_json::Value> = Vec::new();
        for _ in 0..80 {
            let list: Vec<serde_json::Value> = client
                .get(format!("{admin_base}/api/admin/subscription-snapshots"))
                .bearer_auth("test-admin-secret")
                .send()
                .await
                .unwrap()
                .json()
                .await
                .unwrap();
            if list
                .first()
                .and_then(|item| item["seenCount"].as_i64())
                == Some(2)
            {
                updated = list;
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        assert_eq!(updated.len(), 1);
        assert_eq!(updated[0]["seenCount"].as_i64(), Some(2));

        let cleanup: serde_json::Value = client
            .post(format!("{admin_base}/api/admin/storage/cleanup"))
            .bearer_auth("test-admin-secret")
            .json(&json!({ "targets": ["subscriptionSnapshots"] }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(cleanup["clearedSnapshots"].as_i64(), Some(1));
        assert_eq!(cleanup["clearedRequestLogs"].as_i64(), Some(0));
        let snapshot_table_rows = cleanup["storage"]["tables"]
            .as_array()
            .unwrap()
            .iter()
            .find(|table| table["key"].as_str() == Some("subscription_snapshots"))
            .and_then(|table| table["rows"].as_i64());
        assert_eq!(snapshot_table_rows, Some(0));
        let nodes_table_rows = cleanup["storage"]["tables"]
            .as_array()
            .unwrap()
            .iter()
            .find(|table| table["key"].as_str() == Some("subscription_nodes"))
            .and_then(|table| table["rows"].as_i64());
        assert_eq!(nodes_table_rows, Some(0));
        let gone = client
            .get(format!(
                "{admin_base}/api/admin/subscription-snapshots/{snapshot_id}"
            ))
            .bearer_auth("test-admin-secret")
            .send()
            .await
            .unwrap();
        assert_eq!(gone.status(), StatusCode::NOT_FOUND);

        // 关闭快照开关后新的订阅响应不再保存。
        let mut settings: serde_json::Value = client
            .get(format!("{admin_base}/api/admin/settings"))
            .bearer_auth("test-admin-secret")
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        settings["snapshotEnabled"] = json!(false);
        settings["snapshotRetentionDays"] = json!(60);
        let saved: serde_json::Value = client
            .put(format!("{admin_base}/api/admin/settings"))
            .bearer_auth("test-admin-secret")
            .json(&settings)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(saved["snapshotEnabled"].as_bool(), Some(false));
        assert_eq!(saved["snapshotRetentionDays"].as_i64(), Some(60));
        let third = client
            .get(&target_url)
            .header("user-agent", "snapshot-test/3")
            .send()
            .await
            .unwrap();
        assert_eq!(third.status(), StatusCode::OK);
        let _ = third.text().await.unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        let after_disable: Vec<serde_json::Value> = client
            .get(format!("{admin_base}/api/admin/subscription-snapshots"))
            .bearer_auth("test-admin-secret")
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert!(after_disable.is_empty());
    }

    #[tokio::test]
    async fn subscription_snapshot_diff_reports_added_removed_and_changed_nodes() {
        let (state, _public_base, admin_base, client) = test_admin_state().await;
        let auth = |req: reqwest::RequestBuilder| req.bearer_auth("test-admin-secret");

        let build_snapshot = |sha: &str, created_at: i64, nodes: Vec<(&str, &str, &str, u16, serde_json::Value)>| {
            let parse_nodes = nodes
                .iter()
                .map(|(name, protocol, server, port, detail)| crate::db::NewSnapshotNode {
                    name: (*name).into(),
                    protocol: (*protocol).into(),
                    server: (*server).into(),
                    port: Some(*port),
                    detail_json: detail.to_string(),
                })
                .collect::<Vec<_>>();
            let node_count = parse_nodes.len() as i64;
            crate::db::NewSubscriptionSnapshot {
                sub_key: "sub-diff-001".into(),
                sub_id: "sub-diff-001".into(),
                sub_ids: vec!["sub-diff-001".into()],
                sub_domain: "sub.example.com".into(),
                target: "clash".into(),
                content_type: "text/yaml".into(),
                status_code: 200,
                backend_id: None,
                backend_name: Some("mock".into()),
                log_id: None,
                sha256: sha.into(),
                original_bytes: 0,
                stored_bytes: 0,
                encoding: "raw".into(),
                body: Vec::new(),
                node_count,
                parse_status: "ok".into(),
                parser_error: None,
                parser_format: "clash".into(),
                created_at,
                last_seen_at: created_at,
                nodes: parse_nodes,
            }
        };

        let created_at = 1_800_000_000_000i64;
        state
            .db
            .insert_snapshot_or_touch(build_snapshot(
                "sha-base",
                created_at,
                vec![
                    ("A", "vmess", "a.example.com", 443, json!({"uuid": "a"})),
                    ("B", "trojan", "b.example.com", 443, json!({"password": "b"})),
                    ("C", "ss", "c.example.com", 8388, json!({"cipher": "c"})),
                ],
            ))
            .unwrap();
        let first_id = state.db.list_recent_snapshots(10).unwrap()[0].id;
        state
            .db
            .insert_snapshot_or_touch(build_snapshot(
                "sha-current",
                created_at + 60_000,
                vec![
                    ("A", "vmess", "a.example.com", 443, json!({"uuid": "a"})),
                    ("B", "trojan", "b.example.com", 8443, json!({"password": "b"})),
                    ("D", "vless", "d.example.com", 443, json!({"uuid": "d"})),
                ],
            ))
            .unwrap();
        let snapshots = state.db.list_recent_snapshots(10).unwrap();
        let second_id = snapshots[0].id;
        assert_eq!(snapshots[1].id, first_id);

        let unauth = client
            .get(format!("{admin_base}/api/admin/subscription-snapshots/{second_id}/diff"))
            .send()
            .await
            .unwrap();
        assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);

        let diff: serde_json::Value = auth(client.get(format!(
            "{admin_base}/api/admin/subscription-snapshots/{second_id}/diff"
        )))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        assert_eq!(diff["available"], true, "{diff}");
        assert_eq!(diff["current"]["id"], second_id);
        assert_eq!(diff["base"]["id"], first_id);
        assert_eq!(diff["summary"]["added"], 1);
        assert_eq!(diff["summary"]["removed"], 1);
        assert_eq!(diff["summary"]["changed"], 1);
        assert_eq!(diff["summary"]["unchanged"], 1);
        assert_eq!(diff["added"][0]["name"], "D");
        assert_eq!(diff["removed"][0]["name"], "C");
        assert_eq!(diff["changed"][0]["name"], "B");
        assert_eq!(diff["changed"][0]["fields"][0], "端口");
        assert_eq!(diff["changed"][0]["before"]["port"], 443);
        assert_eq!(diff["changed"][0]["after"]["port"], 8443);

        let first_diff: serde_json::Value = auth(client.get(format!(
            "{admin_base}/api/admin/subscription-snapshots/{first_id}/diff"
        )))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        assert_eq!(first_diff["available"], false);
        assert!(first_diff["base"].is_null());
        assert!(first_diff["message"].as_str().unwrap().contains("暂无"));
        assert_eq!(first_diff["summary"]["added"], 0);

        // 显式指定对比基准时允许反向对比两个版本。
        let reversed: serde_json::Value = auth(client.get(format!(
            "{admin_base}/api/admin/subscription-snapshots/{first_id}/diff?against={second_id}"
        )))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        assert_eq!(reversed["available"], true);
        assert_eq!(reversed["base"]["id"], second_id);
        assert_eq!(reversed["added"][0]["name"], "C");
        assert_eq!(reversed["removed"][0]["name"], "D");

        let self_diff = auth(client.get(format!(
            "{admin_base}/api/admin/subscription-snapshots/{first_id}/diff?against={first_id}"
        )))
        .send()
        .await
        .unwrap();
        assert_eq!(self_diff.status(), StatusCode::BAD_REQUEST);

        let missing_base = auth(client.get(format!(
            "{admin_base}/api/admin/subscription-snapshots/{first_id}/diff?against=999999"
        )))
        .send()
        .await
        .unwrap();
        assert_eq!(missing_base.status(), StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn subscription_snapshot_change_emits_webhook_alert() {
        let upstream_body = std::sync::Arc::new(std::sync::Mutex::new(String::from(
            "proxies:\n  - name: HK 01\n    type: vmess\n    server: hk.example.com\n    port: 443\n    uuid: test-uuid\n",
        )));
        let body_handle = std::sync::Arc::clone(&upstream_body);
        let upstream_router = Router::new().route(
            "/sub",
            axum_get(move || {
                let body = body_handle.lock().unwrap().clone();
                async move {
                    Response::builder()
                        .status(StatusCode::OK)
                        .header("content-type", "text/yaml; charset=utf-8")
                        .body(Body::from(body))
                        .unwrap()
                }
            }),
        );
        let up_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let up_addr = up_listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(up_listener, upstream_router).await.unwrap();
        });

        let alerts = std::sync::Arc::new(std::sync::Mutex::new(Vec::<serde_json::Value>::new()));
        let alert_sink = std::sync::Arc::clone(&alerts);
        let hook_router = Router::new().route(
            "/hook",
            axum_post(move |Json(body): Json<serde_json::Value>| {
                let sink = std::sync::Arc::clone(&alert_sink);
                async move {
                    sink.lock().unwrap().push(body);
                    "ok"
                }
            }),
        );
        let hook_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let hook_addr = hook_listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(hook_listener, hook_router).await.unwrap();
        });

        let mut cfg = ServerConfig::from_env();
        cfg.host = "127.0.0.1".into();
        cfg.port = 0;
        cfg.admin_host = "127.0.0.1".into();
        cfg.admin_port = 0;
        cfg.upstream_url = format!("http://{up_addr}");
        cfg.upstream_token = String::new();
        cfg.admin_password = Some("test-admin-secret".into());
        cfg.db_path = ":memory:".into();
        cfg.dev_frontend_url = None;
        cfg.alert_webhook_url = Some(format!("http://{hook_addr}/hook"));
        cfg.alert_webhook_type = "generic".into();
        cfg.alert_cooldown_sec = 60;
        cfg.default_settings.rate_limit_enabled = false;
        cfg.default_settings.snapshot_enabled = true;
        let state = AppState::new(cfg).unwrap();
        let (public_base, admin_base) = spawn_dual(state).await;
        let client = Client::new();
        let sub_url = format!(
            "{public_base}/sub?target=clash&url=https%3A%2F%2Fsub.example.com%2Fsubscribe%3Ftoken%3Dtok_alert123"
        );

        let first = client
            .get(&sub_url)
            .header("user-agent", "snapshot-alert/1")
            .send()
            .await
            .unwrap();
        assert_eq!(first.status(), StatusCode::OK);
        let _ = first.text().await.unwrap();
        for _ in 0..80 {
            let list: Vec<serde_json::Value> = client
                .get(format!("{admin_base}/api/admin/subscription-snapshots"))
                .bearer_auth("test-admin-secret")
                .send()
                .await
                .unwrap()
                .json()
                .await
                .unwrap();
            if list.len() >= 1 {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        assert!(alerts.lock().unwrap().is_empty(), "首次快照不应触发节点变化告警");

        *upstream_body.lock().unwrap() = String::from(
            "proxies:\n  - name: HK 01\n    type: vmess\n    server: hk.example.com\n    port: 443\n    uuid: test-uuid\n  - name: JP 02\n    type: trojan\n    server: jp.example.com\n    port: 8443\n    password: test-pass\n",
        );
        let second = client
            .get(&sub_url)
            .header("user-agent", "snapshot-alert/2")
            .send()
            .await
            .unwrap();
        assert_eq!(second.status(), StatusCode::OK);
        let _ = second.text().await.unwrap();

        let mut captured = Vec::new();
        for _ in 0..100 {
            captured = alerts.lock().unwrap().clone();
            if !captured.is_empty() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        assert_eq!(captured.len(), 1, "节点变化应发送一条 Webhook 告警：{captured:?}");
        let payload = &captured[0];
        assert!(payload["event"].as_str().unwrap().starts_with("snapshot-change-"));
        assert!(!payload["event"].as_str().unwrap().contains("tok_alert123"));
        assert_eq!(payload["level"], "warn");
        assert!(payload["title"].as_str().unwrap().contains("订阅节点"));
        let message = payload["message"].as_str().unwrap();
        assert!(message.contains("新增 1"), "{message}");
        assert!(message.contains("JP 02"), "{message}");
    }

    #[tokio::test]
    async fn subscription_health_alert_is_emitted_once_per_state() {
        let expire = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs()
            + 3 * 86_400;
        let userinfo = format!("upload=50; download=800; total=1000; expire={expire}");
        let upstream_router = Router::new().route(
            "/sub",
            axum_get(move || {
                let userinfo = userinfo.clone();
                async move {
                    Response::builder()
                        .status(StatusCode::OK)
                        .header("content-type", "text/yaml; charset=utf-8")
                        .header("subscription-userinfo", userinfo)
                        .body(Body::from("proxies:\n  - name: HK 01\n    type: vmess\n    server: hk.example.com\n    port: 443\n    uuid: test-uuid\n"))
                        .unwrap()
                }
            }),
        );
        let up_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let up_addr = up_listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(up_listener, upstream_router).await.unwrap();
        });

        let alerts = std::sync::Arc::new(std::sync::Mutex::new(Vec::<serde_json::Value>::new()));
        let alert_sink = std::sync::Arc::clone(&alerts);
        let hook_router = Router::new().route(
            "/hook",
            axum_post(move |Json(body): Json<serde_json::Value>| {
                let sink = std::sync::Arc::clone(&alert_sink);
                async move {
                    sink.lock().unwrap().push(body);
                    "ok"
                }
            }),
        );
        let hook_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let hook_addr = hook_listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(hook_listener, hook_router).await.unwrap();
        });

        let mut cfg = ServerConfig::from_env();
        cfg.host = "127.0.0.1".into();
        cfg.port = 0;
        cfg.admin_host = "127.0.0.1".into();
        cfg.admin_port = 0;
        cfg.upstream_url = format!("http://{up_addr}");
        cfg.upstream_token = String::new();
        cfg.admin_password = Some("test-admin-secret".into());
        cfg.db_path = ":memory:".into();
        cfg.dev_frontend_url = None;
        cfg.alert_webhook_url = Some(format!("http://{hook_addr}/hook"));
        cfg.alert_webhook_type = "generic".into();
        cfg.alert_cooldown_sec = 60;
        cfg.default_settings.rate_limit_enabled = false;
        cfg.default_settings.snapshot_enabled = false;
        let state = AppState::new(cfg).unwrap();
        let (public_base, _admin_base) = spawn_dual(state).await;
        let client = Client::new();
        let sub_url = format!(
            "{public_base}/sub?target=clash&url=https%3A%2F%2Fsub.example.com%2Fsubscribe%3Ftoken%3Dtok_health_alert"
        );
        for ua in ["health-alert/1", "health-alert/2"] {
            let res = client
                .get(&sub_url)
                .header("user-agent", ua)
                .send()
                .await
                .unwrap();
            assert_eq!(res.status(), StatusCode::OK);
            let _ = res.text().await.unwrap();
        }
        let mut captured = alerts.lock().unwrap().clone();
        for _ in 0..100 {
            if captured.len() >= 2 {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            captured = alerts.lock().unwrap().clone();
        }
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
        captured = alerts.lock().unwrap().clone();
        assert_eq!(captured.len(), 2, "同一订阅状态重复请求不应重复告警：{captured:?}");
        let events: Vec<&str> = captured.iter().filter_map(|item| item["event"].as_str()).collect();
        assert!(events.iter().any(|key| key.starts_with("sub-expiring-")), "{events:?}");
        assert!(events.iter().any(|key| key.starts_with("sub-traffic-")), "{events:?}");
        for item in &captured {
            assert!(!item["event"].as_str().unwrap().contains("tok_health_alert"));
            assert!(!item["message"].as_str().unwrap().contains("tok_health_alert"));
            assert_eq!(item["level"], "warn");
        }
    }

    #[tokio::test]
    async fn alert_settings_api_persists_and_test_alert_uses_saved_config() {
        let captured = std::sync::Arc::new(std::sync::Mutex::new(Vec::<serde_json::Value>::new()));
        let sink = std::sync::Arc::clone(&captured);
        let hook_router = Router::new().route(
            "/hook",
            axum_post(move |Json(body): Json<serde_json::Value>| {
                let sink = std::sync::Arc::clone(&sink);
                async move {
                    sink.lock().unwrap().push(body);
                    "ok"
                }
            }),
        );
        let hook_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let hook_addr = hook_listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(hook_listener, hook_router).await.unwrap();
        });
        let hook_url = format!("http://{hook_addr}/hook");

        let db_path = std::env::temp_dir().join(format!(
            "subgate-alert-settings-{}.db",
            crate::db::now_ms()
        ));
        let db_path_str = db_path.to_string_lossy().to_string();
        let build_cfg = |db_path: &str| {
            let mut cfg = ServerConfig::from_env();
            cfg.host = "127.0.0.1".into();
            cfg.port = 0;
            cfg.admin_host = "127.0.0.1".into();
            cfg.admin_port = 0;
            cfg.upstream_url = "http://127.0.0.9".into();
            cfg.upstream_token = String::new();
            cfg.admin_password = Some("test-admin-secret".into());
            cfg.db_path = db_path.into();
            cfg.dev_frontend_url = None;
            cfg.alert_webhook_url = None;
            cfg.alert_telegram_chat_id = None;
            cfg.alert_webhook_type = "generic".into();
            cfg.alert_cooldown_sec = 300;
            cfg.default_settings.rate_limit_enabled = false;
            cfg.default_settings.snapshot_enabled = false;
            cfg
        };
        let state = AppState::new(build_cfg(&db_path_str)).unwrap();
        let (_public_base, admin_base) = spawn_dual(state.clone()).await;
        let client = Client::new();
        let auth = |req: reqwest::RequestBuilder| req.bearer_auth("test-admin-secret");

        let unauth = client
            .get(format!("{admin_base}/api/admin/alerts/settings"))
            .send()
            .await
            .unwrap();
        assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);

        let initial: serde_json::Value = auth(client.get(format!(
            "{admin_base}/api/admin/alerts/settings"
        )))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        assert_eq!(initial["configured"], false, "{initial}");
        assert_eq!(initial["webhookType"], "generic");
        assert_eq!(initial["cooldownSec"], 300);

        let unconfigured_test = auth(client.post(format!("{admin_base}/api/admin/alerts/test")))
            .send()
            .await
            .unwrap();
        assert_eq!(unconfigured_test.status(), StatusCode::BAD_REQUEST);

        for (body, expected) in [
            (json!({"webhookUrl": "not-a-url"}), "Webhook"),
            (json!({"webhookUrl": hook_url, "webhookType": "sms"}), "告警类型"),
            (json!({"webhookUrl": hook_url, "webhookType": "telegram", "telegramChatId": ""}), "Chat ID"),
        ] {
            let bad = auth(client.put(format!("{admin_base}/api/admin/alerts/settings")))
                .json(&body)
                .send()
                .await
                .unwrap();
            assert_eq!(bad.status(), StatusCode::BAD_REQUEST, "{body}");
            let text = bad.text().await.unwrap();
            assert!(text.contains(expected), "{text}");
        }

        let saved: serde_json::Value = auth(client.put(format!("{admin_base}/api/admin/alerts/settings")))
            .json(&json!({
                "webhookUrl": hook_url,
                "webhookType": "generic",
                "telegramChatId": "",
                "cooldownSec": 45
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(saved["configured"], true, "{saved}");
        assert_eq!(saved["webhookUrl"], hook_url);
        assert_eq!(saved["webhookType"], "generic");
        assert_eq!(saved["cooldownSec"], 45);

        let test_res: serde_json::Value = auth(client.post(format!("{admin_base}/api/admin/alerts/test")))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(test_res["ok"], true, "{test_res}");
        let mut received = captured.lock().unwrap().clone();
        for _ in 0..40 {
            if !received.is_empty() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            received = captured.lock().unwrap().clone();
        }
        assert_eq!(received.len(), 1, "测试告警应发送到已保存的 Webhook");
        assert_eq!(received[0]["event"], "manual-test");

        // 重启后从数据库恢复已保存的告警配置，环境变量保持为空也不影响。
        let restarted = AppState::new(build_cfg(&db_path_str)).unwrap();
        assert!(restarted.alerts.is_configured());
        let restored = restarted.alerts.current_settings();
        assert_eq!(restored.webhook_url, hook_url);
        assert_eq!(restored.cooldown_sec, 45);

        let _ = std::fs::remove_file(&db_path);
        for suffix in ["-wal", "-shm"] {
            let mut raw = db_path.as_os_str().to_os_string();
            raw.push(suffix);
            let _ = std::fs::remove_file(std::path::PathBuf::from(raw));
        }
    }

    #[tokio::test]
    async fn audit_log_export_streams_csv_and_json_across_pages() {
        let (state, _public_base, admin_base, client) = test_admin_state().await;
        state
            .db
            .insert_audit("admin", "127.0.0.1", "demo.action", "target,x", "line1\nline2 \"quote\"")
            .unwrap();
        for index in 0..205 {
            state
                .db
                .insert_audit("admin", "127.0.0.1", "bulk.action", &format!("target-{index}"), "detail")
                .unwrap();
        }

        let unauth = client
            .get(format!("{admin_base}/api/admin/audit/export?format=csv"))
            .send()
            .await
            .unwrap();
        assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);

        let csv_res = client
            .get(format!("{admin_base}/api/admin/audit/export?format=csv"))
            .bearer_auth("test-admin-secret")
            .send()
            .await
            .unwrap();
        assert_eq!(csv_res.status(), StatusCode::OK);
        assert!(
            csv_res
                .headers()
                .get("content-type")
                .and_then(|value| value.to_str().ok())
                .unwrap_or("")
                .contains("text/csv")
        );
        let csv = csv_res.text().await.unwrap();
        assert!(csv.starts_with("ts,actor,ip,action,target,detail\n"), "{}", csv.chars().take(120).collect::<String>());
        assert!(csv.contains("\"target,x\""), "{csv}");
        assert!(csv.contains("\"line1\nline2 \"\"quote\"\"\""), "{csv}");
        assert_eq!(csv.matches("bulk.action").count(), 205, "导出应覆盖全部分页记录");
        assert!(csv.contains("target-204"), "最后一页记录应出现在导出结果中");

        let json_res = client
            .get(format!("{admin_base}/api/admin/audit/export?format=json"))
            .bearer_auth("test-admin-secret")
            .send()
            .await
            .unwrap();
        assert_eq!(json_res.status(), StatusCode::OK);
        let json_body = json_res.text().await.unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&json_body).unwrap();
        let items = parsed.as_array().unwrap();
        assert_eq!(items.len(), 206);
        assert!(items.iter().any(|item| item["action"] == "demo.action"));
        assert!(items.iter().any(|item| item["target"] == "target-204"));
    }

    #[tokio::test]
    async fn config_export_and_import_roundtrip_alert_settings() {
        let (state, _public_base, admin_base, client) = test_admin_state().await;
        let auth = |req: reqwest::RequestBuilder| req.bearer_auth("test-admin-secret");
        let hook = "https://example.com/hook?token=abc";

        let saved: serde_json::Value = auth(client.put(format!("{admin_base}/api/admin/alerts/settings")))
            .json(&json!({
                "webhookUrl": hook,
                "webhookType": "wecom",
                "telegramChatId": "chat-123",
                "cooldownSec": 60
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(saved["configured"], true, "{saved}");

        let public_export: serde_json::Value = auth(client.get(format!(
            "{admin_base}/api/admin/config/export"
        )))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        assert!(public_export.get("alerts").is_none(), "默认导出不应包含告警配置");

        let secret_export: serde_json::Value = auth(client.get(format!(
            "{admin_base}/api/admin/config/export?includeSecrets=true"
        )))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        assert_eq!(secret_export["alerts"]["webhookUrl"], hook, "{secret_export}");
        assert_eq!(secret_export["alerts"]["webhookType"], "wecom");
        assert_eq!(secret_export["alerts"]["telegramChatId"], "chat-123");
        assert_eq!(secret_export["alerts"]["cooldownSec"], 60);

        let disabled: serde_json::Value = auth(client.put(format!("{admin_base}/api/admin/alerts/settings")))
            .json(&json!({
                "webhookUrl": "",
                "webhookType": "generic",
                "telegramChatId": "",
                "cooldownSec": 300
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(disabled["configured"], false);
        assert!(!state.alerts.is_configured());

        let imported: serde_json::Value = auth(client.post(format!("{admin_base}/api/admin/config/import")))
            .json(&json!({ "alerts": secret_export["alerts"] }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(imported["ok"], true, "{imported}");
        assert_eq!(imported["alertsImported"], true);
        let restored = state.alerts.current_settings();
        assert_eq!(restored.webhook_url, hook);
        assert_eq!(restored.webhook_type, "wecom");
        assert_eq!(restored.telegram_chat_id.as_deref(), Some("chat-123"));
        assert_eq!(restored.cooldown_sec, 60);

        let bad_url = auth(client.post(format!("{admin_base}/api/admin/config/import")))
            .json(&json!({ "alerts": { "webhookUrl": "ftp://example.com/hook" } }))
            .send()
            .await
            .unwrap();
        assert_eq!(bad_url.status(), StatusCode::BAD_REQUEST);
        let bad_telegram = auth(client.post(format!("{admin_base}/api/admin/config/import")))
            .json(&json!({
                "alerts": {
                    "webhookUrl": "https://example.com/tg",
                    "webhookType": "telegram",
                    "telegramChatId": ""
                }
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(bad_telegram.status(), StatusCode::BAD_REQUEST);
        assert_eq!(state.alerts.current_settings().webhook_url, hook, "非法导入不应改变当前告警配置");
    }

    // -----------------------------------------------------------------------
    // Converter / routing / adapter / managed lifecycle test helpers
    // -----------------------------------------------------------------------
    use axum::Json;
    use axum::routing::{delete as axum_delete, post as axum_post};
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicU64 as MockAtomicU64, Ordering as MockOrdering};

    type Share<T> = std::sync::Arc<std::sync::Mutex<T>>;

    fn share<T>(value: T) -> Share<T> {
        std::sync::Arc::new(std::sync::Mutex::new(value))
    }

    async fn spawn_marker_upstream(marker: &str) -> String {
        let body_text = format!("proxies:\n  - name: {marker}\n");
        let router = Router::new()
            .route("/version", axum_get(|| async { "mock v1" }))
            .route(
                "/sub",
                axum_get({
                    let body_text = body_text.clone();
                    move || {
                        let body_text = body_text.clone();
                        async move {
                            Response::builder()
                                .status(StatusCode::OK)
                                .header("content-type", "text/plain; charset=utf-8")
                                .header("subscription-userinfo", "upload=1; download=2; total=3")
                                .body(Body::from(body_text))
                                .unwrap()
                        }
                    }
                }),
            )
            .route("/readconf", axum_get(|| async { "readconf-ok" }));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(listener, router).await.unwrap();
        });
        format!("http://{addr}")
    }

    async fn spawn_manual_mock_adapter() -> String {
        let router = Router::new()
            .route("/version", axum_get(|| async { "mock-adapter v1" }))
            .route(
                "/capabilities",
                axum_get(|axum::extract::State(()): axum::extract::State<()>, headers: HeaderMap| async move {
                    if headers.get("x-subgate-token").and_then(|v| v.to_str().ok()) != Some("adapter-secret") {
                        return (StatusCode::UNAUTHORIZED, Json(json!({"error":"bad token"}))).into_response();
                    }
                    Json(json!({
                        "engine": "mock-adapter",
                        "targets": ["sing-box"],
                        "features": ["rename", "filters"]
                    }))
                    .into_response()
                }),
            )
            .route(
                "/action",
                axum_post(|headers: HeaderMap, Json(body): Json<serde_json::Value>| async move {
                    if headers.get("x-subgate-token").and_then(|v| v.to_str().ok()) != Some("adapter-secret") {
                        return (StatusCode::UNAUTHORIZED, "bad token").into_response();
                    }
                    Json(json!({"ok": true, "body": format!("action:{}", body["action"].as_str().unwrap_or(""))}))
                        .into_response()
                }),
            )
            .route(
                "/convert",
                axum_post(|headers: HeaderMap, Json(body): Json<serde_json::Value>| async move {
                    if headers.get("x-subgate-token").and_then(|v| v.to_str().ok()) != Some("adapter-secret") {
                        return (StatusCode::UNAUTHORIZED, "bad token").into_response();
                    }
                    if headers.get("x-subgate-adapter").and_then(|v| v.to_str().ok()) != Some("1") {
                        return (StatusCode::BAD_REQUEST, "missing protocol header").into_response();
                    }
                    let target = body["target"].as_str().unwrap_or("");
                    Json(json!({
                        "status": 200,
                        "headers": {
                            "Content-Type": "text/plain; charset=utf-8",
                            "Subscription-Userinfo": "upload=1; download=2; total=3",
                            "X-Secret": "must-not-leak"
                        },
                        "body": format!("proxies:\n  - name: adapter-{target}\n")
                    }))
                    .into_response()
                }),
            )
            .with_state(());
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(listener, router).await.unwrap();
        });
        format!("http://{addr}")
    }

    #[tokio::test]
    async fn routing_capabilities_simulation_logs_and_adapter_protocol_flow() {
        let base_a = spawn_marker_upstream("backend-a").await;
        let base_b = spawn_marker_upstream("backend-b").await;
        let adapter_base = spawn_manual_mock_adapter().await;

        let mut cfg = ServerConfig::from_env();
        cfg.host = "127.0.0.1".into();
        cfg.port = 0;
        cfg.upstream_url = "http://127.0.0.9".into();
        cfg.upstream_token = String::new();
        cfg.admin_password = Some("test-admin-secret".into());
        cfg.db_path = ":memory:".into();
        cfg.dev_frontend_url = None;
        cfg.default_settings.rate_limit_enabled = false;
        let state = AppState::new(cfg).unwrap();
        let (public_base, admin_base) = spawn_dual(state).await;
        let client = Client::new();
        let auth = |req: reqwest::RequestBuilder| req.bearer_auth("test-admin-secret");

        // Disable seeded legacy backend so only explicitly declared backends are candidates.
        let backends: serde_json::Value = auth(client.get(format!("{admin_base}/api/admin/backends")))
            .send().await.unwrap().json().await.unwrap();
        let seeded_id = backends["items"][0]["id"].as_i64().unwrap();
        let disabled = auth(client.patch(format!("{admin_base}/api/admin/backends/{seeded_id}")))
            .json(&json!({ "enabled": false }))
            .send().await.unwrap();
        assert!(disabled.status().is_success());

        // Legacy backend with empty engine falls back to subconverter defaults when probing capabilities.
        let legacy_probe: serde_json::Value = auth(client
            .post(format!("{admin_base}/api/admin/backends/{seeded_id}/capabilities/probe")))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(legacy_probe["ok"], true, "{legacy_probe}");
        assert_eq!(legacy_probe["engine"], "subconverter");
        assert!(legacy_probe["capabilities"]["targets"].as_array().unwrap().iter().any(|t| t == "clash"));
        assert_eq!(legacy_probe["capabilities"]["source"], "catalog");

        let create_a = auth(client.post(format!("{admin_base}/api/admin/backends")))
            .json(&json!({
                "name": "backend-a",
                "url": base_a,
                "engine": "subconverter",
                "weight": 1,
                "enabled": true,
                "capabilities": {
                    "targets": ["clash", "surge"],
                    "features": ["rename", "filters"],
                    "verified": true,
                    "source": "manual"
                }
            }))
            .send().await.unwrap();
        assert_eq!(create_a.status(), StatusCode::CREATED);
        let create_a_json: serde_json::Value = create_a.json().await.unwrap();
        let id_a = create_a_json["backend"]["id"].as_i64().unwrap();
        assert_eq!(create_a_json["backend"]["capabilities"]["targets"][0], "clash");
        assert_eq!(create_a_json["backend"]["engine"], "subconverter");

        let create_b = auth(client.post(format!("{admin_base}/api/admin/backends")))
            .json(&json!({
                "name": "backend-b",
                "url": base_b,
                "engine": "subconverter",
                "weight": 1,
                "enabled": true,
                "capabilities": {
                    "targets": ["clash"],
                    "features": ["filters"],
                    "verified": true,
                    "source": "manual"
                }
            }))
            .send().await.unwrap();
        assert_eq!(create_b.status(), StatusCode::CREATED);
        let id_b: i64 = create_b.json::<serde_json::Value>().await.unwrap()["backend"]["id"].as_i64().unwrap();

        let routing_saved: serde_json::Value = auth(client.put(format!("{admin_base}/api/admin/routing")))
            .json(&json!({
                "cacheEnabled": false,
                "capabilityFilterEnabled": true,
                "rules": [{
                    "id": "rename-rule",
                    "name": "带 rename 的 Clash 请求交给 backend-a",
                    "enabled": true,
                    "match": {
                        "targets": ["clash"],
                        "pathPrefix": "/sub",
                        "queryKeys": ["rename"]
                    },
                    "action": {
                        "requireTarget": true,
                        "requireFeatures": ["rename"],
                        "allowedBackends": [],
                        "requiredTags": [],
                        "allowUnconfigured": false,
                        "fallbackAny": false
                    }
                }]
            }))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(routing_saved["capabilityFilterEnabled"], true);
        assert_eq!(routing_saved["rules"][0]["id"], "rename-rule");

        // Simulation: with rename -> rule matched, backend-a only eligible, backend-b excluded with reason.
        let simulate: serde_json::Value = auth(client.post(format!("{admin_base}/api/admin/routing/simulate")))
            .json(&json!({
                "target": "clash",
                "path": "/sub",
                "query": "target=clash&url=http%3A%2F%2Fexample.com%2Fsub&rename=true",
                "subId": "sub-sim"
            }))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(simulate["matchedRule"]["id"], "rename-rule");
        assert_eq!(simulate["matchedRule"]["name"], "带 rename 的 Clash 请求交给 backend-a");
        assert_eq!(simulate["ruleFallback"], false);
        assert_eq!(simulate["selectedBackendName"], "backend-a");
        let candidates = simulate["candidates"].as_array().unwrap();
        let cand_a = candidates.iter().find(|item| item["backendId"] == id_a).unwrap();
        let cand_b = candidates.iter().find(|item| item["backendId"] == id_b).unwrap();
        assert_eq!(cand_a["eligible"], true);
        assert_eq!(cand_b["eligible"], false);
        assert!(cand_b["reasons"].as_array().unwrap().iter().any(|r| r.as_str().unwrap().contains("规则过滤")));
        assert!(simulate["demand"]["derivedFeatures"].as_array().unwrap().iter().any(|f| f == "rename"));

        // Without rename the rule does not match; both clash backends remain eligible.
        let simulate_plain: serde_json::Value = auth(client.post(format!("{admin_base}/api/admin/routing/simulate")))
            .json(&json!({
                "target": "clash",
                "path": "/sub",
                "query": "target=clash&url=http%3A%2F%2Fexample.com%2Fsub"
            }))
            .send().await.unwrap().json().await.unwrap();
        assert!(simulate_plain["matchedRule"].is_null());
        let plain_candidates = simulate_plain["candidates"].as_array().unwrap();
        assert_eq!(plain_candidates.iter().filter(|item| item["eligible"] == true).count(), 2);

        // Real request follows the rule and logs route rule / reason.
        let proxied = client
            .get(format!("{public_base}/sub?target=clash&url=https%3A%2F%2Fexample.com%2Fsub&rename=true&cb=route1"))
            .send().await.unwrap();
        assert_eq!(proxied.status(), StatusCode::OK);
        let proxied_text = proxied.text().await.unwrap();
        assert!(proxied_text.contains("backend-a"), "unexpected body: {proxied_text}");

        let logs: serde_json::Value = auth(client.get(format!("{admin_base}/api/admin/logs?pageSize=10")))
            .send().await.unwrap().json().await.unwrap();
        let log_items = logs["items"].as_array().unwrap();
        let route_log = log_items.iter().find(|item| item["routeRule"] == "带 rename 的 Clash 请求交给 backend-a")
            .expect("log entry with routeRule matching rule name");
        assert!(route_log["routeReason"].as_str().unwrap().contains("rename-rule"));
        assert!(route_log["routeReason"].as_str().unwrap().contains("requiredFeatures=rename"));
        assert_eq!(route_log["backendName"], "backend-a");

        // Adapter backend: capability probe populates targets/features, convert uses adapter protocol.
        let create_adapter = auth(client.post(format!("{admin_base}/api/admin/backends")))
            .json(&json!({
                "name": "adapter-a",
                "url": adapter_base,
                "token": "adapter-secret",
                "engine": "adapter",
                "weight": 1,
                "enabled": true,
                "capabilities": { "targets": [], "features": [] }
            }))
            .send().await.unwrap();
        assert_eq!(create_adapter.status(), StatusCode::CREATED);
        let adapter_created: serde_json::Value = create_adapter.json().await.unwrap();
        let adapter_id = adapter_created["backend"]["id"].as_i64().unwrap();
        assert_eq!(adapter_created["backend"]["capabilities"]["targets"].as_array().unwrap().len(), 0);
        assert!(!adapter_created.to_string().contains("adapter-secret"));

        let probed: serde_json::Value = auth(client
            .post(format!("{admin_base}/api/admin/backends/{adapter_id}/capabilities/probe")))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(probed["ok"], true, "{probed}");
        assert_eq!(probed["engine"], "adapter");
        assert_eq!(probed["capabilities"]["source"], "adapter");
        assert!(probed["capabilities"]["targets"].as_array().unwrap().iter().any(|t| t == "sing-box"));
        assert!(probed["capabilities"]["features"].as_array().unwrap().iter().any(|f| f == "rename"));
        assert_eq!(probed["backend"]["capabilities"]["verified"], true);

        let adapter_res = client
            .get(format!("{public_base}/sub?target=sing-box&url=https%3A%2F%2Fexample.com%2Fsub&cb=adapter1"))
            .send().await.unwrap();
        assert_eq!(adapter_res.status(), StatusCode::OK);
        assert_eq!(adapter_res.headers().get("subscription-userinfo").and_then(|v| v.to_str().ok()), Some("upload=1; download=2; total=3"));
        assert!(adapter_res.headers().get("x-secret").is_none());
        let adapter_body = adapter_res.text().await.unwrap();
        assert!(adapter_body.contains("adapter-sing-box"), "unexpected adapter body: {adapter_body}");

        let action: serde_json::Value = auth(client
            .post(format!("{admin_base}/api/admin/backends/{adapter_id}/action")))
            .json(&json!({ "action": "readconf" }))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(action["ok"], true);
        assert_eq!(action["body"], "action:readconf");
    }

    #[derive(Clone)]
    struct MockConverterState {
        version: String,
        token: String,
        name: String,
    }

    fn mock_token_ok(st: &MockConverterState, headers: &HeaderMap) -> bool {
        st.token.is_empty()
            || headers.get("x-subgate-token").and_then(|v| v.to_str().ok())
                == Some(st.token.as_str())
    }

    async fn mock_conv_version(
        axum::extract::State(st): axum::extract::State<MockConverterState>,
    ) -> Response {
        if st.version.contains("bad") {
            return (StatusCode::SERVICE_UNAVAILABLE, "bad release").into_response();
        }
        (StatusCode::OK, st.version).into_response()
    }

    async fn mock_conv_sub(
        axum::extract::State(st): axum::extract::State<MockConverterState>,
    ) -> Response {
        Response::builder()
            .status(StatusCode::OK)
            .header("content-type", "text/plain; charset=utf-8")
            .body(Body::from(format!(
                "proxies:\n  - name: {}-sub\n",
                st.name
            )))
            .unwrap()
    }

    async fn mock_conv_caps(
        axum::extract::State(st): axum::extract::State<MockConverterState>,
        headers: HeaderMap,
    ) -> Response {
        if !mock_token_ok(&st, &headers) {
            return (StatusCode::UNAUTHORIZED, "bad token").into_response();
        }
        Json(json!({
            "engine": "mock-adapter",
            "targets": ["clash", "sing-box", "custom-proto"],
            "features": ["rename", "filters"]
        }))
        .into_response()
    }

    async fn mock_conv_action(
        axum::extract::State(st): axum::extract::State<MockConverterState>,
        headers: HeaderMap,
        Json(body): Json<serde_json::Value>,
    ) -> Response {
        if !mock_token_ok(&st, &headers) {
            return (StatusCode::UNAUTHORIZED, "bad token").into_response();
        }
        let action = body["action"].as_str().unwrap_or("");
        Json(json!({ "ok": true, "body": format!("action:{action}") })).into_response()
    }

    async fn mock_conv_convert(
        axum::extract::State(st): axum::extract::State<MockConverterState>,
        headers: HeaderMap,
        Json(body): Json<serde_json::Value>,
    ) -> Response {
        if !mock_token_ok(&st, &headers) {
            return (StatusCode::UNAUTHORIZED, "bad token").into_response();
        }
        if headers.get("x-subgate-adapter").and_then(|v| v.to_str().ok()) != Some("1") {
            return (StatusCode::BAD_REQUEST, "missing adapter header").into_response();
        }
        let target = body["target"].as_str().unwrap_or("");
        Json(json!({
            "status": 200,
            "headers": {
                "Content-Type": "text/plain; charset=utf-8",
                "Subscription-Userinfo": "upload=1; download=2; total=3",
                "Set-Cookie": "must-not-leak=1"
            },
            "body": format!("proxies:\n  - name: {}-adapter-{}\n", st.name, target)
        }))
        .into_response()
    }

    fn mock_converter_router(state: MockConverterState) -> Router {
        Router::new()
            .route("/version", axum_get(mock_conv_version))
            .route("/sub", axum_get(mock_conv_sub))
            .route("/capabilities", axum_get(mock_conv_caps))
            .route("/action", axum_post(mock_conv_action))
            .route("/convert", axum_post(mock_conv_convert))
            .with_state(state)
    }

    #[derive(Clone)]
    struct MockDockerState {
        remote_digest: Share<String>,
        remote_image_id: Share<String>,
        image_refs: Share<HashMap<String, String>>,
        local_images: Share<std::collections::HashSet<String>>,
        containers: Share<HashMap<String, MockContainer>>,
        next_idx: Share<u32>,
    }

    struct MockContainer {
        id: String,
        name: String,
        image: String,
        running: bool,
        ip: String,
        port: u16,
        token: String,
        body: serde_json::Value,
        network: String,
        fixed_host_ports: Vec<String>,
        server: Option<tokio::task::AbortHandle>,
    }

    impl MockDockerState {
        fn new() -> Self {
            Self {
                remote_digest: share("sha256:digest01".to_string()),
                remote_image_id: share("sha256:image01".to_string()),
                image_refs: share(HashMap::new()),
                local_images: share(std::collections::HashSet::new()),
                containers: share(HashMap::new()),
                next_idx: share(0),
            }
        }
    }

    static MOCK_CONTAINER_SERIAL: MockAtomicU64 = MockAtomicU64::new(1);
    static TEST_DIR_SERIAL: MockAtomicU64 = MockAtomicU64::new(1);

    async fn mock_docker_version() -> Json<serde_json::Value> {
        Json(json!({ "ApiVersion": "1.41" }))
    }

    async fn mock_docker_networks() -> Json<serde_json::Value> {
        Json(json!([
            { "Name": "bridge", "Driver": "bridge" },
            { "Name": "DockerBridge", "Driver": "bridge" },
            { "Name": "host", "Driver": "host" },
            { "Name": "none", "Driver": "null" }
        ]))
    }

    async fn mock_docker_pull(
        axum::extract::State(st): axum::extract::State<MockDockerState>,
        axum::extract::Query(q): axum::extract::Query<HashMap<String, String>>,
    ) -> Response {
        let repo = q.get("fromImage").cloned().unwrap_or_default();
        let tag = q.get("tag").cloned().unwrap_or_else(|| "latest".into());
        let id = st.remote_image_id.lock().unwrap().clone();
        st.image_refs
            .lock()
            .unwrap()
            .insert(format!("{repo}:{tag}"), id.clone());
        st.local_images.lock().unwrap().insert(id);
        (
            StatusCode::OK,
            [(axum::http::header::CONTENT_TYPE, "application/json")],
            "{\"status\":\"Pull complete\"}\n",
        )
            .into_response()
    }

    async fn mock_docker_image(
        axum::extract::State(st): axum::extract::State<MockDockerState>,
        axum::extract::Path(rest): axum::extract::Path<String>,
    ) -> Response {
        let name = rest.trim_end_matches("/json");
        let found = if let Some(id) = st.image_refs.lock().unwrap().get(name) {
            Some(id.clone())
        } else if st.local_images.lock().unwrap().contains(name) {
            Some(name.to_string())
        } else {
            None
        };
        match found {
            Some(id) => Json(json!({ "Id": id })).into_response(),
            None => (StatusCode::NOT_FOUND, Json(json!({ "message": "No such image" }))).into_response(),
        }
    }

    async fn mock_docker_distribution(
        axum::extract::State(st): axum::extract::State<MockDockerState>,
        axum::extract::Path(_rest): axum::extract::Path<String>,
    ) -> Json<serde_json::Value> {
        Json(json!({
            "Descriptor": { "digest": st.remote_digest.lock().unwrap().clone() }
        }))
    }

    async fn mock_docker_create(
        axum::extract::State(st): axum::extract::State<MockDockerState>,
        axum::extract::Query(q): axum::extract::Query<HashMap<String, String>>,
        Json(body): Json<serde_json::Value>,
    ) -> Response {
        let serial = MOCK_CONTAINER_SERIAL.fetch_add(1, MockOrdering::Relaxed);
        let idx = {
            let mut guard = st.next_idx.lock().unwrap();
            *guard += 1;
            *guard
        };
        let ip = format!("127.0.0.{}", 9 + idx.min(200));
        let id = format!("mock-cid-{serial}");
        let name = q.get("name").cloned().unwrap_or_else(|| id.clone());
        let image = body["Image"].as_str().unwrap_or("").to_string();
        let port = body["Labels"]["subgate.port"]
            .as_str()
            .and_then(|value| value.parse::<u16>().ok())
            .unwrap_or(25500);
        let envs: Vec<String> = body["Env"]
            .as_array()
            .map(|items| {
                items
                    .iter()
                    .filter_map(serde_json::Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        let token = envs
            .iter()
            .find_map(|entry| entry.strip_prefix("SUBGATE_ADAPTER_TOKEN="))
            .map(str::to_string)
            .unwrap_or_default();
        let network = body
            .pointer("/HostConfig/NetworkMode")
            .and_then(serde_json::Value::as_str)
            .filter(|value| !value.trim().is_empty())
            .unwrap_or("bridge")
            .to_string();
        let fixed_host_ports: Vec<String> = body
            .pointer("/HostConfig/PortBindings")
            .and_then(serde_json::Value::as_object)
            .map(|bindings| {
                bindings
                    .values()
                    .filter_map(serde_json::Value::as_array)
                    .flatten()
                    .filter_map(|binding| {
                        let host_port = binding.get("HostPort").and_then(serde_json::Value::as_str)?;
                        if host_port.trim().is_empty() {
                            return None;
                        }
                        let host_ip = binding.get("HostIp").and_then(serde_json::Value::as_str).unwrap_or("");
                        Some(format!("{host_ip}:{host_port}"))
                    })
                    .collect()
            })
            .unwrap_or_default();
        st.containers.lock().unwrap().insert(
            id.clone(),
            MockContainer {
                id: id.clone(),
                name,
                image,
                running: false,
                ip,
                port,
                token,
                body,
                network,
                fixed_host_ports,
                server: None,
            },
        );
        (StatusCode::CREATED, Json(json!({ "Id": id }))).into_response()
    }

    async fn mock_docker_start(
        axum::extract::State(st): axum::extract::State<MockDockerState>,
        axum::extract::Path(id): axum::extract::Path<String>,
    ) -> Response {
        let (ip, port, image, name, token) = {
            let containers = st.containers.lock().unwrap();
            let Some(container) = containers.get(&id) else {
                return (StatusCode::NOT_FOUND, Json(json!({ "message": "No such container" }))).into_response();
            };
            let port_conflict = containers.values().any(|other| {
                other.id != id
                    && other.running
                    && other
                        .fixed_host_ports
                        .iter()
                        .any(|port| container.fixed_host_ports.contains(port))
            });
            if port_conflict {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(json!({ "message": "driver failed programming external connectivity: port is already allocated" })),
                )
                    .into_response();
            }
            (
                container.ip.clone(),
                container.port,
                container.image.clone(),
                container.name.clone(),
                container.token.clone(),
            )
        };
        let addr: std::net::Ipv4Addr = ip.parse().unwrap_or(std::net::Ipv4Addr::LOCALHOST);
        let listener = match TcpListener::bind((addr, port)).await {
            Ok(listener) => listener,
            Err(err) => {
                return (StatusCode::INTERNAL_SERVER_ERROR, format!("bind failed: {err}")).into_response();
            }
        };
        let app = mock_converter_router(MockConverterState {
            version: image,
            token,
            name,
        });
        let handle = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        let mut containers = st.containers.lock().unwrap();
        if let Some(container) = containers.get_mut(&id) {
            container.running = true;
            container.server = Some(handle.abort_handle());
        }
        StatusCode::NO_CONTENT.into_response()
    }

    async fn mock_docker_stop(
        axum::extract::State(st): axum::extract::State<MockDockerState>,
        axum::extract::Path(id): axum::extract::Path<String>,
    ) -> Response {
        let handle = {
            let mut containers = st.containers.lock().unwrap();
            let Some(container) = containers.get_mut(&id) else {
                return (StatusCode::NOT_FOUND, Json(json!({ "message": "No such container" }))).into_response();
            };
            container.running = false;
            container.server.take()
        };
        if let Some(handle) = handle {
            handle.abort();
        }
        tokio::time::sleep(std::time::Duration::from_millis(80)).await;
        StatusCode::NO_CONTENT.into_response()
    }

    async fn mock_docker_delete(
        axum::extract::State(st): axum::extract::State<MockDockerState>,
        axum::extract::Path(id): axum::extract::Path<String>,
    ) -> Response {
        let removed = st.containers.lock().unwrap().remove(&id);
        if let Some(container) = removed
            && let Some(handle) = container.server
        {
            handle.abort();
            tokio::time::sleep(std::time::Duration::from_millis(40)).await;
        }
        StatusCode::NO_CONTENT.into_response()
    }

    async fn mock_docker_inspect(
        axum::extract::State(st): axum::extract::State<MockDockerState>,
        axum::extract::Path(id): axum::extract::Path<String>,
    ) -> Response {
        let containers = st.containers.lock().unwrap();
        let Some(container) = containers.get(&id) else {
            return (StatusCode::NOT_FOUND, Json(json!({ "message": "No such container" }))).into_response();
        };
        let mut networks = serde_json::Map::new();
        networks.insert(
            container.network.clone(),
            json!({ "IPAddress": container.ip }),
        );
        if container.network != "bridge" {
            networks.insert(
                "bridge".into(),
                json!({ "IPAddress": container.ip }),
            );
        }
        Json(json!({
            "Id": container.id,
            "Name": format!("/{}", container.name),
            "State": {
                "Running": container.running,
                "Status": if container.running { "running" } else { "exited" }
            },
            "Config": { "Image": container.image },
            "NetworkSettings": {
                "Networks": serde_json::Value::Object(networks)
            }
        }))
        .into_response()
    }

    async fn mock_docker_logs(
        axum::extract::State(_st): axum::extract::State<MockDockerState>,
        axum::extract::Path(id): axum::extract::Path<String>,
    ) -> Response {
        let text = format!("mock-log-line-{id}\n");
        let mut body = vec![1u8, 0, 0, 0];
        body.extend_from_slice(&(text.len() as u32).to_be_bytes());
        body.extend_from_slice(text.as_bytes());
        Response::builder()
            .status(StatusCode::OK)
            .header("content-type", "application/octet-stream")
            .body(Body::from(body))
            .unwrap()
    }

    fn mock_docker_router(state: MockDockerState) -> Router {
        Router::new()
            .route("/version", axum_get(mock_docker_version))
            .route("/v1.41/images/create", axum_post(mock_docker_pull))
            .route("/v1.41/images/{*rest}", axum_get(mock_docker_image))
            .route("/v1.41/distribution/{*rest}", axum_get(mock_docker_distribution))
            .route("/v1.41/containers/create", axum_post(mock_docker_create))
            .route("/v1.41/containers/{id}/start", axum_post(mock_docker_start))
            .route("/v1.41/containers/{id}/stop", axum_post(mock_docker_stop))
            .route("/v1.41/containers/{id}/logs", axum_get(mock_docker_logs))
            .route("/v1.41/containers/{id}/json", axum_get(mock_docker_inspect))
            .route("/v1.41/containers/{id}", axum_delete(mock_docker_delete))
            .route("/v1.41/networks", axum_get(mock_docker_networks))
            .with_state(state)
    }

    fn mock_container_count(st: &MockDockerState) -> usize {
        st.containers.lock().unwrap().len()
    }

    fn mock_single_container_body(st: &MockDockerState) -> serde_json::Value {
        let guard = st.containers.lock().unwrap();
        guard
            .values()
            .next()
            .map(|container| container.body.clone())
            .unwrap_or(serde_json::Value::Null)
    }

    async fn test_admin_state() -> (AppState, String, String, reqwest::Client) {
        let mut cfg = ServerConfig::from_env();
        cfg.host = "127.0.0.1".into();
        cfg.port = 0;
        cfg.upstream_url = "http://127.0.0.9".into();
        cfg.upstream_token = String::new();
        cfg.admin_password = Some("test-admin-secret".into());
        cfg.db_path = ":memory:".into();
        cfg.dev_frontend_url = None;
        cfg.docker_api_url = String::new();
        cfg.docker_network = String::new();
        let test_dir_serial = TEST_DIR_SERIAL.fetch_add(1, MockOrdering::Relaxed);
        cfg.converters_dir = std::env::temp_dir().join(format!(
            "subgate-converters-test-{}-{}",
            crate::db::now_ms(),
            test_dir_serial
        ))
        .to_string_lossy()
        .to_string();
        cfg.default_settings.rate_limit_enabled = false;
        cfg.default_settings.snapshot_enabled = false;
        let state = AppState::new(cfg).unwrap();
        let (public_base, admin_base) = spawn_dual(state.clone()).await;
        (state, public_base, admin_base, Client::new())
    }

    async fn disable_seeded_backend(
        client: &reqwest::Client,
        admin_base: &str,
    ) {
        let backends: serde_json::Value = client
            .get(format!("{admin_base}/api/admin/backends"))
            .bearer_auth("test-admin-secret")
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let seeded_id = backends["items"][0]["id"].as_i64().unwrap();
        let res = client
            .patch(format!("{admin_base}/api/admin/backends/{seeded_id}"))
            .bearer_auth("test-admin-secret")
            .json(&json!({ "enabled": false }))
            .send()
            .await
            .unwrap();
        assert!(res.status().is_success());
    }

    #[tokio::test]
    async fn managed_docker_converters_update_rollback_autoupdate_and_suggestions() {
        let port_listener_a = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port_listener_b = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let conv_port = port_listener_a.local_addr().unwrap().port();
        let proc_port = port_listener_b.local_addr().unwrap().port();
        let _ = proc_port;
        drop(port_listener_a);
        drop(port_listener_b);

        let docker_state = MockDockerState::new();
        let docker_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let docker_addr = docker_listener.local_addr().unwrap();
        let docker_router = mock_docker_router(docker_state.clone());
        tokio::spawn(async move {
            axum::serve(docker_listener, docker_router).await.unwrap();
        });
        let docker_base = format!("http://{docker_addr}");

        let (state, public_base, admin_base, client) = test_admin_state().await;
        let auth = |req: reqwest::RequestBuilder| req.bearer_auth("test-admin-secret");
        disable_seeded_backend(&client, &admin_base).await;

        // Converter settings save + connectivity test.
        let saved = auth(client.put(format!("{admin_base}/api/admin/converters/settings")))
            .json(&json!({ "dockerApiUrl": docker_base, "dockerNetwork": "bridge" }))
            .send().await.unwrap();
        assert_eq!(saved.status(), StatusCode::OK);
        let tested: serde_json::Value = auth(client
            .post(format!("{admin_base}/api/admin/converters/settings/test")))
            .json(&json!({}))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(tested["ok"], true, "{tested}");
        assert_eq!(tested["resolvedNetwork"], "bridge");
        assert!(tested["networks"].as_array().unwrap().iter().any(|n| n == "DockerBridge"));

        let docker_networks: serde_json::Value = auth(client
            .get(format!("{admin_base}/api/admin/converters/docker/networks")))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(docker_networks["ok"], true, "{docker_networks}");
        assert!(
            docker_networks["networks"]
                .as_array()
                .unwrap()
                .iter()
                .any(|n| n == "DockerBridge")
        );

        let catalog: serde_json::Value = auth(client.get(format!("{admin_base}/api/admin/converters/catalog")))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(catalog["engines"].as_array().unwrap().len(), 2);
        assert_eq!(catalog["engines"][0]["id"], "subconverter");
        assert!(catalog["warnings"].as_array().unwrap().iter().any(|w| w.as_str().unwrap().contains("docker-socket-proxy")));

        // Install managed docker subconverter instance.
        let install = auth(client.post(format!("{admin_base}/api/admin/converters")))
            .json(&json!({
                "name": "dock1",
                "engine": "subconverter",
                "driver": "docker",
                "image": "mock/subconverter:latest",
                "port": conv_port,
                "env": { "SUBCONVERTER_FEATURE": "1" },
                "dockerConfig": {
                    "network": "DockerBridge",
                    "mounts": [{ "source": "/srv/subgate/conf", "target": "/etc/subconverter", "readOnly": true }],
                    "ports": [{ "hostIp": "127.0.0.1", "hostPort": 18888, "containerPort": conv_port, "protocol": "tcp" }],
                    "dns": ["1.1.1.1", "2606:4700:4700::1111"],
                    "extraHosts": [{ "host": "host.docker.internal", "ip": "host-gateway" }],
                    "restartPolicy": "on-failure"
                },
                "autoUpdate": true,
                "updateIntervalSec": 60
            }))
            .send().await.unwrap();
        let install_status = install.status();
        let installed: serde_json::Value = install.json().await.unwrap();
        assert_eq!(install_status, StatusCode::OK, "docker install failed: {installed}");
        assert_eq!(installed["instance"]["status"], "running");
        assert_eq!(installed["instance"]["currentDigest"], "sha256:digest01");
        assert_eq!(installed["instance"]["imageId"], "sha256:image01");
        let dock_id = installed["instance"]["id"].as_i64().unwrap();
        let converter_metrics = auth(client.get(format!("{admin_base}/metrics")))
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap();
        assert!(converter_metrics.contains("subgate_converters_total 1"), "{converter_metrics}");
        assert!(converter_metrics.contains("subgate_converters_running 1"));
        let expected_metric = format!(
            "subgate_converter_up{{converter=\"dock1\",id=\"{dock_id}\",engine=\"subconverter\",driver=\"docker\"}} 1"
        );
        assert!(converter_metrics.contains(&expected_metric), "{converter_metrics}");
        let dock_backend_id = installed["instance"]["backendId"].as_i64().unwrap();
        let dock_url1 = installed["instance"]["url"].as_str().unwrap().to_string();
        assert!(dock_url1.starts_with("http://127.0.0."), "{dock_url1}");
        assert_eq!(mock_container_count(&docker_state), 1);
        assert_eq!(installed["instance"]["dockerConfig"]["network"], "DockerBridge");
        assert_eq!(installed["instance"]["dockerConfig"]["restartPolicy"], "on-failure");
        let body1 = mock_single_container_body(&docker_state);
        assert_eq!(body1["HostConfig"]["NetworkMode"], "DockerBridge");
        assert_eq!(
            body1["HostConfig"]["Binds"][0],
            "/srv/subgate/conf:/etc/subconverter:ro"
        );
        let port_key = format!("{conv_port}/tcp");
        assert_eq!(body1["ExposedPorts"].get(&port_key).is_some(), true, "{body1}");
        assert_eq!(
            body1["HostConfig"]["PortBindings"][&port_key][0]["HostIp"],
            "127.0.0.1"
        );
        assert_eq!(
            body1["HostConfig"]["PortBindings"][&port_key][0]["HostPort"],
            "18888"
        );
        assert_eq!(body1["HostConfig"]["DNS"][0], "1.1.1.1");
        assert_eq!(
            body1["HostConfig"]["ExtraHosts"][0],
            "host.docker.internal:host-gateway"
        );
        assert_eq!(body1["HostConfig"]["RestartPolicy"]["Name"], "on-failure");
        assert!(
            body1["Env"]
                .as_array()
                .unwrap()
                .iter()
                .any(|item| item == "SUBCONVERTER_FEATURE=1")
        );
        assert!(
            body1["NetworkingConfig"]["EndpointsConfig"]["DockerBridge"]["Aliases"]
                .as_array()
                .unwrap()
                .iter()
                .any(|item| item.as_str().unwrap().starts_with("subgate-dock1-"))
        );

        // Container config validation and live reconfigure (rebuilds container, keeps traffic working).
        let bad_config = auth(client
            .patch(format!("{admin_base}/api/admin/converters/{dock_id}")))
            .json(&json!({
                "dockerConfig": { "mounts": [{ "source": "/srv/x", "target": "relative/path" }] }
            }))
            .send().await.unwrap();
        assert_eq!(bad_config.status(), StatusCode::BAD_REQUEST);
        let reconfigured: serde_json::Value = auth(client
            .patch(format!("{admin_base}/api/admin/converters/{dock_id}")))
            .json(&json!({
                "dockerConfig": {
                    "network": "DockerBridge",
                    "mounts": [{ "source": "/srv/subgate/conf2", "target": "/etc/subconverter", "readOnly": false }],
                    "ports": [{ "hostIp": "0.0.0.0", "hostPort": 18889, "containerPort": conv_port, "protocol": "tcp" }],
                    "dns": ["8.8.8.8"],
                    "extraHosts": [],
                    "restartPolicy": "always"
                }
            }))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(reconfigured["ok"], true, "{reconfigured}");
        assert_eq!(reconfigured["instance"]["status"], "running");
        assert_eq!(reconfigured["instance"]["dockerConfig"]["restartPolicy"], "always");
        let dock_url_reconfigured = reconfigured["instance"]["url"].as_str().unwrap().to_string();
        assert_ne!(dock_url1, dock_url_reconfigured);
        assert_eq!(mock_container_count(&docker_state), 1);
        let body_re = mock_single_container_body(&docker_state);
        assert_eq!(
            body_re["HostConfig"]["Binds"][0],
            "/srv/subgate/conf2:/etc/subconverter:rw"
        );
        assert_eq!(body_re["HostConfig"]["DNS"][0], "8.8.8.8");
        assert_eq!(body_re["HostConfig"]["RestartPolicy"]["Name"], "always");
        let res = client
            .get(format!("{public_base}/sub?target=clash&url=https%3A%2F%2Fexample.com%2Fsub&cb=afterreconfig"))
            .send().await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        assert!(res.text().await.unwrap().contains("subgate-dock1"));

        // Managed backend is protected from direct mutation/deletion.
        let mutate_managed = auth(client.patch(format!("{admin_base}/api/admin/backends/{dock_backend_id}")))
            .json(&json!({ "url": "http://127.0.0.1:9" }))
            .send().await.unwrap();
        assert!(!mutate_managed.status().is_success());
        let delete_managed = auth(client.delete(format!("{admin_base}/api/admin/backends/{dock_backend_id}")))
            .send().await.unwrap();
        assert!(!delete_managed.status().is_success());

        // Public traffic flows through the managed backend.
        for index in 0..6 {
            let res = client
                .get(format!("{public_base}/sub?target=clash&url=https%3A%2F%2Fexample.com%2Fsub&cb=sug{index}"))
                .send().await.unwrap();
            assert_eq!(res.status(), StatusCode::OK);
            let body = res.text().await.unwrap();
            assert!(body.contains("subgate-dock1"), "unexpected body: {body}");
        }

        let suggestions: serde_json::Value = auth(client.get(format!("{admin_base}/api/admin/backends/weight-suggestions")))
            .send().await.unwrap().json().await.unwrap();
        let sug_items = suggestions["items"].as_array().unwrap();
        let dock_sug = sug_items.iter().find(|item| item["backendId"] == dock_backend_id)
            .expect("dock1 suggestion present");
        assert!(dock_sug["requests"].as_u64().unwrap() >= 6);
        assert!(dock_sug["suggestedWeight"].as_u64().unwrap() >= 1);
        assert!(dock_sug["rationale"].as_str().unwrap().contains("成功率"));
        assert!(suggestions["notes"].as_array().unwrap().iter().any(|n| n.as_str().unwrap().contains("不会自动修改")));

        // Check-update reports no update, then mock registry advances.
        let chk: serde_json::Value = auth(client
            .post(format!("{admin_base}/api/admin/converters/{dock_id}/check-update")))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(chk["updateAvailable"], false, "{chk}");
        *docker_state.remote_digest.lock().unwrap() = "sha256:digest02".into();
        *docker_state.remote_image_id.lock().unwrap() = "sha256:image02".into();
        let chk2: serde_json::Value = auth(client
            .post(format!("{admin_base}/api/admin/converters/{dock_id}/check-update")))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(chk2["updateAvailable"], true, "{chk2}");
        assert_eq!(chk2["latest"], "sha256:digest02");

        // Blue-green update: new container healthy, backend switched, old container removed.
        let updated: serde_json::Value = auth(client
            .post(format!("{admin_base}/api/admin/converters/{dock_id}/update")))
            .json(&json!({}))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(updated["updated"], true, "update failed: {updated}");
        assert_eq!(updated["instance"]["currentDigest"], "sha256:digest02");
        assert_eq!(updated["instance"]["hasPreviousVersion"], true);
        let dock_url2 = updated["instance"]["url"].as_str().unwrap().to_string();
        assert_ne!(dock_url1, dock_url2);
        assert_eq!(mock_container_count(&docker_state), 1);
        let res = client
            .get(format!("{public_base}/sub?target=clash&url=https%3A%2F%2Fexample.com%2Fsub&cb=afterupdate"))
            .send().await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        assert!(res.text().await.unwrap().contains("subgate-dock1"));

        // Failed update (health check fails) keeps old version running and cleans up the new container.
        *docker_state.remote_digest.lock().unwrap() = "sha256:digestbad".into();
        *docker_state.remote_image_id.lock().unwrap() = "sha256:imagebad".into();
        let bad_update = auth(client
            .post(format!("{admin_base}/api/admin/converters/{dock_id}/update")))
            .json(&json!({}))
            .send().await.unwrap();
        assert!(!bad_update.status().is_success(), "bad update must fail");
        let bad_body: serde_json::Value = bad_update.json().await.unwrap();
        assert_eq!(bad_body["instance"]["status"], "running");
        assert_eq!(bad_body["instance"]["currentDigest"], "sha256:digest02");
        assert_eq!(bad_body["instance"]["url"], dock_url2);
        assert_eq!(mock_container_count(&docker_state), 1);
        assert!(bad_body["instance"]["lastError"].as_str().unwrap().contains("更新失败"));
        let res = client
            .get(format!("{public_base}/sub?target=clash&url=https%3A%2F%2Fexample.com%2Fsub&cb=afterbad"))
            .send().await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        assert!(res.text().await.unwrap().contains("subgate-dock1"));

        // Rollback restores previous image and a healthy container.
        let rolled: serde_json::Value = auth(client
            .post(format!("{admin_base}/api/admin/converters/{dock_id}/rollback")))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(rolled["ok"], true, "rollback failed: {rolled}");
        assert_eq!(rolled["instance"]["currentDigest"], "sha256:digest01");
        assert_eq!(rolled["instance"]["imageId"], "sha256:image01");
        assert_eq!(rolled["instance"]["hasPreviousVersion"], true);
        assert_eq!(mock_container_count(&docker_state), 1);
        let res = client
            .get(format!("{public_base}/sub?target=clash&url=https%3A%2F%2Fexample.com%2Fsub&cb=afterrollback"))
            .send().await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        assert!(res.text().await.unwrap().contains("subgate-dock1"));

        // Stop / start lifecycle with logs.
        let stopped: serde_json::Value = auth(client
            .post(format!("{admin_base}/api/admin/converters/{dock_id}/stop")))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(stopped["instance"]["status"], "stopped");
        let backends_after_stop: serde_json::Value = auth(client.get(format!("{admin_base}/api/admin/backends")))
            .send().await.unwrap().json().await.unwrap();
        let managed_backend = backends_after_stop["items"].as_array().unwrap()
            .iter().find(|item| item["id"] == dock_backend_id).unwrap();
        assert_eq!(managed_backend["enabled"], false);
        let started: serde_json::Value = auth(client
            .post(format!("{admin_base}/api/admin/converters/{dock_id}/start")))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(started["instance"]["status"], "running", "{started}");
        let logs: serde_json::Value = auth(client
            .get(format!("{admin_base}/api/admin/converters/{dock_id}/logs?tail=10")))
            .send().await.unwrap().json().await.unwrap();
        assert!(logs["logs"].as_str().unwrap().contains("mock-log-line"));

        // Reconfiguring a stopped instance drops the stale container and rebuilds on next start.
        let stopped_again: serde_json::Value = auth(client
            .post(format!("{admin_base}/api/admin/converters/{dock_id}/stop")))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(stopped_again["instance"]["status"], "stopped");
        let stopped_cfg: serde_json::Value = auth(client
            .patch(format!("{admin_base}/api/admin/converters/{dock_id}")))
            .json(&json!({
                "dockerConfig": {
                    "network": "DockerBridge",
                    "mounts": [],
                    "ports": [],
                    "dns": ["9.9.9.9"],
                    "extraHosts": [],
                    "restartPolicy": "unless-stopped"
                }
            }))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(stopped_cfg["ok"], true, "{stopped_cfg}");
        assert_eq!(stopped_cfg["instance"]["status"], "stopped");
        assert_eq!(stopped_cfg["instance"]["dockerConfig"]["dns"][0], "9.9.9.9");
        assert_eq!(mock_container_count(&docker_state), 0);
        *docker_state.remote_digest.lock().unwrap() = "sha256:digest01".into();
        *docker_state.remote_image_id.lock().unwrap() = "sha256:image01".into();
        docker_state
            .image_refs
            .lock()
            .unwrap()
            .insert("mock/subconverter:latest".into(), "sha256:image01".into());
        let restarted: serde_json::Value = auth(client
            .post(format!("{admin_base}/api/admin/converters/{dock_id}/start")))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(restarted["instance"]["status"], "running", "{restarted}");
        assert_eq!(mock_container_count(&docker_state), 1);
        let body_stopped_re = mock_single_container_body(&docker_state);
        assert_eq!(body_stopped_re["HostConfig"]["DNS"][0], "9.9.9.9");
        assert_eq!(body_stopped_re["HostConfig"]["RestartPolicy"]["Name"], "unless-stopped");

        // Install adapter container: capabilities are probed from /capabilities, /convert protocol works.
        *docker_state.remote_digest.lock().unwrap() = "sha256:digest04".into();
        *docker_state.remote_image_id.lock().unwrap() = "sha256:image04".into();
        let install_adapter = auth(client.post(format!("{admin_base}/api/admin/converters")))
            .json(&json!({
                "name": "adapt1",
                "engine": "adapter",
                "driver": "docker",
                "image": "mock/adapter:latest",
                "port": conv_port
            }))
            .send().await.unwrap();
        let adapter_status = install_adapter.status();
        let adapter_installed: serde_json::Value = install_adapter.json().await.unwrap();
        assert_eq!(adapter_status, StatusCode::OK, "adapter install failed: {adapter_installed}");
        assert_eq!(adapter_installed["instance"]["status"], "running");
        let adapter_id = adapter_installed["instance"]["id"].as_i64().unwrap();
        let adapter_backend_id = adapter_installed["instance"]["backendId"].as_i64().unwrap();
        let caps = &adapter_installed["instance"]["capabilities"];
        assert_eq!(caps["source"], "adapter");
        assert!(caps["targets"].as_array().unwrap().iter().any(|t| t == "sing-box"));
        assert!(caps["features"].as_array().unwrap().iter().any(|f| f == "rename"));

        let adapter_res = client
            .get(format!("{public_base}/sub?target=custom-proto&url=https%3A%2F%2Fexample.com%2Fsub&cb=managedadapter"))
            .send().await.unwrap();
        assert_eq!(adapter_res.status(), StatusCode::OK);
        assert_eq!(
            adapter_res.headers().get("subscription-userinfo").and_then(|v| v.to_str().ok()),
            Some("upload=1; download=2; total=3")
        );
        assert!(adapter_res.headers().get("set-cookie").is_none());
        let adapter_text = adapter_res.text().await.unwrap();
        assert!(adapter_text.contains("-adapter-custom-proto"), "unexpected adapter body: {adapter_text}");

        let adapter_action: serde_json::Value = auth(client
            .post(format!("{admin_base}/api/admin/backends/{adapter_backend_id}/action")))
            .json(&json!({ "action": "readconf" }))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(adapter_action["ok"], true);
        assert_eq!(adapter_action["body"], "action:readconf");

        // Auto-update sweep: dock1 is due, mock registry advances to digest03.
        if let Some(mut record) = state.db.get_converter(dock_id).unwrap() {
            record.last_checked_at = Some(crate::db::now_ms() - 10 * 60 * 1000);
            state.db.update_converter(&record).unwrap();
        }
        *docker_state.remote_digest.lock().unwrap() = "sha256:digest03".into();
        *docker_state.remote_image_id.lock().unwrap() = "sha256:image03".into();
        let sweep: serde_json::Value = auth(client
            .post(format!("{admin_base}/api/admin/converters/auto-update/run")))
            .send().await.unwrap().json().await.unwrap();
        let results = sweep["results"].as_array().unwrap();
        assert!(
            results.iter().any(|r| r["name"] == "dock1" && r["updated"] == true),
            "auto update sweep did not update dock1: {sweep}"
        );
        let dock_after_sweep: serde_json::Value = auth(client
            .get(format!("{admin_base}/api/admin/converters/{dock_id}")))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(dock_after_sweep["instance"]["currentDigest"], "sha256:digest03");
        let res = client
            .get(format!("{public_base}/sub?target=clash&url=https%3A%2F%2Fexample.com%2Fsub&cb=aftersweep"))
            .send().await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        assert!(res.text().await.unwrap().contains("subgate-dock1"));

        // Uninstall removes containers and managed backends.
        let del_adapter = auth(client.delete(format!("{admin_base}/api/admin/converters/{adapter_id}")))
            .send().await.unwrap();
        assert!(del_adapter.status().is_success());
        let del_dock = auth(client.delete(format!("{admin_base}/api/admin/converters/{dock_id}")))
            .send().await.unwrap();
        assert!(del_dock.status().is_success());
        assert_eq!(mock_container_count(&docker_state), 0);
        let backends_final: serde_json::Value = auth(client.get(format!("{admin_base}/api/admin/backends")))
            .send().await.unwrap().json().await.unwrap();
        let items_final = backends_final["items"].as_array().unwrap();
        assert!(!items_final.iter().any(|item| item["id"] == dock_backend_id || item["id"] == adapter_backend_id));
        let _ = std::fs::remove_dir_all(&state.config.converters_dir);
    }

    #[tokio::test]
    async fn bind_deployed_converter_reuses_runtime_and_capabilities() {
        let port_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let conv_port = port_listener.local_addr().unwrap().port();
        drop(port_listener);
        let docker_state = MockDockerState::new();
        let docker_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let docker_addr = docker_listener.local_addr().unwrap();
        let docker_router = mock_docker_router(docker_state.clone());
        tokio::spawn(async move {
            axum::serve(docker_listener, docker_router).await.unwrap();
        });
        let docker_base = format!("http://{docker_addr}");
        let (state, public_base, admin_base, client) = test_admin_state().await;
        let auth = |req: reqwest::RequestBuilder| req.bearer_auth("test-admin-secret");
        disable_seeded_backend(&client, &admin_base).await;
        let saved = auth(client.put(format!("{admin_base}/api/admin/converters/settings")))
            .json(&json!({ "dockerApiUrl": docker_base, "dockerNetwork": "bridge" }))
            .send().await.unwrap();
        assert_eq!(saved.status(), StatusCode::OK);

        let install = auth(client.post(format!("{admin_base}/api/admin/converters")))
            .json(&json!({
                "name": "bind1",
                "engine": "subconverter",
                "driver": "docker",
                "image": "mock/subconverter:latest",
                "port": conv_port
            }))
            .send().await.unwrap();
        let install_status = install.status();
        let installed: serde_json::Value = install.json().await.unwrap();
        assert_eq!(install_status, StatusCode::OK, "install failed: {installed}");
        let conv_id = installed["instance"]["id"].as_i64().unwrap();
        let old_backend_id = installed["instance"]["backendId"].as_i64().unwrap();

        // Managed backend can be adjusted without resending URL/token/engine/capabilities.
        let edit_res = auth(client.patch(format!("{admin_base}/api/admin/backends/{old_backend_id}")))
            .json(&json!({
                "name": "转换器:bind1",
                "weight": 55,
                "enabled": true,
                "drain": false,
                "timeoutMs": 0,
                "tags": "东京,主力"
            }))
            .send().await.unwrap();
        assert_eq!(edit_res.status(), StatusCode::OK);
        let backends_after_edit: serde_json::Value = auth(client.get(format!("{admin_base}/api/admin/backends")))
            .send().await.unwrap().json().await.unwrap();
        let managed_edit = backends_after_edit["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["id"] == old_backend_id)
            .expect("managed backend present");
        assert_eq!(managed_edit["weight"], 55);
        assert!(managed_edit["tags"].as_str().unwrap().contains("东京"));
        assert_eq!(managed_edit["source"], "managed");

        // Binding an already-linked converter is idempotent and applies overrides without duplicating.
        let linked: serde_json::Value = auth(client
            .post(format!("{admin_base}/api/admin/converters/{conv_id}/bind-backend")))
            .json(&json!({ "weight": 42, "timeoutMs": 5000, "tags": "东京,主力" }))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(linked["ok"], true, "{linked}");
        assert_eq!(linked["alreadyLinked"], true);
        assert_eq!(linked["backendId"], old_backend_id);
        assert_eq!(linked["backend"]["weight"], 42);
        assert_eq!(linked["backend"]["timeoutMs"], 5000);
        let linked_tags = linked["backend"]["tags"].as_str().unwrap();
        assert!(linked_tags.contains("managed") && linked_tags.contains("subconverter") && linked_tags.contains("东京"));
        assert!(linked["backend"]["capabilities"]["targets"]
            .as_array()
            .unwrap()
            .iter()
            .any(|target| target == "clash"));

        // Simulate a legacy/unbound instance: binding recreates the managed backend from converter runtime and capabilities.
        let backends_before_unlink = state.db.list_backends().unwrap().len();
        let mut record = state.db.get_converter(conv_id).unwrap().unwrap();
        record.backend_id = None;
        state.db.update_converter(&record).unwrap();
        state.db.delete_backend(old_backend_id).unwrap();
        crate::admin::reload_pool_from_db(&state).unwrap();
        let rebound: serde_json::Value = auth(client
            .post(format!("{admin_base}/api/admin/converters/{conv_id}/bind-backend")))
            .json(&json!({ "weight": 37, "enabled": true, "timeoutMs": 8000, "tags": "高配,东京" }))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(rebound["ok"], true, "{rebound}");
        assert_eq!(rebound["alreadyLinked"], false);
        let new_backend_id = rebound["backendId"].as_i64().unwrap();
        assert_ne!(new_backend_id, old_backend_id);
        assert_eq!(rebound["instance"]["backendId"], new_backend_id);
        assert_eq!(rebound["backend"]["source"], "managed");
        assert_eq!(rebound["backend"]["engine"], "subconverter");
        assert_eq!(rebound["backend"]["weight"], 37);
        assert_eq!(rebound["backend"]["timeoutMs"], 8000);
        assert!(rebound["backend"]["url"].as_str().unwrap().starts_with("http://127.0.0."));
        let rebound_tags = rebound["backend"]["tags"].as_str().unwrap();
        assert!(rebound_tags.contains("managed") && rebound_tags.contains("subconverter") && rebound_tags.contains("高配"));
        assert!(rebound["backend"]["capabilities"]["targets"]
            .as_array()
            .unwrap()
            .iter()
            .any(|target| target == "clash"), "{rebound}");
        assert_eq!(state.db.list_backends().unwrap().len(), backends_before_unlink);
        let res = client
            .get(format!("{public_base}/sub?target=clash&url=https%3A%2F%2Fexample.com%2Fsub&cb=boundrebind"))
            .send().await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        assert!(res.text().await.unwrap().contains("subgate-bind1"));

        // Binding a stopped/unbound converter returns a clear error instead of a broken backend.
        let stopped = auth(client.post(format!("{admin_base}/api/admin/converters/{conv_id}/stop")))
            .send().await.unwrap();
        assert_eq!(stopped.status(), StatusCode::OK);
        let mut record = state.db.get_converter(conv_id).unwrap().unwrap();
        record.backend_id = None;
        state.db.update_converter(&record).unwrap();
        state.db.delete_backend(new_backend_id).unwrap();
        crate::admin::reload_pool_from_db(&state).unwrap();
        let failed = auth(client
            .post(format!("{admin_base}/api/admin/converters/{conv_id}/bind-backend")))
            .json(&json!({}))
            .send().await.unwrap();
        assert_eq!(failed.status(), StatusCode::BAD_REQUEST);
        let failed_body: serde_json::Value = failed.json().await.unwrap();
        assert!(failed_body["error"].as_str().unwrap().contains("未运行"), "{failed_body}");
        let _ = std::fs::remove_dir_all(&state.config.converters_dir);
    }

    #[tokio::test]
    async fn managed_process_converter_update_rollback_and_lifecycle() {
        let script_v1 = r#"const port = Number(process.env.TEST_PORT); Bun.serve({ hostname: "127.0.0.1", port, fetch(req) { const p = new URL(req.url).pathname; if (p === "/version") return new Response("mock-process-v1"); if (p === "/sub") return new Response("proxies:\n  - name: proc-node-v1\n", { headers: { "content-type": "text/plain; charset=utf-8" } }); return new Response("not found", { status: 404 }); } });"#;
        let script_v2 = script_v1
            .replace("mock-process-v1", "mock-process-v2")
            .replace("proc-node-v1", "proc-node-v2");
        let sha_v1 = crate::converters::sha256_hex_bytes(script_v1.as_bytes());
        let sha_v2 = crate::converters::sha256_hex_bytes(script_v2.as_bytes());
        let current_script = std::sync::Arc::new(std::sync::Mutex::new(script_v1.to_string()));
        let binary_router = Router::new().route(
            "/binary/process.js",
            axum_get({
                let current = current_script.clone();
                move || {
                    let current = current.clone();
                    async move {
                        let body = current.lock().unwrap().clone();
                        Response::builder()
                            .status(StatusCode::OK)
                            .header("content-type", "application/javascript")
                            .body(Body::from(body))
                            .unwrap()
                    }
                }
            }),
        );
        let binary_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let binary_addr = binary_listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(binary_listener, binary_router).await.unwrap();
        });
        let binary_base = format!("http://{binary_addr}");

        let port_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let proc_port = port_listener.local_addr().unwrap().port();
        drop(port_listener);

        let (state, public_base, admin_base, client) = test_admin_state().await;
        let auth = |req: reqwest::RequestBuilder| req.bearer_auth("test-admin-secret");
        disable_seeded_backend(&client, &admin_base).await;

        let install = auth(client.post(format!("{admin_base}/api/admin/converters")))
            .json(&json!({
                "name": "proc1",
                "engine": "subconverter",
                "driver": "process",
                "port": proc_port,
                "command": "bun",
                "args": ["{binary}"],
                "env": { "TEST_PORT": proc_port.to_string() },
                "binaryUrl": format!("{binary_base}/binary/process.js"),
                "binarySha256": sha_v1,
                "updateIntervalSec": 60
            }))
            .send().await.unwrap();
        let install_status = install.status();
        let installed: serde_json::Value = install.json().await.unwrap();
        assert_eq!(install_status, StatusCode::OK, "process install failed: {installed}");
        assert_eq!(installed["instance"]["status"], "running");
        assert_eq!(installed["instance"]["binaryPath"].as_str().unwrap().is_empty(), false);
        assert!(installed["instance"]["url"].as_str().unwrap().contains(&proc_port.to_string()));
        let proc_id = installed["instance"]["id"].as_i64().unwrap();
        let proc_backend_id = installed["instance"]["backendId"].as_i64().unwrap();

        let health_v1 = client.get(format!("http://127.0.0.1:{proc_port}/version")).send().await.unwrap();
        assert_eq!(health_v1.status(), StatusCode::OK);
        assert!(health_v1.text().await.unwrap().contains("mock-process-v1"));

        let res = client
            .get(format!("{public_base}/sub?target=clash&url=https%3A%2F%2Fexample.com%2Fsub&cb=proc1"))
            .send().await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        assert!(res.text().await.unwrap().contains("proc-node-v1"));

        let chk: serde_json::Value = auth(client
            .post(format!("{admin_base}/api/admin/converters/{proc_id}/check-update")))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(chk["updateAvailable"], false, "{chk}");

        // New binary published: check detects different hash; wrong SHA256 is rejected.
        *current_script.lock().unwrap() = script_v2.clone();
        let chk2: serde_json::Value = auth(client
            .post(format!("{admin_base}/api/admin/converters/{proc_id}/check-update")))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(chk2["updateAvailable"], true, "{chk2}");
        assert_eq!(chk2["latest"], sha_v2);

        let wrong_sha = auth(client
            .post(format!("{admin_base}/api/admin/converters/{proc_id}/update")))
            .json(&json!({ "sha256": "0".repeat(64) }))
            .send().await.unwrap();
        assert!(!wrong_sha.status().is_success());
        let still_v1 = client.get(format!("http://127.0.0.1:{proc_port}/version")).send().await.unwrap();
        assert!(still_v1.text().await.unwrap().contains("mock-process-v1"));

        let updated: serde_json::Value = auth(client
            .post(format!("{admin_base}/api/admin/converters/{proc_id}/update")))
            .json(&json!({ "sha256": sha_v2 }))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(updated["updated"], true, "process update failed: {updated}");
        assert_eq!(updated["instance"]["hasPreviousVersion"], true);
        let health_v2 = client.get(format!("http://127.0.0.1:{proc_port}/version")).send().await.unwrap();
        assert!(health_v2.text().await.unwrap().contains("mock-process-v2"));
        let res = client
            .get(format!("{public_base}/sub?target=clash&url=https%3A%2F%2Fexample.com%2Fsub&cb=proc2"))
            .send().await.unwrap();
        assert!(res.text().await.unwrap().contains("proc-node-v2"));

        let rolled: serde_json::Value = auth(client
            .post(format!("{admin_base}/api/admin/converters/{proc_id}/rollback")))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(rolled["ok"], true, "process rollback failed: {rolled}");
        let health_back = client.get(format!("http://127.0.0.1:{proc_port}/version")).send().await.unwrap();
        assert!(health_back.text().await.unwrap().contains("mock-process-v1"));

        let stopped: serde_json::Value = auth(client
            .post(format!("{admin_base}/api/admin/converters/{proc_id}/stop")))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(stopped["instance"]["status"], "stopped");
        let started: serde_json::Value = auth(client
            .post(format!("{admin_base}/api/admin/converters/{proc_id}/start")))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(started["instance"]["status"], "running", "{started}");
        let health_restarted = client.get(format!("http://127.0.0.1:{proc_port}/version")).send().await.unwrap();
        assert!(health_restarted.text().await.unwrap().contains("mock-process-v1"));

        let logs: serde_json::Value = auth(client
            .get(format!("{admin_base}/api/admin/converters/{proc_id}/logs?tail=20")))
            .send().await.unwrap().json().await.unwrap();
        assert!(logs["logs"].is_string());

        let deleted = auth(client.delete(format!("{admin_base}/api/admin/converters/{proc_id}")))
            .send().await.unwrap();
        assert!(deleted.status().is_success());
        let backends: serde_json::Value = auth(client.get(format!("{admin_base}/api/admin/backends")))
            .send().await.unwrap().json().await.unwrap();
        assert!(!backends["items"].as_array().unwrap().iter().any(|item| item["id"] == proc_backend_id));
        let _ = std::fs::remove_dir_all(&state.config.converters_dir);
    }
}
