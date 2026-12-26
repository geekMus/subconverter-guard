use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use axum::body::Body;
use axum::extract::{ConnectInfo, State};
use axum::http::{header, HeaderMap, HeaderName, HeaderValue, Method, Request, StatusCode};
use axum::middleware::{Next, map_response};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{delete, get, patch, post, put};
use axum::{Json, Router};
use tokio::sync::broadcast;

use crate::admin;
use crate::alert::{AlertManager, AlertSettings};
use crate::assets::{serve_admin_asset, serve_public_asset, serve_public_index};
use crate::auth::{AdminCredential, SessionStore, hash_secret};
use crate::cache::ResponseCache;
use crate::config::{DEFAULT_ADMIN_PASSWORD, ServerConfig};
use crate::db::{GuardDatabase, now_ms};
use crate::geo::IpGeoResolver;
use crate::guard::GuardEngine;
use crate::ip::{TrustedProxySet, resolve_client_ip_with_set};
use crate::models::{
    PublicShortLinkCreateInput, RequestLogRecord, RoutingSettings, RuntimeSettings,
    ShortLinkCreated,
};
use crate::proxy::{
    handle_guarded_proxy, handle_guarded_short_link, is_blocked_public_admin_path,
    is_guarded_path,
};
use crate::short_links::{
    CreateShortLinkError, create_or_reuse_public_short_link, find_source_cycle_for_target,
    normalize_lookup_code, normalize_short_link_target, own_gateway_authorities,
    split_target_path,
};
use crate::upstream::{BackendPool, build_pool_from_records_with_store, probe_backend};

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RegionDiagnosticEntry {
    pub ts: i64,
    pub report: crate::region_policy::RegionPolicyReport,
}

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
    pub region_policy_applied_total: AtomicU64,
    pub region_policy_errors_total: AtomicU64,
    pub region_policy_groups_created_total: AtomicU64,
    pub region_policy_conflicts_total: AtomicU64,
    pub region_policy_unmatched_total: AtomicU64,
    pub region_geo_lookups_total: AtomicU64,
    pub region_geo_cache_hits_total: AtomicU64,
    pub region_geo_timeouts_total: AtomicU64,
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
    pub http: crate::net_proxy::DynamicClient,
    pub outbound: crate::net_guard::OutboundClient,
    pub geo: Arc<IpGeoResolver>,
    pub node_geo: Arc<crate::node_geo::NodeGeoResolver>,
    pub log_tx: broadcast::Sender<RequestLogRecord>,
    region_diagnostics: Arc<Mutex<std::collections::VecDeque<RegionDiagnosticEntry>>>,
    pub pool: Arc<BackendPool>,
    pub cache: Arc<ResponseCache>,
    pub alerts: Arc<AlertManager>,
    pub started_at: Instant,
    pub metrics: Arc<Metrics>,
    pub sessions: Arc<SessionStore>,
    pub converters: Arc<crate::converters::ConverterService>,
    pub node_mask: Arc<crate::node_mask::NodeMaskService>,
    pub star: crate::star_gate::StarGateStore,
    admin_auth: Arc<RwLock<AdminCredential>>,
    settings: Arc<RwLock<Arc<RuntimeSettings>>>,
    trusted_proxies: Arc<RwLock<Arc<TrustedProxySet>>>,
    pending_totp: Arc<Mutex<Option<String>>>,
}

impl AppState {
    pub fn new(config: ServerConfig) -> rusqlite::Result<Self> {
        let db = Arc::new(GuardDatabase::open(&config.db_path)?);
        crate::converters::migrate_managed_backend_names(&db);
        let admin_auth = if let Some(hash) = db.load_admin_password_hash() {
            AdminCredential::Hashed(hash)
        } else if let Some(plain) = config.admin_password.clone() {
            AdminCredential::Plain(plain)
        } else {
            AdminCredential::Plain(DEFAULT_ADMIN_PASSWORD.to_string())
        };
        let initial_settings = db.load_settings(&config.default_settings);
        let initial_trusted_proxies =
            TrustedProxySet::parse(&initial_settings.trusted_proxies).unwrap_or_default();
        let guard = Arc::new(GuardEngine::new(db.clone()));
        let initial_proxy = crate::net_proxy::ResolvedProxy::from_settings(&initial_settings)
            .ok()
            .flatten();
        let http = crate::net_proxy::DynamicClient::new(
            crate::net_proxy::build_http_client(initial_proxy.as_ref())
                .expect("failed to build reqwest client"),
        );
        let (log_tx, _) = broadcast::channel(512);
        let geo = Arc::new(IpGeoResolver::new(db.clone(), http.clone()));
        let saved_alert = db
            .get_app_setting(crate::alert::ALERT_SETTINGS_KEY)
            .and_then(|raw| serde_json::from_str::<AlertSettings>(&raw).ok());
        let initial_alert = saved_alert
            .or_else(|| AlertSettings::from_config(&config))
            .unwrap_or_else(|| AlertSettings::disabled_default(&config));
        let outbound =
            crate::net_guard::OutboundClient::new(config.outbound_policy(), initial_proxy.as_ref())
                .expect("failed to build outbound HTTP client");
        let alerts = AlertManager::new(outbound.clone(), initial_alert);
        let total_timeout = config.upstream_timeout_ms.clamp(1_000, 300_000);
        let default_routing = RoutingSettings {
            total_timeout_ms: total_timeout,
            attempt_timeout_ms: (total_timeout / 2).clamp(500, 10_000),
            ..RoutingSettings::default()
        }
        .normalized();
        let routing = db.load_routing(&default_routing);
        crate::converters::retire_legacy_process_instances(&config, &db);
        let records = db.list_backends()?;
        let store = db.secure_store();
        let pool = Arc::new(build_pool_from_records_with_store(
            records,
            routing,
            config.secret_key.as_deref(),
            Some(&store),
            Some(alerts.clone()),
        ));

        let star = crate::star_gate::StarGateStore::new(db.clone());
        Ok(Self {
            config: Arc::new(config),
            db,
            guard,
            http,
            outbound,
            geo,
            node_geo: Arc::new(crate::node_geo::NodeGeoResolver::new()),
            log_tx,
            region_diagnostics: Arc::new(Mutex::new(std::collections::VecDeque::new())),
            pool,
            cache: Arc::new(ResponseCache::new()),
            alerts,
            started_at: Instant::now(),
            metrics: Arc::new(Metrics::default()),
            sessions: Arc::new(SessionStore::new()),
            converters: Arc::new(crate::converters::ConverterService::new()),
            node_mask: Arc::new(crate::node_mask::NodeMaskService::new()),
            star,
            admin_auth: Arc::new(RwLock::new(admin_auth)),
            settings: Arc::new(RwLock::new(Arc::new(initial_settings))),
            trusted_proxies: Arc::new(RwLock::new(Arc::new(initial_trusted_proxies))),
            pending_totp: Arc::new(Mutex::new(None)),
        })
    }

    pub fn get_settings(&self) -> Arc<RuntimeSettings> {
        Arc::clone(&self.settings.read().expect("settings rwlock poisoned"))
    }

    pub fn set_settings(&self, next: RuntimeSettings) {
        let previous = self.get_settings();
        let proxy_changed = previous.proxy_mode != next.proxy_mode
            || previous.proxy_url != next.proxy_url
            || previous.proxy_bypass != next.proxy_bypass;
        if proxy_changed
            && let Ok(proxy) = crate::net_proxy::ResolvedProxy::from_settings(&next)
        {
            if let Ok(client) = crate::net_proxy::build_http_client(proxy.as_ref()) {
                self.http.replace(client);
            }
            let _ = self.outbound.set_proxy(proxy.as_ref());
        }
        let trusted = TrustedProxySet::parse(&next.trusted_proxies).unwrap_or_default();
        if let Ok(mut guard) = self.settings.write() {
            *guard = Arc::new(next);
        }
        if let Ok(mut guard) = self.trusted_proxies.write() {
            *guard = Arc::new(trusted);
        }
    }

    pub fn record_region_diagnostic(&self, report: crate::region_policy::RegionPolicyReport) {
        if let Ok(mut guard) = self.region_diagnostics.lock() {
            guard.push_front(RegionDiagnosticEntry {
                ts: now_ms(),
                report,
            });
            while guard.len() > 24 {
                guard.pop_back();
            }
        }
    }

    pub fn region_diagnostics(&self) -> Vec<RegionDiagnosticEntry> {
        self.region_diagnostics
            .lock()
            .map(|guard| guard.iter().cloned().collect())
            .unwrap_or_default()
    }

    pub fn get_trusted_proxies(&self) -> Arc<TrustedProxySet> {
        Arc::clone(
            &self
                .trusted_proxies
                .read()
                .expect("trusted proxies rwlock poisoned"),
        )
    }

    pub fn verify_admin_password(&self, candidate: &str) -> bool {
        self.admin_auth
            .read()
            .map(|credential| credential.verify(candidate))
            .unwrap_or(false)
    }

    pub fn using_default_admin_password(&self) -> bool {
        self.admin_auth
            .read()
            .map(|credential| match &*credential {
                AdminCredential::Plain(plain) => plain == DEFAULT_ADMIN_PASSWORD,
                AdminCredential::Hashed(_) => false,
            })
            .unwrap_or(false)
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

    pub(crate) fn encrypt_secret(&self, plain: &str) -> String {
        let store = self.db.secure_store();
        crate::upstream::encrypt_token_with_store(
            plain,
            self.config.secret_key.as_deref(),
            Some(&store),
        )
    }

    pub(crate) fn decrypt_secret(&self, stored: &str) -> String {
        let store = self.db.secure_store();
        crate::upstream::decrypt_token_with_store(
            stored,
            self.config.secret_key.as_deref(),
            Some(&store),
        )
    }

    pub fn load_totp_secret(&self) -> Option<String> {
        let stored = self.db.get_app_setting("adminTotpSecret")?;
        let secret = self.decrypt_secret(&stored);
        (!secret.is_empty()).then_some(secret)
    }

    pub fn totp_enabled(&self) -> bool {
        self.load_totp_secret().is_some()
    }

    pub fn save_totp_secret(&self, secret_hex: &str) -> rusqlite::Result<()> {
        let stored = self.encrypt_secret(secret_hex);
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
        let Some(step) = crate::auth::verify_totp_code_step(
            &secret,
            code,
            (crate::db::now_ms() / 1000) as u64,
        ) else {
            return false;
        };
        self.sessions.accept_totp_step(step)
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
                let settings = state.get_settings();
                let db = state.db.clone();
                let prune_settings = Arc::clone(&settings);
                let expired = tokio::task::spawn_blocking(move || {
                    let expired = db.cleanup_expired_blacklist().unwrap_or(0);
                    let _ = db.prune_logs_older_than_days(prune_settings.log_retention_days);
                    let _ = db.prune_logs_over_max_rows(prune_settings.log_max_rows);
                    let _ = db.prune_audit(5000);
                    let _ = db.cleanup_expired_remember_tokens();
                    let _ = db.reclaim_space_if_needed(8 * 1024 * 1024);
                    expired
                })
                .await
                .unwrap_or(0);
                if expired > 0 {
                    state.guard.reload();
                }
                state.guard.prune_memory_buckets(
                    settings.rate_limit_window_sec,
                    settings.sub_id_rate_limit_window_sec,
                );
                state.sessions.cleanup();
                state.node_mask.cleanup();
            }
        })
    }

    /// Periodically probe every backend's /version endpoint and keep runtime
    /// health/version/latency data fresh.
    pub fn spawn_converter_task(&self) -> tokio::task::JoinHandle<()> {
        let state = self.clone();
        tokio::spawn(async move {
            crate::converters::migrate_managed_container_names(&state).await;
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
        let http = state.http.current();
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

/// Split an authority (Host header or URL authority) into host and optional port.
/// Bracketed IPv6 literals are kept intact, including their brackets.
fn split_host_port(authority: &str) -> (&str, Option<&str>) {
    if let Some(after_open) = authority.strip_prefix('[')
        && let Some(end) = after_open.find(']')
    {
        let host_end = end + 2;
        let host = &authority[..host_end];
        let rest = &authority[host_end..];
        return (host, rest.strip_prefix(':'));
    }
    match authority.rsplit_once(':') {
        Some((host, port)) if !host.contains(':') && !port.contains(':') => (host, Some(port)),
        _ => (authority, None),
    }
}

/// Keep loopback DEV_FRONTEND_URL usable from LAN browsers: when the Vite dev
/// origin points at loopback, rewrite its host to the host used to reach the
/// admin listener so LAN clients are sent to the same LAN address (not their
/// own loopback interface). Explicit non-loopback origins are left unchanged.
fn dev_redirect_origin(dev_origin: &str, request_host: Option<&str>) -> String {
    let dev_origin = dev_origin.trim_end_matches('/');
    let Some((scheme, rest)) = dev_origin.split_once("://") else {
        return dev_origin.to_string();
    };
    let authority = rest.split('/').next().unwrap_or(rest);
    let (dev_host, dev_port) = split_host_port(authority);
    let is_loopback = matches!(dev_host, "127.0.0.1" | "localhost" | "::1" | "[::1]");
    if !is_loopback {
        return dev_origin.to_string();
    }
    let Some(request_host) = request_host.map(str::trim).filter(|value| !value.is_empty()) else {
        return dev_origin.to_string();
    };
    let (request_hostname, _) = split_host_port(request_host);
    let valid = !request_hostname.is_empty()
        && request_hostname.chars().all(|ch| {
            ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_' | '[' | ']' | ':')
        });
    if !valid {
        return dev_origin.to_string();
    }
    match dev_port {
        Some(port) => format!("{scheme}://{request_hostname}:{port}"),
        None => format!("{scheme}://{request_hostname}"),
    }
}

/// 302 redirect used in dev when DEV_FRONTEND_URL points at the Vite dev server.
fn dev_frontend_redirect(
    dev_origin: &str,
    request_host: Option<&str>,
    path: &str,
    query_raw: &str,
) -> Response {
    let origin = dev_redirect_origin(dev_origin, request_host);
    let mut location = format!("{origin}{path}");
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

/// Target URL on the public-page Vite dev server for a "/" or "/ui/*" request.
fn dev_public_target_url(dev_origin: &str, path: &str, query_raw: &str) -> String {
    let base = dev_origin.trim_end_matches('/');
    let mapped = if path == "/" { "/ui/" } else { path };
    if query_raw.is_empty() {
        format!("{base}{mapped}")
    } else {
        format!("{base}{mapped}?{query_raw}")
    }
}

/// Proxy the public page shell and its dev assets from the public-page Vite
/// dev server. The browser keeps the public listener origin, so generated
/// subscription links still point at HOST:PORT while code edits hot-reload.
async fn dev_public_proxy_response(
    state: &AppState,
    dev_origin: &str,
    method: &Method,
    path: &str,
    query_raw: &str,
) -> Response {
    let target = dev_public_target_url(dev_origin, path, query_raw);
    let http = state.http.current();
    let upstream = http
        .request(
            if *method == Method::HEAD {
                reqwest::Method::HEAD
            } else {
                reqwest::Method::GET
            },
            &target,
        )
        .send()
        .await;
    let upstream = match upstream {
        Ok(resp) => resp,
        Err(err) => {
            return Response::builder()
                .status(StatusCode::BAD_GATEWAY)
                .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
                .header(header::CACHE_CONTROL, "no-store")
                .body(Body::from(format!(
                    "Public dev server unavailable: {}",
                    err.without_url()
                )))
                .unwrap();
        }
    };
    let status =
        StatusCode::from_u16(upstream.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
    let content_type = upstream.headers().get(header::CONTENT_TYPE).cloned();
    let location = upstream.headers().get(header::LOCATION).cloned();
    let body = if *method == Method::HEAD {
        Body::empty()
    } else {
        Body::from(upstream.bytes().await.unwrap_or_default())
    };
    let mut builder = Response::builder()
        .status(status)
        .header(header::CACHE_CONTROL, "no-store")
        .header(
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static(CSP_PUBLIC_DEV),
        );
    if let Some(value) = content_type {
        builder = builder.header(header::CONTENT_TYPE, value);
    }
    if let Some(value) = location {
        builder = builder.header(header::LOCATION, value);
    }
    builder.body(body).unwrap()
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



/// Shared shell for every browser-facing public page (home and error pages).
/// All styling, icons and scripts are inline: zero external assets, zero CDN requests.
const PUBLIC_PAGE_TEMPLATE: &str = r##"<!doctype html>
<!--
  Subgate · __COPYRIGHT__
  Source: https://github.com/geekMus/subgate
  __PROJECT_DESCRIPTION__
-->
<html lang="zh-CN" data-theme="auto">
<head>
  <meta charset="utf-8" />
  <meta name="viewport" content="width=device-width, initial-scale=1" />
  <meta name="color-scheme" content="light dark" />
  <meta name="robots" content="__ROBOTS__" />
  <meta name="application-name" content="subgate" />
  <meta name="author" content="geekMus" />
  <meta name="license" content="MIT" />
  <meta name="copyright" content="__COPYRIGHT__" />
  <meta name="source" content="https://github.com/geekMus/subgate" />
  <meta name="version" content="__VERSION__" />
  <meta name="description" content="__PROJECT_DESCRIPTION__" />
  <meta name="theme-color" media="(prefers-color-scheme: light)" content="#f1f3f8" />
  <meta name="theme-color" media="(prefers-color-scheme: dark)" content="#0a0a0a" />
  <title>__PAGE_TITLE__</title>
  <script type="application/ld+json" id="project-jsonld">__PROJECT_JSONLD__</script>
  <script type="application/json" id="app-version-info">__VERSION_INFO__</script>
  <link rel="icon" href="data:image/svg+xml;base64,PHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9IjAgMCAyNTYgMjU2Ij4KICA8ZGVmcz4KICAgIDxsaW5lYXJHcmFkaWVudCBpZD0iYnJhbmRHcmFkaWVudCIgeDE9IjI4IiB5MT0iMTQiIHgyPSIyMjgiIHkyPSIyNDIiIGdyYWRpZW50VW5pdHM9InVzZXJTcGFjZU9uVXNlIj4KICAgICAgPHN0b3Agb2Zmc2V0PSIwIiBzdG9wLWNvbG9yPSIjMUFBNzlCIi8+CiAgICAgIDxzdG9wIG9mZnNldD0iMC41MiIgc3RvcC1jb2xvcj0iIzBCN0M3NiIvPgogICAgICA8c3RvcCBvZmZzZXQ9IjEiIHN0b3AtY29sb3I9IiMwNzUxNUMiLz4KICAgIDwvbGluZWFyR3JhZGllbnQ+CiAgPC9kZWZzPgogIDxyZWN0IHg9IjQiIHk9IjQiIHdpZHRoPSIyNDgiIGhlaWdodD0iMjQ4IiByeD0iNjIiIGZpbGw9InVybCgjYnJhbmRHcmFkaWVudCkiLz4KICA8cGF0aCBkPSJNODQgNzZIMTQyYTMyIDMyIDAgMCAxIDMyIDMydjMyIiBmaWxsPSJub25lIiBzdHJva2U9IiNGRkZGRkYiIHN0cm9rZS13aWR0aD0iMjciIHN0cm9rZS1saW5lY2FwPSJyb3VuZCIgc3Ryb2tlLWxpbmVqb2luPSJyb3VuZCIvPgogIDxwYXRoIGQ9Ik0xNzIgMTgwSDExNGEzMiAzMiAwIDAgMS0zMi0zMlYxMTYiIGZpbGw9Im5vbmUiIHN0cm9rZT0iI0ZGRkZGRiIgc3Ryb2tlLXdpZHRoPSIyNyIgc3Ryb2tlLWxpbmVjYXA9InJvdW5kIiBzdHJva2UtbGluZWpvaW49InJvdW5kIi8+Cjwvc3ZnPgo=" />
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
      --cta-from: #0b7c76;
      --cta-to: #1d4ed8;
      --hero-from: #0e9384;
      --hero-via: #2563eb;
      --hero-to: #6366f1;
      --hero-ring: rgba(14, 147, 132, .28);
      --grid-dot: rgba(15, 23, 42, .12);
      --glow-teal: rgba(14, 147, 132, .18);
      --glow-blue: rgba(37, 99, 235, .14);
      --scroll-thumb: rgba(95, 110, 130, .36);
      --scroll-thumb-hover: rgba(95, 110, 130, .62);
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
        --hero-from: #5eead4;
        --hero-via: #60a5fa;
        --hero-to: #a5b4fc;
        --hero-ring: rgba(94, 234, 212, .22);
        --grid-dot: rgba(255, 255, 255, .10);
        --glow-teal: rgba(45, 212, 191, .16);
        --glow-blue: rgba(96, 165, 250, .14);
        --scroll-thumb: rgba(139, 139, 139, .40);
        --scroll-thumb-hover: rgba(139, 139, 139, .70);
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
      --hero-from: #5eead4;
      --hero-via: #60a5fa;
      --hero-to: #a5b4fc;
      --hero-ring: rgba(94, 234, 212, .22);
      --grid-dot: rgba(255, 255, 255, .10);
      --glow-teal: rgba(45, 212, 191, .16);
      --glow-blue: rgba(96, 165, 250, .14);
      --scroll-thumb: rgba(139, 139, 139, .40);
      --scroll-thumb-hover: rgba(139, 139, 139, .70);
    }
    :root[data-theme="light"] { color-scheme: light; }
    html {
      -webkit-text-size-adjust: 100%;
      text-size-adjust: 100%;
      background: var(--bg);
    }
    ::-webkit-scrollbar { width: 8px; height: 8px; }
    ::-webkit-scrollbar-track { background: transparent; }
    ::-webkit-scrollbar-thumb { border: 2px solid transparent; border-radius: 999px; background: var(--scroll-thumb); background-clip: padding-box; }
    @media (hover: hover) and (pointer: fine) {
      ::-webkit-scrollbar-thumb:hover { background-color: var(--scroll-thumb-hover); }
    }
    ::-webkit-scrollbar-corner { background: transparent; }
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
    .top { position: relative; z-index: 3; display: flex; align-items: center; gap: 10px; height: 56px; flex: 0 0 auto; }
    .home { display: inline-flex; align-items: center; gap: 8px; color: inherit; text-decoration: none; padding: 2px 4px; margin: -2px -4px; }
    .home:hover .brand { color: var(--accent); }
    .mark { width: 30px; height: 30px; flex: 0 0 auto; border-radius: 9px; overflow: hidden; background: transparent; display: block; }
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
    /* ---- Public error page (404 / 403 / 405) ---- */
    .error-stage {
      position: relative;
      padding: clamp(20px, 5vh, 56px) 0 clamp(36px, 7vh, 72px);
    }
    .error-bg {
      position: fixed;
      inset: 0;
      z-index: 0;
      overflow: hidden;
      pointer-events: none;
    }
    .error-bg::before {
      content: "";
      position: absolute;
      inset: 0;
      background-image: radial-gradient(circle, var(--grid-dot) 1px, transparent 1.3px);
      background-size: 26px 26px;
      -webkit-mask-image: radial-gradient(ellipse 68% 62% at 50% 42%, #000 8%, transparent 74%);
      mask-image: radial-gradient(ellipse 68% 62% at 50% 42%, #000 8%, transparent 74%);
    }
    .error-glow {
      position: absolute;
      border-radius: 999px;
      filter: blur(80px);
    }
    .error-glow-a {
      top: -10%;
      left: 0;
      width: min(480px, 66vw);
      height: min(480px, 66vw);
      background: var(--glow-teal);
      animation: errDrift 16s ease-in-out infinite alternate;
    }
    .error-glow-b {
      right: 0;
      bottom: -20%;
      width: min(520px, 70vw);
      height: min(520px, 70vw);
      background: var(--glow-blue);
      animation: errDrift 20s ease-in-out infinite alternate-reverse;
    }
    @keyframes errDrift {
      from { transform: translate3d(-14px, -10px, 0) scale(.94); }
      to { transform: translate3d(16px, 14px, 0) scale(1.08); }
    }
    .error-hero {
      position: relative;
      z-index: 1;
      display: flex;
      flex-direction: column;
      align-items: center;
      width: min(720px, 100%);
      text-align: center;
    }
    .error-pill {
      display: inline-flex;
      align-items: center;
      gap: 8px;
      margin: 0 0 clamp(16px, 4vh, 28px);
      padding: 6px 13px 6px 11px;
      border: 1px solid var(--line);
      border-radius: 999px;
      background: var(--card);
      background: color-mix(in srgb, var(--card) 84%, transparent);
      box-shadow: var(--card-shadow);
      color: var(--ink-2);
      font-family: ui-monospace, "SF Mono", Menlo, Consolas, monospace;
      font-size: 11px;
      font-weight: 600;
      letter-spacing: .09em;
      line-height: 1.4;
      text-transform: uppercase;
      -webkit-backdrop-filter: blur(10px);
      backdrop-filter: blur(10px);
      animation: errRise .6s cubic-bezier(.22, 1, .36, 1) both;
    }
    .error-pulse {
      position: relative;
      flex: none;
      width: 7px;
      height: 7px;
      border-radius: 999px;
      background: var(--teal);
    }
    .error-pulse::after {
      content: "";
      position: absolute;
      inset: -4px;
      border: 1px solid var(--teal);
      border-radius: inherit;
      animation: errPulse 2.4s ease-out infinite;
    }
    @keyframes errPulse {
      0% { opacity: .7; transform: scale(.45); }
      70%, 100% { opacity: 0; transform: scale(1.5); }
    }
    .error-visual {
      position: relative;
      display: grid;
      place-items: center;
      width: 100%;
      padding: 4px 0 clamp(24px, 4vh, 38px);
      animation: errRise .68s cubic-bezier(.22, 1, .36, 1) .06s both;
    }
    .error-orbit {
      position: absolute;
      top: 50%;
      left: 50%;
      width: min(112%, 720px);
      height: auto;
      aspect-ratio: 640 / 300;
      transform: translate(-50%, -50%);
      overflow: visible;
      pointer-events: none;
    }
    .orbit-base {
      fill: none;
      stroke: var(--line);
      stroke-width: 1.4;
    }
    .orbit-trail {
      fill: none;
      stroke-width: 2.4;
      stroke-linecap: round;
      stroke-dasharray: 14 86;
      animation: errOrbit 13s linear infinite;
    }
    .error-orbit .stop-a { stop-color: var(--hero-from); }
    .error-orbit .stop-b { stop-color: var(--hero-via); }
    .error-orbit .stop-c { stop-color: var(--hero-to); }
    @keyframes errOrbit {
      from { stroke-dashoffset: 0; }
      to { stroke-dashoffset: -100; }
    }
    .error-code {
      position: relative;
      z-index: 1;
      padding: 0 .05em 0 .07em;
      font-family: "Segoe UI", -apple-system, BlinkMacSystemFont, "Helvetica Neue", Arial, "PingFang SC", sans-serif;
      font-size: clamp(112px, 23vw, 228px);
      font-weight: 800;
      font-variant-numeric: tabular-nums;
      letter-spacing: -.065em;
      line-height: .88;
      background: linear-gradient(118deg, var(--hero-from) 2%, var(--hero-via) 54%, var(--hero-to) 98%);
      -webkit-background-clip: text;
      background-clip: text;
      color: transparent;
      -webkit-text-fill-color: transparent;
      filter: drop-shadow(0 16px 36px var(--hero-ring));
      user-select: none;
      -webkit-user-select: none;
    }
    .error-hero h1 {
      margin: 6px 0 10px;
      color: var(--ink);
      font-size: clamp(22px, 3vw, 30px);
      font-weight: 700;
      letter-spacing: -.02em;
      line-height: 1.25;
      text-wrap: balance;
      animation: errRise .62s cubic-bezier(.22, 1, .36, 1) .14s both;
    }
    .error-desc {
      max-width: 34em;
      margin: 0;
      color: var(--ink-2);
      font-size: clamp(13px, 1.4vw, 14.5px);
      line-height: 1.72;
      text-wrap: balance;
      animation: errRise .62s cubic-bezier(.22, 1, .36, 1) .2s both;
    }
    .error-actions {
      display: flex;
      flex-wrap: wrap;
      justify-content: center;
      gap: 10px;
      margin-top: clamp(20px, 4vh, 30px);
      animation: errRise .62s cubic-bezier(.22, 1, .36, 1) .26s both;
    }
    .err-btn {
      display: inline-flex;
      align-items: center;
      justify-content: center;
      gap: 8px;
      height: 44px;
      padding: 0 20px;
      border-radius: 10px;
      font: inherit;
      font-size: 13.5px;
      font-weight: 600;
      letter-spacing: .01em;
      white-space: nowrap;
      text-decoration: none;
      cursor: pointer;
      transition: transform .18s ease, box-shadow .18s ease, background-color .18s ease, border-color .18s ease, color .18s ease, filter .18s ease;
    }
    .err-btn svg { flex: none; width: 16px; height: 16px; }
    .err-btn:hover { text-decoration: none; }
    .err-btn-primary {
      border: 1px solid transparent;
      background: linear-gradient(135deg, var(--cta-from), var(--cta-to));
      color: #fff;
      box-shadow: 0 12px 26px -14px var(--cta-to), 0 2px 4px rgba(15, 23, 42, .12);
    }
    .err-btn-primary:hover {
      transform: translateY(-1px);
      filter: brightness(1.07);
      box-shadow: 0 16px 30px -14px var(--cta-to), 0 3px 6px rgba(15, 23, 42, .14);
    }
    .err-btn-primary:active { transform: translateY(0); filter: brightness(.98); }
    .err-btn-ghost {
      border: 1px solid var(--line-strong);
      background: var(--card);
      color: var(--ink);
      box-shadow: var(--card-shadow);
    }
    .err-btn-ghost:hover {
      transform: translateY(-1px);
      border-color: var(--teal);
      background: var(--bg);
      color: var(--teal);
    }
    .err-btn-ghost:active { transform: translateY(0); }
    @keyframes errRise {
      from { opacity: 0; transform: translateY(14px); }
      to { opacity: 1; transform: translateY(0); }
    }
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
      .error-stage { padding: 12px 0 36px; }
      .error-pill { margin-bottom: 14px; font-size: 10.5px; letter-spacing: .07em; }
      .error-orbit { width: 108%; }
      .error-hero h1 { font-size: 22px; }
      .error-actions { width: 100%; max-width: 300px; flex-direction: column; gap: 8px; }
      .err-btn { width: 100%; height: 44px; }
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
<body
  data-app="subgate"
  data-source="https://github.com/geekMus/subgate"
  data-copyright="__COPYRIGHT__"
  data-author="geekMus"
  data-license="MIT"
  data-description="__PROJECT_DESCRIPTION__"
  data-version="__VERSION__"
>
<div class="shell">
  <header class="top">
    <a class="home" href="/" title="回到首页" aria-label="Subgate 首页">
      <span class="mark" aria-hidden="true"><img src="data:image/svg+xml;base64,PHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9IjAgMCAyNTYgMjU2Ij4KICA8ZGVmcz4KICAgIDxsaW5lYXJHcmFkaWVudCBpZD0iYnJhbmRHcmFkaWVudCIgeDE9IjI4IiB5MT0iMTQiIHgyPSIyMjgiIHkyPSIyNDIiIGdyYWRpZW50VW5pdHM9InVzZXJTcGFjZU9uVXNlIj4KICAgICAgPHN0b3Agb2Zmc2V0PSIwIiBzdG9wLWNvbG9yPSIjMUFBNzlCIi8+CiAgICAgIDxzdG9wIG9mZnNldD0iMC41MiIgc3RvcC1jb2xvcj0iIzBCN0M3NiIvPgogICAgICA8c3RvcCBvZmZzZXQ9IjEiIHN0b3AtY29sb3I9IiMwNzUxNUMiLz4KICAgIDwvbGluZWFyR3JhZGllbnQ+CiAgPC9kZWZzPgogIDxyZWN0IHg9IjQiIHk9IjQiIHdpZHRoPSIyNDgiIGhlaWdodD0iMjQ4IiByeD0iNjIiIGZpbGw9InVybCgjYnJhbmRHcmFkaWVudCkiLz4KICA8cGF0aCBkPSJNODQgNzZIMTQyYTMyIDMyIDAgMCAxIDMyIDMydjMyIiBmaWxsPSJub25lIiBzdHJva2U9IiNGRkZGRkYiIHN0cm9rZS13aWR0aD0iMjciIHN0cm9rZS1saW5lY2FwPSJyb3VuZCIgc3Ryb2tlLWxpbmVqb2luPSJyb3VuZCIvPgogIDxwYXRoIGQ9Ik0xNzIgMTgwSDExNGEzMiAzMiAwIDAgMS0zMi0zMlYxMTYiIGZpbGw9Im5vbmUiIHN0cm9rZT0iI0ZGRkZGRiIgc3Ryb2tlLXdpZHRoPSIyNyIgc3Ryb2tlLWxpbmVjYXA9InJvdW5kIiBzdHJva2UtbGluZWpvaW49InJvdW5kIi8+Cjwvc3ZnPgo=" alt="" width="30" height="30" draggable="false" /></span>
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
    var back = document.getElementById("error-back");
    if (back) {
      back.addEventListener("click", function () {
        if (window.history.length > 1) window.history.back();
        else window.location.href = "/";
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
<script>
  (function () {
    var info = null;
    try {
      var el = document.getElementById("app-version-info");
      info = el ? JSON.parse(el.textContent || "{}") : null;
    } catch (e) {}
    if (!info) return;
    try { Object.freeze(info); } catch (e) {}
    ["__SUBGATE_ATTRIBUTION__", "__SUBCONVERTER_GUARD_ATTRIBUTION__"].forEach(function (key) {
      try {
        Object.defineProperty(window, key, {
          value: info,
          writable: false,
          configurable: false,
          enumerable: false
        });
      } catch (e) {}
    });
    if (window.console && console.log) {
      var badge = "background:#0961e8;color:#fff;font-weight:600;padding:2px 6px;border-radius:4px";
      var plain = "color:#6b7280";
      var label = "color:#9ca3af";
      var value = "color:#0961e8;text-decoration:underline";
      var versionLabel = /^\d/.test(info.version) ? "v" + info.version : info.version;
      console.log("%c" + info.title + "%c " + versionLabel + " · " + info.copyright + " · " + info.description, badge, plain);
      console.log("%c" + "源码仓库" + "%c " + info.repository + " · " + "文档" + " " + info.docs, label, value);
      console.log("%c" + "问题反馈" + "%c " + info.issues + " · " + "控制台输入 __SUBGATE_ATTRIBUTION__ 查看结构化项目信息。", label, value);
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

fn escape_html_text(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

fn replace_html_attr(html: &str, marker: &str, value: &str) -> String {
    let Some(start) = html.find(marker) else {
        return html.to_string();
    };
    let value_start = start + marker.len();
    let Some(rel_end) = html[value_start..].find('"') else {
        return html.to_string();
    };
    let end = value_start + rel_end;
    format!("{}{}{}", &html[..value_start], value, &html[end..])
}

fn apply_public_brand(html: &str, brand_name: &str, brand_icon: &str) -> String {
    let name = brand_name.trim();
    let name = if name.is_empty() { "Subgate" } else { name };
    let escaped = escape_html_text(name);
    let mut out = html
        .replace(
            "aria-label=\"Subgate 首页\"",
            &crate::i18n::localize(&format!("aria-label=\"{} 首页\"", escaped)),
        )
        .replace(
            "<span class=\"brand\">Subgate</span>",
            &format!("<span class=\"brand\">{}</span>", escaped),
        );
    let icon = brand_icon.trim();
    if !icon.is_empty() {
        out = replace_html_attr(&out, "<link rel=\"icon\" href=\"", icon);
        out = replace_html_attr(
            &out,
            "<span class=\"mark\" aria-hidden=\"true\"><img src=\"",
            icon,
        );
    }
    out
}

const PROJECT_SOURCE: &str = "https://github.com/geekMus/subgate";
const PROJECT_DOCS: &str = "https://github.com/geekMus/subgate/blob/main/docs/GUIDE.md";
const PROJECT_RELEASES: &str = "https://github.com/geekMus/subgate/releases";
const PROJECT_ISSUES: &str = "https://github.com/geekMus/subgate/issues";
const PROJECT_DESCRIPTION: &str = "Subgate 是一个独立设计实现的订阅转换防护网关与运维控制台。";

fn project_copyright_text() -> String {
    format!("Copyright (c) {} geekMus", chrono::Local::now().format("%Y"))
}

fn project_jsonld(version: &str, description: &str) -> serde_json::Value {
    serde_json::json!({
        "@context": "https://schema.org",
        "@type": "SoftwareApplication",
        "name": "subgate",
        "description": description,
        "applicationCategory": "WebApplication",
        "codeRepository": PROJECT_SOURCE,
        "softwareVersion": version,
        "license": "https://opensource.org/licenses/MIT",
        "copyrightHolder": { "@type": "Person", "name": "geekMus" },
        "author": { "@type": "Person", "name": "geekMus" },
        "sameAs": [PROJECT_DOCS, PROJECT_RELEASES, PROJECT_ISSUES],
    })
}

fn project_attribution_info(copyright: &str, version: &str, description: &str) -> serde_json::Value {
    serde_json::json!({
        "name": "subgate",
        "title": "Subgate",
        "description": description,
        "author": "geekMus",
        "license": "MIT",
        "copyright": copyright,
        "version": version,
        "versionScheme": "date",
        "release": !version.ends_with("+dev"),
        "repository": PROJECT_SOURCE,
        "docs": PROJECT_DOCS,
        "releases": PROJECT_RELEASES,
        "issues": PROJECT_ISSUES,
    })
}

fn render_public_page(
    robots: &str,
    title: &str,
    body: &str,
    brand_name: &str,
    brand_icon: &str,
) -> String {
    let version = env!("SUBGATE_VERSION");
    let copyright = project_copyright_text();
    let description = crate::i18n::localize(PROJECT_DESCRIPTION);
    let escaped_description = escape_html_text(&description);
    let jsonld = serde_json::to_string_pretty(&project_jsonld(version, &description))
        .unwrap_or_else(|_| "{}".to_string());
    let version_info =
        serde_json::to_string(&project_attribution_info(&copyright, version, &description))
            .unwrap_or_else(|_| "{}".to_string());
    let html = PUBLIC_PAGE_TEMPLATE
        .replace("__ROBOTS__", robots)
        .replace("__PAGE_TITLE__", title)
        .replace("__COPYRIGHT__", &copyright)
        .replace("__PROJECT_DESCRIPTION__", &escaped_description)
        .replace("__VERSION__", version)
        .replace("__PROJECT_JSONLD__", &jsonld)
        .replace("__VERSION_INFO__", &version_info)
        .replace("__PAGE_BODY__", body);
    apply_public_brand(&html, brand_name, brand_icon)
}

fn render_public_error_page_with_brand(
    status: StatusCode,
    brand_name: &str,
    brand_icon: &str,
) -> String {
    let (heading, label, description) = match status {
        StatusCode::FORBIDDEN => (
            "禁止访问",
            "Forbidden",
            "你没有权限访问此页面，如需访问请联系站点管理员。",
        ),
        StatusCode::NOT_FOUND => (
            "页面不存在",
            "Not Found",
            "你访问的地址不存在，可能已被移除、更名，或链接本身有误。",
        ),
        StatusCode::METHOD_NOT_ALLOWED => (
            "请求不受支持",
            "Method Not Allowed",
            "当前请求方式不受支持，请直接通过页面入口访问。",
        ),
        _ => (
            "请求失败",
            "Request Failed",
            "服务器暂时无法完成该请求，请稍后重试。",
        ),
    };
    let code = status.as_u16();
    let heading = crate::i18n::localize(heading);
    let label = label.to_ascii_uppercase();
    let description = crate::i18n::localize(description);
    let home_label = crate::i18n::localize("返回首页");
    let back_label = crate::i18n::localize("返回上一页");
    let body = format!(
        r##"<main class="stage error-stage">
  <div class="error-bg" aria-hidden="true">
    <span class="error-glow error-glow-a"></span>
    <span class="error-glow error-glow-b"></span>
  </div>
  <section class="error-hero">
    <p class="error-pill"><span class="error-pulse" aria-hidden="true"></span>HTTP {code} · {label}</p>
    <div class="error-visual">
      <svg class="error-orbit" viewBox="0 0 640 300" fill="none" aria-hidden="true">
        <defs>
          <linearGradient id="errorOrbitGrad" x1="40" y1="40" x2="600" y2="260" gradientUnits="userSpaceOnUse">
            <stop class="stop-a" offset="0"/>
            <stop class="stop-b" offset=".55"/>
            <stop class="stop-c" offset="1"/>
          </linearGradient>
        </defs>
        <ellipse class="orbit-base" cx="320" cy="150" rx="292" ry="92"/>
        <ellipse class="orbit-trail" cx="320" cy="150" rx="292" ry="92" pathLength="100" stroke="url(#errorOrbitGrad)"/>
      </svg>
      <div class="error-code" role="img" aria-label="{code}">{code}</div>
    </div>
    <h1>{heading}</h1>
    <p class="error-desc">{description}</p>
    <div class="error-actions">
      <a class="err-btn err-btn-primary" href="/">
        <svg viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M3.5 9.7 10 3.5l6.5 6.2"/><path d="M5.4 8.5v7.6c0 .5.4.9.9.9h7.4c.5 0 .9-.4.9-.9V8.5"/></svg>
        <span>{home_label}</span>
      </a>
      <button class="err-btn err-btn-ghost" id="error-back" type="button">
        <svg viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M15.8 10H4.4"/><path d="m9.4 4.8-5 5.2 5 5.2"/></svg>
        <span>{back_label}</span>
      </button>
    </div>
  </section>
</main>"##
    );
    let name = brand_name.trim();
    let name = if name.is_empty() { "Subgate" } else { name };
    let title = format!("{code} · {}", escape_html_text(name));
    render_public_page("noindex,nofollow", &title, &body, brand_name, brand_icon)
}

#[cfg(test)]
fn render_public_error_page(status: StatusCode) -> String {
    render_public_error_page_with_brand(status, "Subgate", "")
}

fn wants_html(method: &Method, headers: &HeaderMap) -> bool {
    if *method != Method::GET && *method != Method::HEAD {
        return false;
    }
    headers
        .get(header::ACCEPT)
        .and_then(|value| value.to_str().ok())
        .map(|value| {
            value.split(',').any(|part| {
                part.trim()
                    .as_bytes()
                    .get(..9)
                    .is_some_and(|head| head.eq_ignore_ascii_case(b"text/html"))
            })
        })
        .unwrap_or(false)
}

fn public_error_response(
    method: &Method,
    headers: &HeaderMap,
    status: StatusCode,
    state: &AppState,
) -> Response {
    let head_only = *method == Method::HEAD;
    if wants_html(method, headers) {
        let settings = state.get_settings();
        let body = render_public_error_page_with_brand(
            status,
            &settings.brand_name,
            &settings.brand_icon,
        );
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
        _ if path.starts_with("/d/") => Some("GET,HEAD"),
        _ if path.starts_with("/agg/") => Some("GET,HEAD"),
        _ if path.starts_with(crate::builtin_rules::BUILTIN_RULE_ROUTE_PREFIX) => Some("GET,HEAD"),
        _ => None,
    }
}

const CSP_PUBLIC: &str = "default-src 'none'; script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; font-src 'self' data:; connect-src 'self'; base-uri 'none'; frame-ancestors 'none'; form-action 'none'";
/// Dev-only CSP for the Vite-proxied public page: allows the HMR WebSocket
/// (direct connection to the Vite port) while keeping everything else strict.
const CSP_PUBLIC_DEV: &str = "default-src 'none'; script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; font-src 'self' data:; connect-src 'self' ws:; base-uri 'none'; frame-ancestors 'none'; form-action 'none'";
const CSP_ADMIN: &str = "default-src 'self'; script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; font-src 'self' data:; connect-src 'self'; frame-src 'none'; frame-ancestors 'none'; base-uri 'self'; form-action 'self'";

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

fn public_client_ip(
    state: &AppState,
    settings: &RuntimeSettings,
    headers: &HeaderMap,
    addr: SocketAddr,
) -> String {
    let trusted_proxies = state.get_trusted_proxies();
    resolve_client_ip_with_set(
        headers,
        Some(addr.ip()),
        settings.trust_proxy,
        &trusted_proxies,
    )
}

fn accepts_gzip(headers: &HeaderMap) -> bool {
    headers
        .get(header::ACCEPT_ENCODING)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| {
            value
                .as_bytes()
                .windows(4)
                .any(|window| window.eq_ignore_ascii_case(b"gzip"))
        })
}

fn json_error_response(status: StatusCode, msg: &str) -> Response {
    let msg = crate::i18n::localize(msg);
    let mut res = (status, Json(serde_json::json!({ "error": msg }))).into_response();
    res.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    res
}

fn public_remote_config_value(
    item: &crate::models::RemoteConfigItem,
    settings: &RuntimeSettings,
) -> String {
    if let Some(rule) = item
        .builtin_id
        .as_deref()
        .and_then(crate::builtin_rules::rule_by_id)
    {
        return crate::builtin_rules::public_config_url(rule, settings);
    }
    if let Some(id) = item.dynamic_rule_id.as_deref() {
        return crate::rule_center::dynamic_rule_public_url(id, settings);
    }
    item.url.clone()
}

fn grouped_public_remote_configs(
    items: &[crate::models::RemoteConfigItem],
    settings: &RuntimeSettings,
) -> Vec<serde_json::Value> {
    let mut groups: Vec<(&str, Vec<serde_json::Value>)> = Vec::new();
    for item in items {
        let option = serde_json::json!({
            "label": item.label,
            "value": public_remote_config_value(item, settings),
            "tags": item.tags,
            "builtin": item.builtin_id.is_some(),
            "dynamic": item.dynamic_rule_id.is_some(),
        });
        if let Some((_, options)) = groups
            .iter_mut()
            .find(|(label, _)| *label == item.group.as_str())
        {
            options.push(option);
        } else {
            groups.push((item.group.as_str(), vec![option]));
        }
    }
    groups
        .into_iter()
        .map(|(label, options)| serde_json::json!({ "label": label, "options": options }))
        .collect()
}

/// Public bootstrap config for the embedded converter page: branding, short
/// link capability and public rule-config presets only. No admin metadata,
/// upstream addresses or secrets.
async fn public_converter_config(State(state): State<AppState>) -> Response {
    let settings = state.get_settings();
    let remote_configs = grouped_public_remote_configs(&settings.remote_configs, &settings);
    let default_remote_config = settings
        .remote_configs
        .iter()
        .find(|item| item.is_default)
        .or_else(|| settings.remote_configs.first())
        .map(|item| public_remote_config_value(item, &settings))
        .unwrap_or_default();
    let short_link_disabled_reason = if !settings.short_link_enabled {
        "short_link_disabled"
    } else if !settings.public_convert_enabled {
        "convert_disabled"
    } else {
        ""
    };
    let short_link_effective = short_link_disabled_reason.is_empty();
    let mut res = Json(serde_json::json!({
        "brandName": settings.brand_name,
        "brandIcon": settings.brand_icon,
        "defaultSubscriptionName": crate::naming::render(
            &settings.default_subscription_name,
            &settings.brand_name,
            crate::naming::now_shanghai(),
        ),
        "convertEnabled": settings.public_convert_enabled,
        "shortLink": {
            "enabled": short_link_effective,
            "serviceEnabled": settings.short_link_enabled,
            "disabledReason": short_link_disabled_reason,
            "defaultTtlDays": settings.short_link_default_ttl_days,
            "slidingRenewal": settings.short_link_sliding_renewal,
        },
        "remoteConfigs": remote_configs,
        "defaultRemoteConfig": default_remote_config,
    }))
    .into_response();
    res.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    res
}

/// Public short link creation. Targets are validated to /sub conversion links
/// only, requests are rate limited per IP. Repeating the same conversion reuses
/// the active link (200 + reused=true); otherwise a new link is created (201 +
/// reused=false) with the admin-configured default TTL.
async fn create_public_short_link(
    State(state): State<AppState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(input): Json<PublicShortLinkCreateInput>,
) -> Response {
    let settings = state.get_settings();
    if !settings.public_page_enabled || !settings.short_link_enabled || !settings.public_convert_enabled
    {
        return public_error_response(&Method::POST, &headers, StatusCode::NOT_FOUND, &state);
    }
    if let Ok(normalized) = normalize_short_link_target(&input.target_path) {
        let peer_trusted_proxy =
            settings.trust_proxy && state.get_trusted_proxies().contains(addr.ip());
        let own = own_gateway_authorities(
            &headers,
            &settings,
            peer_trusted_proxy,
            Some(&state.config.host),
            Some(state.config.port),
        );
        if let Some(message) = find_source_cycle_for_target(&normalized, &own, &state.db) {
            return json_error_response(StatusCode::BAD_REQUEST, message);
        }
    }
    let client_ip = public_client_ip(&state, &settings, &headers, addr);
    if !state
        .guard
        .allow_short_link_create(&client_ip, &settings)
    {
        return json_error_response(StatusCode::TOO_MANY_REQUESTS, "短链创建过于频繁，请稍后再试");
    }
    let now = now_ms();
    match create_or_reuse_public_short_link(
        &state.db,
        &input.target_path,
        settings.short_link_default_ttl_days,
        now,
    ) {
        Ok((link, reused)) => {
            let mut res = (
                if reused {
                    StatusCode::OK
                } else {
                    StatusCode::CREATED
                },
                Json(ShortLinkCreated {
                    path: format!("/d/{}", link.code),
                    code: link.code,
                    expires_at: link.expires_at,
                    ttl_days: link.ttl_days,
                    reused,
                }),
            )
                .into_response();
            res.headers_mut()
                .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
            res
        }
        Err(CreateShortLinkError::Invalid(msg)) | Err(CreateShortLinkError::Conflict(msg)) => {
            json_error_response(StatusCode::BAD_REQUEST, &msg)
        }
        Err(CreateShortLinkError::Database(_)) => {
            json_error_response(StatusCode::INTERNAL_SERVER_ERROR, "短链创建失败，请稍后重试")
        }
    }
}

/// Public listener fallback: embedded converter page, /d short links, original
/// subconverter endpoints (including /version), and /ui/ assets. Admin routes,
/// management APIs, metrics, the web console and upstream admin endpoints are
/// never exposed here.
async fn public_fallback_handler(
    State(state): State<AppState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    req: Request<Body>,
) -> Response {
    let (parts, _body) = req.into_parts();
    let path = parts.uri.path().trim().to_string();
    let query_raw = parts.uri.query().unwrap_or("").trim().to_string();
    let method = parts.method;
    let headers = parts.headers;

    if is_blocked_public_admin_path(&path) {
        return public_error_response(&method, &headers, StatusCode::FORBIDDEN, &state);
    }

    if path == "/" || path.starts_with("/ui/") {
        if method != Method::GET && method != Method::HEAD {
            return public_error_response(&method, &headers, StatusCode::NOT_FOUND, &state);
        }
        if let Some(dev_public) = state.config.dev_public_url.as_deref() {
            return dev_public_proxy_response(&state, dev_public, &method, &path, &query_raw).await;
        }
        let gzip = accepts_gzip(&headers);
        let mut res = if path == "/" {
            serve_public_index(gzip)
        } else {
            serve_public_asset(&path, gzip)
        };
        if method == Method::HEAD {
            *res.body_mut() = Body::empty();
        }
        return res;
    }

    if path == "/version" {
        if method != Method::GET && method != Method::HEAD {
            return public_error_response(&method, &headers, StatusCode::NOT_FOUND, &state);
        }
        let settings = state.get_settings();
        let body = render_public_version(&settings.version_provider);
        return body_response(
            StatusCode::OK,
            "text/plain; charset=utf-8",
            body,
            method == Method::HEAD,
            "no-store",
        );
    }

    if path.starts_with(crate::rule_center::RULE_ROUTE_PREFIX) {
        if method != Method::GET && method != Method::HEAD {
            let mut res = public_error_response(&method, &headers, StatusCode::METHOD_NOT_ALLOWED, &state);
            res.headers_mut()
                .insert(header::ALLOW, HeaderValue::from_static("GET,HEAD"));
            return res;
        }
        if let Some(rule) = crate::builtin_rules::rule_from_route_path(&path) {
            let settings = state.get_settings();
            if !settings.builtin_rules_enabled {
                return public_error_response(&method, &headers, StatusCode::NOT_FOUND, &state);
            }
            let etag = format!("\"{}\"", crate::builtin_rules::asset_hash(rule));
            let not_modified = headers
                .get(header::IF_NONE_MATCH)
                .and_then(|value| value.to_str().ok())
                .is_some_and(|value| value.split(',').any(|part| part.trim() == etag || part.trim() == "*"));
            if not_modified {
                let mut res = Response::builder()
                    .status(StatusCode::NOT_MODIFIED)
                    .header(header::ETAG, etag)
                    .header(header::CACHE_CONTROL, "public, max-age=300")
                    .body(Body::empty())
                    .unwrap();
                apply_security_headers(res.headers_mut(), false);
                return res;
            }
            let head_only = method == Method::HEAD;
            let mut res = Response::builder()
                .status(StatusCode::OK)
                .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
                .header(header::CACHE_CONTROL, "public, max-age=300")
                .header(header::ETAG, etag)
                .body(if head_only {
                    Body::empty()
                } else {
                    Body::from(rule.static_config)
                })
                .unwrap();
            apply_security_headers(res.headers_mut(), false);
            return res;
        }
        if let Some(id) = crate::rule_center::dynamic_rule_id_from_route_path(&path) {
            let settings = state.get_settings();
            if let Some(rule) = settings
                .dynamic_rules
                .iter()
                .find(|rule| rule.id == id && rule.status == "published")
            {
                let in_public_configs = settings.remote_configs.iter().any(|item| {
                    item.dynamic_rule_id.as_deref() == Some(rule.id.as_str())
                        || crate::rule_center::dynamic_rule_id_from_config_url(&item.url).as_deref()
                            == Some(rule.id.as_str())
                });
                let in_agg_profile = if !in_public_configs {
                    crate::aggregation::list_profiles(&state.db).ok().is_some_and(|profiles| {
                        profiles.iter().any(|p| {
                            crate::rule_center::dynamic_rule_id_from_config_url(&p.rule_config_url)
                                .as_deref()
                                == Some(rule.id.as_str())
                        })
                    })
                } else {
                    false
                };
                if !in_public_configs && !in_agg_profile {
                    return public_error_response(&method, &headers, StatusCode::NOT_FOUND, &state);
                }
                let etag = crate::rule_center::rule_ini_etag(rule);
                let not_modified = headers
                    .get(header::IF_NONE_MATCH)
                    .and_then(|value| value.to_str().ok())
                    .is_some_and(|value| value.split(',').any(|part| part.trim() == etag || part.trim() == "*"));
                if not_modified {
                    let mut res = Response::builder()
                        .status(StatusCode::NOT_MODIFIED)
                        .header(header::ETAG, etag)
                        .header(header::CACHE_CONTROL, "public, max-age=60")
                        .body(Body::empty())
                        .unwrap();
                    apply_security_headers(res.headers_mut(), false);
                    return res;
                }
                let content = crate::rule_center::render_ini(rule);
                let head_only = method == Method::HEAD;
                let mut res = Response::builder()
                    .status(StatusCode::OK)
                    .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
                    .header(header::CACHE_CONTROL, "public, max-age=60")
                    .header(header::ETAG, etag)
                    .body(if head_only {
                        Body::empty()
                    } else {
                        Body::from(content)
                    })
                    .unwrap();
                apply_security_headers(res.headers_mut(), false);
                return res;
            }
        }
        return public_error_response(&method, &headers, StatusCode::NOT_FOUND, &state);
    }

    if method == Method::OPTIONS {
        let Some(methods) = public_allowed_methods(&path) else {
            return public_error_response(&method, &headers, StatusCode::NOT_FOUND, &state);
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

    if let Some(token) = path.strip_prefix(crate::node_mask::MASK_CALLBACK_PREFIX) {
        if token.is_empty() || token.contains('/') {
            return public_error_response(&method, &headers, StatusCode::NOT_FOUND, &state);
        }
        if method != Method::GET && method != Method::HEAD {
            let mut res = public_error_response(&method, &headers, StatusCode::METHOD_NOT_ALLOWED, &state);
            res.headers_mut()
                .insert(header::ALLOW, HeaderValue::from_static("GET,HEAD"));
            return res;
        }
        return match state.node_mask.get_callback(token) {
            Some((body, content_type)) => {
                let head_only = method == Method::HEAD;
                let mut res = Response::builder()
                    .status(StatusCode::OK)
                    .header(header::CONTENT_TYPE, content_type)
                    .header(header::CACHE_CONTROL, "no-store")
                    .body(if head_only { Body::empty() } else { Body::from(body) })
                    .unwrap();
                res.headers_mut().insert(
                    axum::http::HeaderName::from_static("x-subgate-node-mask"),
                    HeaderValue::from_static("fake-subscription"),
                );
                res
            }
            None => public_error_response(&method, &headers, StatusCode::NOT_FOUND, &state),
        };
    }

    if let Some(raw_code) = path.strip_prefix("/d/") {
        if raw_code.is_empty() || raw_code.contains('/') {
            return public_error_response(&method, &headers, StatusCode::NOT_FOUND, &state);
        }
        if method != Method::GET && method != Method::HEAD {
            let mut res = public_error_response(&method, &headers, StatusCode::METHOD_NOT_ALLOWED, &state);
            res.headers_mut()
                .insert(header::ALLOW, HeaderValue::from_static("GET,HEAD"));
            return res;
        }
        let settings = state.get_settings();
        if !settings.short_link_enabled || !settings.public_convert_enabled {
            return public_error_response(&method, &headers, StatusCode::NOT_FOUND, &state);
        }
        let Some(code) = normalize_lookup_code(raw_code) else {
            return public_error_response(&method, &headers, StatusCode::NOT_FOUND, &state);
        };
        let now = now_ms();
        let link = match state.db.touch_short_link_access(
            &code,
            now,
            settings.short_link_sliding_renewal,
        ) {
            Ok(Some(link)) => link,
            Ok(None) => return public_error_response(&method, &headers, StatusCode::NOT_FOUND, &state),
            Err(_) => {
                return public_error_response(
                    &method,
                    &headers,
                    StatusCode::INTERNAL_SERVER_ERROR,
                    &state,
                );
            }
        };
        let (target_path, target_query) = split_target_path(&link.target_path);
        let client_ip = public_client_ip(&state, &settings, &headers, addr);
        let peer_trusted_proxy =
            settings.trust_proxy && state.get_trusted_proxies().contains(addr.ip());
        if let Some(raw_token) = target_path.strip_prefix("/agg/") {
            if !settings.public_aggregation_enabled
                || raw_token.is_empty()
                || raw_token.contains('/')
            {
                return public_error_response(&method, &headers, StatusCode::NOT_FOUND, &state);
            }
            return handle_agg_public_request(
                &state,
                method,
                &path,
                &query_raw,
                raw_token,
                target_query,
                &headers,
                client_ip,
                peer_trusted_proxy,
                "short_link",
                Some(&code),
            )
            .await;
        }
        if target_path != "/sub" {
            return public_error_response(&method, &headers, StatusCode::NOT_FOUND, &state);
        }
        // /d aliases are read-only GET/HEAD; never buffer client bodies.
        return handle_guarded_short_link(
            &state,
            method,
            &path,
            &query_raw,
            target_path,
            target_query,
            &code,
            &headers,
            Vec::new(),
            client_ip,
            peer_trusted_proxy,
        )
        .await;
    }

    if let Some(raw_token) = path.strip_prefix("/agg/") {
        if raw_token.is_empty() || raw_token.contains('/') {
            return public_error_response(&method, &headers, StatusCode::NOT_FOUND, &state);
        }
        if method != Method::GET && method != Method::HEAD {
            let mut res = public_error_response(&method, &headers, StatusCode::METHOD_NOT_ALLOWED, &state);
            res.headers_mut()
                .insert(header::ALLOW, HeaderValue::from_static("GET,HEAD"));
            return res;
        }
        let settings = state.get_settings();
        let client_ip = public_client_ip(&state, &settings, &headers, addr);
        let peer_trusted_proxy =
            settings.trust_proxy && state.get_trusted_proxies().contains(addr.ip());
        return handle_agg_public_request(
            &state,
            method,
            &path,
            &query_raw,
            raw_token,
            "",
            &headers,
            client_ip,
            peer_trusted_proxy,
            "direct",
            None,
        )
        .await;
    }

    if is_guarded_path(&path) {
        let allowed = public_allowed_methods(&path).unwrap_or("");
        let method_allowed = match method {
            Method::GET => allowed.contains("GET"),
            Method::HEAD => allowed.contains("HEAD"),
            _ => false,
        };
        if !method_allowed {
            let mut res = public_error_response(&method, &headers, StatusCode::METHOD_NOT_ALLOWED, &state);
            if let Ok(value) = HeaderValue::from_str(allowed) {
                res.headers_mut().insert(header::ALLOW, value);
            }
            return res;
        }
        let settings = state.get_settings();
        let client_ip = public_client_ip(&state, &settings, &headers, addr);
        let peer_trusted_proxy =
            settings.trust_proxy && state.get_trusted_proxies().contains(addr.ip());
        // Guarded public endpoints are read-only (GET/HEAD); never buffer client bodies.
        return handle_guarded_proxy(
            &state,
            method,
            &path,
            &query_raw,
            &headers,
            Vec::new(),
            client_ip,
            peer_trusted_proxy,
        )
        .await;
    }

    public_error_response(&method, &headers, StatusCode::NOT_FOUND, &state)
}

/// Admin listener fallback: serves the embedded web console or redirects to the Vite dev server.
async fn admin_fallback_handler(State(state): State<AppState>, req: Request<Body>) -> Response {
    let path = req.uri().path().to_string();
    let query_raw = req.uri().query().unwrap_or("").to_string();
    let request_host = req
        .headers()
        .get(header::HOST)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);

    if path == "/admin" {
        if let Some(dev) = state.config.dev_frontend_url.as_deref() {
            return dev_frontend_redirect(dev, request_host.as_deref(), "/admin/", &query_raw);
        }
        return Redirect::temporary("/admin/").into_response();
    }
    if path.starts_with("/admin/") {
        if let Some(dev) = state.config.dev_frontend_url.as_deref() {
            return dev_frontend_redirect(dev, request_host.as_deref(), &path, &query_raw);
        }
        let accept_gzip = req
            .headers()
            .get(header::ACCEPT_ENCODING)
            .and_then(|value| value.to_str().ok())
            .is_some_and(|value| {
                value
                    .as_bytes()
                    .windows(4)
                    .any(|window| window.eq_ignore_ascii_case(b"gzip"))
            });
        return serve_admin_asset(&path, accept_gzip);
    }

    if path == "/" {
        if state.config.redirect_root_to_admin {
            if let Some(dev) = state.config.dev_frontend_url.as_deref() {
                return dev_frontend_redirect(dev, request_host.as_deref(), "/admin/", "");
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

/// 判断公网路径是否因公开服务开关关闭而应统一返回 404。
/// `/healthz`、`/version` 与节点脱敏回调保持可用，即使关闭其他公开服务也不影响内部链路。
fn public_service_disabled(path: &str, settings: &RuntimeSettings) -> bool {
    if path == "/healthz"
        || path == "/version"
        || path.starts_with(crate::node_mask::MASK_CALLBACK_PREFIX)
    {
        return false;
    }
    if path.starts_with(crate::builtin_rules::BUILTIN_RULE_ROUTE_PREFIX) {
        return !settings.public_convert_enabled;
    }
    if path == "/" || path.starts_with("/ui/") || path == "/api/public/config" {
        return !settings.public_page_enabled;
    }
    if path == "/api/public/short-links" {
        return !settings.public_page_enabled
            || !settings.short_link_enabled
            || !settings.public_convert_enabled;
    }
    if path.starts_with("/api/public/rules/inspect") {
        return !settings.public_page_enabled;
    }
    if path.starts_with("/d/") {
        return !settings.short_link_enabled || !settings.public_convert_enabled;
    }
    if is_guarded_path(path) {
        return !settings.public_convert_enabled;
    }
    if path.starts_with("/agg/") {
        return !settings.public_aggregation_enabled;
    }
    false
}

/// 公开服务总闸：关闭的公开入口在路由匹配、方法校验和请求解析之前统一返回 404。
async fn public_service_gate(
    State(state): State<AppState>,
    req: Request<Body>,
    next: Next,
) -> Response {
    let settings = state.get_settings();
    let disabled = {
        let path = req.uri().path().trim();
        public_service_disabled(path, &settings)
    };
    if disabled {
        let method = req.method().clone();
        let headers = req.headers().clone();
        return public_error_response(&method, &headers, StatusCode::NOT_FOUND, &state);
    }
    next.run(req).await
}

fn build_agg_public_response(output: crate::aggregation::PublicProfileOutput, is_head: bool) -> Response {
    let mut res = body_response(
        StatusCode::OK,
        output.content_type,
        output.body,
        is_head,
        "no-store",
    );
    res.headers_mut()
        .insert(header::VARY, HeaderValue::from_static("User-Agent"));
    if let Ok(value) =
        HeaderValue::from_str(&format!("attachment; filename=\"{}\"", output.filename))
    {
        res.headers_mut().insert(header::CONTENT_DISPOSITION, value);
    }
    if let Some(userinfo) = output.userinfo.as_deref()
        && let Ok(value) = HeaderValue::from_str(userinfo)
    {
        res.headers_mut().insert("subscription-userinfo", value);
    }
    if let Ok(value) = HeaderValue::from_str(&output.update_interval_hours.to_string()) {
        res.headers_mut().insert("profile-update-interval", value);
    }
    res
}

fn agg_query_params(query_raw: &str) -> (Option<String>, Option<String>, bool) {
    let mut explicit_target: Option<String> = None;
    let mut explicit_format: Option<String> = None;
    let mut config_override: Option<String> = None;
    let mut raw_mode = false;
    for (k, v) in url::form_urlencoded::parse(query_raw.as_bytes()) {
        if k.eq_ignore_ascii_case("target") && explicit_target.is_none() {
            let trimmed = v.trim();
            if !trimmed.is_empty() {
                explicit_target = Some(trimmed.to_string());
            }
        } else if k.eq_ignore_ascii_case("format") && explicit_format.is_none() {
            let trimmed = v.trim();
            if !trimmed.is_empty() {
                explicit_format = Some(trimmed.to_string());
            }
        } else if k.eq_ignore_ascii_case("config") && config_override.is_none() {
            let trimmed = v.trim();
            if !trimmed.is_empty() {
                config_override = Some(trimmed.to_string());
            }
        } else if k.eq_ignore_ascii_case("raw") {
            let val = v.trim();
            if val == "1" || val.eq_ignore_ascii_case("true") {
                raw_mode = true;
            }
        }
    }
    (explicit_target.or(explicit_format), config_override, raw_mode)
}

#[allow(clippy::too_many_arguments)]
async fn handle_agg_public_request(
    state: &AppState,
    method: Method,
    origin_path: &str,
    origin_query: &str,
    raw_token: &str,
    target_query: &str,
    headers: &HeaderMap,
    client_ip: String,
    peer_trusted_proxy: bool,
    base_via: &str,
    short_code: Option<&str>,
) -> Response {
    let settings = state.get_settings();
    let user_agent = headers
        .get(header::USER_AGENT)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("");
    let default_name = crate::naming::render(
        &settings.default_subscription_name,
        &settings.brand_name,
        crate::naming::now_shanghai(),
    );
    let (target_fmt, target_cfg, target_raw) = agg_query_params(target_query);
    let (origin_fmt, origin_cfg, origin_raw) = agg_query_params(origin_query);
    let explicit_target = origin_fmt.or(target_fmt);
    let config_override = origin_cfg.or(target_cfg);
    let raw_mode = origin_raw || target_raw;

    let (_profile_id, profile_rule_url) = match crate::aggregation::lookup_enabled_profile_meta_by_token(
        &state.db,
        raw_token,
    ) {
        Ok(Some(meta)) => meta,
        Ok(None) => return public_error_response(&method, headers, StatusCode::NOT_FOUND, state),
        Err(_) => {
            return public_error_response(
                &method,
                headers,
                StatusCode::INTERNAL_SERVER_ERROR,
                state,
            );
        }
    };

    let effective_rule = if raw_mode {
        String::new()
    } else if let Some(cfg) = config_override {
        match crate::aggregation::sanitize_rule_config_url(Some(&cfg)) {
            Ok(url) => url,
            Err(err) => {
                return body_response(
                    StatusCode::BAD_REQUEST,
                    "text/plain; charset=utf-8",
                    crate::i18n::localize(&err),
                    method == Method::HEAD,
                    "no-store",
                );
            }
        }
    } else {
        profile_rule_url
    };

    // Enforce IP/CIDR/UA blacklist and rate limits uniformly on both raw and converted /agg requests.
    let guard_parsed = crate::parser::ParsedSubRequest {
        target: explicit_target.clone().unwrap_or_default(),
        config_url: crate::proxy::sanitize_public_rule_url(&effective_rule),
        sub_urls: Vec::new(),
        sub_domains: Vec::new(),
        sub_ids: Vec::new(),
    };
    let decision = state
        .guard
        .evaluate(&client_ip, user_agent, &guard_parsed, &settings);
    if !decision.allowed {
        match decision.action {
            crate::models::RequestAction::Ratelimit => {
                state
                    .metrics
                    .ratelimited_total
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
            _ => {
                state
                    .metrics
                    .blocked_total
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
        }
        return Response::builder()
            .status(StatusCode::from_u16(decision.status_code).unwrap_or(StatusCode::FORBIDDEN))
            .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
            .header(header::CACHE_CONTROL, "no-store")
            .header("x-subgate-action", decision.action.as_str())
            .body(Body::from(decision.message))
            .unwrap();
    }

    if !effective_rule.is_empty() && settings.public_convert_enabled {
        let prepared = match crate::aggregation::prepare_profile_by_token(
            &state.db,
            raw_token,
            crate::aggregation::OutputFormat::Base64,
            settings.agg_default_refresh_minutes,
            &default_name,
        ) {
            Ok(Some(prepared)) => prepared,
            Ok(None) => {
                return public_error_response(&method, headers, StatusCode::NOT_FOUND, state);
            }
            Err(_) => {
                return public_error_response(
                    &method,
                    headers,
                    StatusCode::INTERNAL_SERVER_ERROR,
                    state,
                );
            }
        };
        let via = if short_code.is_some() {
            "short_link"
        } else {
            "convert"
        };
        return crate::proxy::handle_agg_rule_conversion(
            state,
            method,
            origin_path,
            origin_query,
            headers,
            client_ip,
            peer_trusted_proxy,
            prepared,
            explicit_target.as_deref(),
            &effective_rule,
            via,
            short_code,
        )
        .await;
    }

    let ua = headers
        .get(header::USER_AGENT)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("");
    let output_format =
        crate::aggregation::resolve_output_format(explicit_target.as_deref(), Some(ua));
    match crate::aggregation::serve_profile_by_token_logged(
        &state.db,
        raw_token,
        output_format,
        settings.agg_default_refresh_minutes,
        &default_name,
        now_ms(),
        &client_ip,
        ua,
        base_via,
        short_code.unwrap_or(""),
        "",
    ) {
        Ok(Some(output)) => build_agg_public_response(output, method == Method::HEAD),
        Ok(None) => public_error_response(&method, headers, StatusCode::NOT_FOUND, state),
        Err(_) => public_error_response(
            &method,
            headers,
            StatusCode::INTERNAL_SERVER_ERROR,
            state,
        ),
    }
}

/// Public entrypoint router: converter UI/assets, /d short links, guarded
/// conversion endpoints, public bootstrap/short-link APIs and /healthz.
pub fn build_public_router(state: AppState) -> Router {
    Router::new()
        .route("/healthz", get(healthz))
        .route("/api/public/config", get(public_converter_config))
        .route("/api/public/short-links", post(create_public_short_link))
        .route(
            "/api/public/rules/inspect/sources",
            get(crate::rule_center::list_public_inspect_sources_handler),
        )
        .route(
            "/api/public/rules/inspect",
            post(crate::rule_center::inspect_public_rule_handler),
        )
        .fallback(public_fallback_handler)
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            public_service_gate,
        ))
        .layer(map_response(public_cors_headers))
        .layer(axum::middleware::from_fn(crate::i18n::locale_middleware))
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
        .route("/api/admin/logs/export", get(|| async { StatusCode::NOT_FOUND }))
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
            "/api/admin/short-links",
            get(admin::list_short_links_handler).post(admin::create_short_link_handler),
        )
        .route(
            "/api/admin/short-links/{id}",
            patch(admin::update_short_link_handler).delete(admin::delete_short_link_handler),
        )
        .route(
            "/api/admin/settings",
            get(admin::get_settings).put(admin::save_settings),
        )
        .route(
            "/api/admin/settings/remote-config-import",
            post(admin::fetch_remote_config_import),
        )
        .route(
            "/api/admin/star/status",
            get(crate::star_gate::status_handler),
        )
        .route(
            "/api/admin/star/device/start",
            post(crate::star_gate::start_device_flow),
        )
        .route(
            "/api/admin/star/device/poll",
            post(crate::star_gate::poll_device_flow),
        )
        .route(
            "/api/admin/star/refresh",
            post(crate::star_gate::refresh_handler),
        )
        .route(
            "/api/admin/star/reset",
            post(crate::star_gate::reset_handler),
        )
        .route(
            "/api/admin/subscription-url-mask",
            put(admin::set_subscription_url_mask_handler),
        )
        .route(
            "/api/admin/network/proxy-check",
            post(admin::proxy_check),
        )
        .route("/api/admin/node-mask/status", get(admin::node_mask_status))
        .route("/api/admin/node-mask/tasks/{id}", get(admin::node_mask_task))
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
        .route(
            "/api/admin/backends",
            get(admin::list_backends_handler).post(admin::create_backend_handler),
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
            "/api/admin/routing",
            get(admin::get_routing_handler).put(admin::save_routing_handler),
        )
        .route(
            "/api/admin/backends/weight-suggestions",
            get(crate::converters::weight_suggestions_handler),
        )
        .route(
            "/api/admin/version/check",
            get(crate::version_check::check_version_handler),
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
            "/api/admin/converters/tasks",
            get(crate::converters::list_tasks_handler),
        )
        .route(
            "/api/admin/converters/tasks/{task_id}",
            get(crate::converters::get_task_handler),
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
        .route("/api/admin/audit", get(admin::list_audit_handler))
        .route(
            "/api/admin/subscriptions",
            get(admin::list_subscriptions_handler),
        )
        .route("/api/admin/ip-geo", get(admin::ip_geo_handler))
        .route("/api/admin/region-diagnostics", get(admin::region_diagnostics_handler))
        .route(
            "/api/admin/rule-postprocess/defaults",
            get(admin::rule_postprocess_defaults_handler),
        )
        .route(
            "/api/admin/rules/sources",
            get(crate::rule_center::list_rule_sources_handler),
        )
        .route(
            "/api/admin/rules/parse",
            post(crate::rule_center::parse_rule_source_handler),
        )
        .route(
            "/api/admin/rules/validate",
            post(crate::rule_center::validate_rule_handler),
        )
        .route(
            "/api/admin/rules/preview",
            post(crate::rule_center::preview_rule_handler),
        )
        .route(
            "/api/admin/rules/inspect",
            post(crate::rule_center::inspect_rule_handler),
        )
        .route(
            "/api/admin/rules/inspect/sources",
            get(crate::rule_center::list_inspect_sources_handler),
        )
        .route(
            "/api/admin/rules",
            get(crate::rule_center::list_rules_handler)
                .post(crate::rule_center::create_rule_handler),
        )
        .route(
            "/api/admin/rules/restore-preset",
            post(crate::rule_center::restore_preset_rule_handler),
        )
        .route(
            "/api/admin/rules/{id}",
            get(crate::rule_center::get_rule_handler)
                .put(crate::rule_center::update_rule_handler)
                .delete(crate::rule_center::delete_rule_handler),
        )
        .route(
            "/api/admin/rules/{id}/publish",
            post(crate::rule_center::publish_rule_handler),
        )
        .route(
            "/api/admin/rules/{id}/public-config",
            post(crate::rule_center::add_rule_public_handler)
                .delete(crate::rule_center::remove_rule_public_handler),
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
        .route(
            "/api/admin/aggregation/sources",
            get(crate::aggregation::list_sources_handler)
                .post(crate::aggregation::create_source_handler),
        )
        .route(
            "/api/admin/aggregation/sources/refresh",
            post(crate::aggregation::refresh_all_sources_handler),
        )
        .route(
            "/api/admin/aggregation/sources/reorder",
            put(crate::aggregation::reorder_sources_handler),
        )
        .route(
            "/api/admin/aggregation/sources/{id}",
            patch(crate::aggregation::update_source_handler)
                .delete(crate::aggregation::delete_source_handler),
        )
        .route(
            "/api/admin/aggregation/sources/{id}/nodes",
            get(crate::aggregation::source_nodes_handler),
        )
        .route(
            "/api/admin/aggregation/sources/{id}/refresh",
            post(crate::aggregation::refresh_source_handler),
        )
        .route(
            "/api/admin/aggregation/profiles",
            get(crate::aggregation::list_profiles_handler)
                .post(crate::aggregation::create_profile_handler),
        )
        .route(
            "/api/admin/aggregation/profiles/preview",
            post(crate::aggregation::preview_profile_handler),
        )
        .route(
            "/api/admin/aggregation/profiles/reorder",
            put(crate::aggregation::reorder_profiles_handler),
        )
        .route(
            "/api/admin/aggregation/profiles/{id}",
            patch(crate::aggregation::update_profile_handler)
                .delete(crate::aggregation::delete_profile_handler),
        )
        .route(
            "/api/admin/aggregation/profiles/{id}/nodes",
            get(crate::aggregation::profile_nodes_handler),
        )
        .route(
            "/api/admin/aggregation/profiles/{id}/stats",
            get(crate::aggregation::profile_stats_handler),
        )
        .route(
            "/api/admin/aggregation/profiles/{id}/logs",
            get(crate::aggregation::profile_logs_handler)
                .delete(crate::aggregation::clear_profile_logs_handler),
        )
        .route(
            "/api/admin/aggregation/profiles/{id}/short-links",
            delete(crate::aggregation::clear_profile_short_links_handler),
        )
        .route(
            "/api/admin/aggregation/profiles/{id}/reset-token",
            post(crate::aggregation::reset_profile_token_handler),
        )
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
        .layer(axum::middleware::from_fn(crate::i18n::locale_middleware))
        .with_state(state)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{BlacklistEntry, DashboardStats, PaginatedResponse};
    use axum::routing::get as axum_get;
    use reqwest::Client;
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
    async fn star_session_restores_from_database_after_restart() {
        let db_path = std::env::temp_dir().join(format!(
            "subgate-star-restart-{}.db",
            crate::db::now_ms()
        ));
        let db_path_str = db_path.to_string_lossy().to_string();
        let make_cfg = |path: String| {
            let mut cfg = ServerConfig::from_env();
            cfg.host = "127.0.0.1".into();
            cfg.port = 0;
            cfg.admin_host = "127.0.0.1".into();
            cfg.admin_port = 0;
            cfg.admin_password = Some("star-secret".into());
            cfg.db_path = path;
            cfg.dev_frontend_url = None;
            cfg.dev_public_url = None;
            cfg.default_settings = RuntimeSettings {
                rate_limit_enabled: false,
                ..RuntimeSettings::default()
            };
            cfg
        };
        let auth = |request: reqwest::RequestBuilder| {
            request.header(header::AUTHORIZATION, "Bearer star-secret")
        };

        let state = AppState::new(make_cfg(db_path_str.clone())).unwrap();
        let now = crate::db::now_ms();
        let session_id = state.star.insert_session(
            crate::star_gate::StarSessionView {
                login: "geekMus".into(),
                avatar_url: String::new(),
                starred: true,
                owner_exempt: true,
                verified_at: now,
                expires_at: now + crate::star_gate::SESSION_TTL_MS,
            },
            "gh-token".into(),
        );
        // 兼容早期只落库、没有恢复标识的验证记录：这里清掉标识，交给数据库最近一次验证恢复。
        state
            .db
            .delete_app_setting(crate::star_gate::CURRENT_SESSION_KEY)
            .unwrap();
        let (_public, admin_base) = spawn_dual(state).await;
        let client = Client::new();

        // 没有 sg_star Cookie（换浏览器或清空 Cookie）时，登录后的后台会自动从数据库恢复。
        let status = auth(client.get(format!("{admin_base}/api/admin/star/status")))
            .send()
            .await
            .unwrap();
        assert_eq!(status.status(), StatusCode::OK);
        let issued = status
            .headers()
            .get(header::SET_COOKIE)
            .and_then(|value| value.to_str().ok())
            .unwrap_or("")
            .to_string();
        assert!(
            issued.contains(&format!("sg_star={session_id}")),
            "restored session should reissue the star cookie: {issued}"
        );
        let first: serde_json::Value = status.json().await.unwrap();
        assert_eq!(first["session"]["login"], "geekMus");
        assert_eq!(first["session"]["ownerExempt"], true);

        // 模拟进程重启：同一个数据库下验证状态仍然存在。
        let restarted = AppState::new(make_cfg(db_path_str.clone())).unwrap();
        let (_public2, admin_base2) = spawn_dual(restarted).await;
        let status2 = auth(client.get(format!("{admin_base2}/api/admin/star/status")))
            .send()
            .await
            .unwrap();
        assert_eq!(status2.status(), StatusCode::OK);
        let second: serde_json::Value = status2.json().await.unwrap();
        assert_eq!(second["session"]["login"], "geekMus");
        assert_eq!(second["session"]["starred"], true);

        // 解除验证会删除数据库记录，重启后不得再次恢复。
        let reset = auth(client.post(format!("{admin_base2}/api/admin/star/reset")))
            .send()
            .await
            .unwrap();
        assert_eq!(reset.status(), StatusCode::OK);
        let cleared: serde_json::Value = reset.json().await.unwrap();
        assert!(cleared["session"].is_null());

        let restarted_after_reset = AppState::new(make_cfg(db_path_str)).unwrap();
        let (_public3, admin_base3) = spawn_dual(restarted_after_reset).await;
        let status3 = auth(client.get(format!("{admin_base3}/api/admin/star/status")))
            .send()
            .await
            .unwrap();
        let third: serde_json::Value = status3.json().await.unwrap();
        assert!(
            third["session"].is_null(),
            "reset must not be resurrected after restart: {third}"
        );

        let _ = std::fs::remove_file(&db_path);
    }

    #[tokio::test]
    async fn subscription_url_mask_requires_star_to_disable() {
        let mut cfg = ServerConfig::from_env();
        cfg.host = "127.0.0.1".into();
        cfg.port = 0;
        cfg.admin_host = "127.0.0.1".into();
        cfg.admin_port = 0;
        cfg.admin_password = Some("mask-secret".into());
        cfg.db_path = ":memory:".into();
        cfg.dev_frontend_url = None;
        cfg.dev_public_url = None;
        cfg.default_settings = RuntimeSettings {
            rate_limit_enabled: false,
            ..RuntimeSettings::default()
        };
        let state = AppState::new(cfg).unwrap();
        let now = crate::db::now_ms();
        let secret_sub = "https://panel.example.com/api/v1/client/subscribe?token=secret123456";
        let secret_sub_id = "subid_secret_987654";
        let secret_source = "https://provider.example.com/feed/aggsecret9876";
        let secret_short_target = format!("/sub?target=clash&url={secret_sub}");
        let log_tx = state.log_tx.clone();
        let db = state.db.clone();
        let log = db
            .insert_log(crate::models::NewRequestLog {
                ts: now,
                client_ip: "127.0.0.1".into(),
                user_agent: "test".into(),
                method: "GET".into(),
                path: "/sub".into(),
                query_raw: format!("target=clash&url={secret_sub}"),
                request_url: format!("http://127.0.0.1/sub?target=clash&url={secret_sub}"),
                target: "clash".into(),
                config_url: "https://rules.example.com/config/myrule9988".into(),
                sub_urls: vec![secret_sub.into()],
                sub_domains: vec!["panel.example.com".into()],
                sub_ids: vec![secret_sub_id.into()],
                status_code: 200,
                upstream_status: Some(200),
                latency_ms: 5,
                response_bytes: 128,
                action: crate::models::RequestAction::Allow,
                matched_rule_id: None,
                matched_rule_type: Some(crate::models::BlacklistType::SubId),
                matched_rule_value: Some(secret_sub_id.into()),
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
                short_code: None,
                resolved_url: Some(format!("http://backend/sub?target=clash&url={secret_sub}")),
            })
            .unwrap();
        let source_id: i64 = db
            .with_conn(|conn| {
                conn.execute(
                    "INSERT INTO agg_sources (name, url, user_agent, note, enabled, sort_order, refresh_interval_minutes, created_at, updated_at)
                     VALUES (?1, ?2, '', '', 1, 1, 0, ?3, ?3)",
                    rusqlite::params![
                        "DemoSource",
                        crate::secure_store::encrypt_current(secret_source),
                        now
                    ],
                )?;
                Ok(conn.last_insert_rowid())
            })
            .unwrap();

        let star_store = state.star.clone();
        let (_public, admin_base) = spawn_dual(state).await;
        let client = Client::new();
        let auth = |request: reqwest::RequestBuilder| {
            request.header(header::AUTHORIZATION, "Bearer mask-secret")
        };

        // 1. 默认脱敏开启且未 Star：全后台 5 处均返回保留域名的打码地址，不含明文 token。
        let me: serde_json::Value = auth(client.get(format!("{admin_base}/api/admin/me")))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(me["maskSubscriptionUrls"], true);
        assert_eq!(me["subscriptionUrlsMasked"], true);

        // 2. 未 Star 不允许关闭脱敏（快捷接口与全量设置接口均返回 403）。
        let forbid_toggle = auth(client.put(format!("{admin_base}/api/admin/subscription-url-mask")))
            .json(&json!({ "masked": false }))
            .send()
            .await
            .unwrap();
        assert_eq!(forbid_toggle.status(), StatusCode::FORBIDDEN);
        let mut current_settings: serde_json::Value =
            auth(client.get(format!("{admin_base}/api/admin/settings")))
                .send()
                .await
                .unwrap()
                .json()
                .await
                .unwrap();
        current_settings["maskSubscriptionUrls"] = json!(false);
        let forbid_settings = auth(client.put(format!("{admin_base}/api/admin/settings")))
            .json(&current_settings)
            .send()
            .await
            .unwrap();
        assert_eq!(forbid_settings.status(), StatusCode::FORBIDDEN);

        // 黑名单（url + sub_id）、概览统计 topSubIds 与订阅统计（subId/key/subUrls）均应打码。
        let url_rule: serde_json::Value = auth(client.post(format!("{admin_base}/api/admin/blacklist")))
            .json(&json!({ "type": "url", "pattern": secret_sub }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let url_rule_id = url_rule["id"].as_i64().unwrap();
        assert!(url_rule["pattern"].as_str().unwrap().contains("panel.example.com"));
        assert!(url_rule["pattern"].as_str().unwrap().contains(crate::secure_store::MASK_BULLET));
        assert!(!url_rule["pattern"].as_str().unwrap().contains("secret123456"));
        let sub_id_rule: serde_json::Value = auth(client.post(format!("{admin_base}/api/admin/blacklist")))
            .json(&json!({ "type": "sub_id", "pattern": secret_sub_id }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let sub_id_rule_id = sub_id_rule["id"].as_i64().unwrap();
        assert!(sub_id_rule["pattern"].as_str().unwrap().contains(crate::secure_store::MASK_BULLET));
        assert!(!sub_id_rule["pattern"].as_str().unwrap().contains(secret_sub_id));
        let stats: serde_json::Value =
            auth(client.get(format!("{admin_base}/api/admin/stats?hours=24")))
                .send()
                .await
                .unwrap()
                .json()
                .await
                .unwrap();
        assert!(stats["topSubIds"][0]["value"].as_str().unwrap().contains(crate::secure_store::MASK_BULLET));
        assert!(!stats["topSubIds"][0]["value"].as_str().unwrap().contains(secret_sub_id));
        let subs: Vec<serde_json::Value> =
            auth(client.get(format!("{admin_base}/api/admin/subscriptions?hours=24")))
                .send()
                .await
                .unwrap()
                .json()
                .await
                .unwrap();
        assert_eq!(subs[0]["domains"][0], "panel.example.com");
        assert!(subs[0]["subId"].as_str().unwrap().contains(crate::secure_store::MASK_BULLET));
        assert!(!subs[0]["subId"].as_str().unwrap().contains(secret_sub_id));
        assert!(!subs[0]["key"].as_str().unwrap().contains(secret_sub_id));
        assert!(subs[0]["subUrls"][0].as_str().unwrap().contains(crate::secure_store::MASK_BULLET));
        assert!(!subs[0]["subUrls"][0].as_str().unwrap().contains("secret123456"));

        // 日志列表、详情、短链、聚合源与配置导出打码。
        let logs: serde_json::Value = auth(client.get(format!("{admin_base}/api/admin/logs")))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert!(!logs["items"][0]["requestUrl"].as_str().unwrap().contains("secret123456"));
        assert!(!logs["items"][0]["subIds"][0].as_str().unwrap().contains(secret_sub_id));
        assert!(!logs["items"][0]["matchedRuleValue"].as_str().unwrap().contains(secret_sub_id));
        let detail: serde_json::Value =
            auth(client.get(format!("{admin_base}/api/admin/logs/{}", log.id)))
                .send()
                .await
                .unwrap()
                .json()
                .await
                .unwrap();
        assert!(!detail["resolvedUrl"].as_str().unwrap().contains("secret123456"));
        assert!(!detail["subIds"][0].as_str().unwrap().contains(secret_sub_id));
        assert!(!detail["matchedRuleValue"].as_str().unwrap().contains(secret_sub_id));
        let created_link: serde_json::Value =
            auth(client.post(format!("{admin_base}/api/admin/short-links")))
                .json(&json!({ "targetPath": secret_short_target, "note": "n1" }))
                .send()
                .await
                .unwrap()
                .json()
                .await
                .unwrap();
        assert!(!created_link["targetPath"].as_str().unwrap().contains("secret123456"));
        let link_id = created_link["id"].as_i64().unwrap();
        let updated_link: serde_json::Value =
            auth(client.patch(format!("{admin_base}/api/admin/short-links/{link_id}")))
                .json(&json!({ "note": "n2" }))
                .send()
                .await
                .unwrap()
                .json()
                .await
                .unwrap();
        assert!(!updated_link["targetPath"].as_str().unwrap().contains("secret123456"));
        let sources: serde_json::Value =
            auth(client.get(format!("{admin_base}/api/admin/aggregation/sources")))
                .send()
                .await
                .unwrap()
                .json()
                .await
                .unwrap();
        let masked_src = sources["items"][0]["url"].as_str().unwrap().to_string();
        assert!(masked_src.contains("provider.example.com"));
        assert!(!masked_src.contains("aggsecret9876"));
        let exported: serde_json::Value =
            auth(client.get(format!("{admin_base}/api/admin/config/export")))
                .send()
                .await
                .unwrap()
                .json()
                .await
                .unwrap();
        assert!(
            !exported["blacklist"]
                .as_array()
                .unwrap()
                .iter()
                .find(|item| item["type"] == "url")
                .unwrap()["pattern"]
                .as_str()
                .unwrap()
                .contains("secret123456")
        );
        assert!(
            !exported["blacklist"]
                .as_array()
                .unwrap()
                .iter()
                .find(|item| item["type"] == "sub_id")
                .unwrap()["pattern"]
                .as_str()
                .unwrap()
                .contains(secret_sub_id)
        );

        // 脱敏态修改聚合源/URL/订阅 ID 黑名单时误传打码串或空串，数据库原值不得被覆盖。
        auth(client.patch(format!("{admin_base}/api/admin/aggregation/sources/{source_id}")))
            .json(&json!({ "name": "Renamed", "url": masked_src }))
            .send()
            .await
            .unwrap();
        auth(client.patch(format!("{admin_base}/api/admin/aggregation/sources/{source_id}")))
            .json(&json!({ "name": "Renamed2", "url": "" }))
            .send()
            .await
            .unwrap();
        let stored_url: String = db
            .with_conn(|conn| {
                let raw: String = conn.query_row(
                    "SELECT url FROM agg_sources WHERE id = ?1",
                    [source_id],
                    |row| row.get(0),
                )?;
                Ok(crate::secure_store::decrypt_current(&raw))
            })
            .unwrap();
        assert_eq!(stored_url, secret_source);
        auth(client.patch(format!("{admin_base}/api/admin/blacklist/{url_rule_id}")))
            .json(&json!({ "pattern": url_rule["pattern"], "reason": "kept" }))
            .send()
            .await
            .unwrap();
        assert_eq!(
            db.get_blacklist_by_id(url_rule_id).unwrap().unwrap().pattern,
            secret_sub
        );
        auth(client.patch(format!("{admin_base}/api/admin/blacklist/{sub_id_rule_id}")))
            .json(&json!({ "pattern": sub_id_rule["pattern"], "reason": "kept-id" }))
            .send()
            .await
            .unwrap();
        assert_eq!(
            db.get_blacklist_by_id(sub_id_rule_id).unwrap().unwrap().pattern,
            secret_sub_id
        );

        // SSE 实时日志流未解锁时保留域名并打码（含 subIds 与 matchedRuleValue）。
        let mut sse = auth(client.get(format!("{admin_base}/api/admin/events")))
            .send()
            .await
            .unwrap();
        assert_eq!(sse.status(), StatusCode::OK);
        let first_chunk = tokio::time::timeout(Duration::from_secs(2), sse.chunk())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        assert!(String::from_utf8_lossy(&first_chunk).contains("connected"));
        let _ = log_tx.send(log.clone());
        let event_chunk = tokio::time::timeout(Duration::from_secs(2), sse.chunk())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        let event_text = String::from_utf8_lossy(&event_chunk);
        assert!(event_text.contains("panel.example.com"));
        assert!(!event_text.contains("secret123456"));
        assert!(!event_text.contains(secret_sub_id));

        // 3. 完成 Star 验证后：开关默认仍开启（保持打码），关闭后立即解锁完整明文。
        star_store.insert_session(
            crate::star_gate::StarSessionView {
                login: "tester".into(),
                avatar_url: String::new(),
                starred: true,
                owner_exempt: false,
                verified_at: now,
                expires_at: now + crate::star_gate::SESSION_TTL_MS,
            },
            "gh-token".into(),
        );
        let still_masked: serde_json::Value =
            auth(client.get(format!("{admin_base}/api/admin/me")))
                .send()
                .await
                .unwrap()
                .json()
                .await
                .unwrap();
        assert_eq!(still_masked["maskSubscriptionUrls"], true);
        assert_eq!(still_masked["subscriptionUrlsMasked"], true);

        let turned_off: serde_json::Value =
            auth(client.put(format!("{admin_base}/api/admin/subscription-url-mask")))
                .json(&json!({ "masked": false }))
                .send()
                .await
                .unwrap()
                .json()
                .await
                .unwrap();
        assert_eq!(turned_off["masked"], false);
        assert_eq!(turned_off["effectiveMasked"], false);

        let subs_full: Vec<serde_json::Value> =
            auth(client.get(format!("{admin_base}/api/admin/subscriptions?hours=24")))
                .send()
                .await
                .unwrap()
                .json()
                .await
                .unwrap();
        assert_eq!(subs_full[0]["subUrls"][0], secret_sub);
        assert_eq!(subs_full[0]["subId"], secret_sub_id);
        let stats_full: serde_json::Value =
            auth(client.get(format!("{admin_base}/api/admin/stats?hours=24")))
                .send()
                .await
                .unwrap()
                .json()
                .await
                .unwrap();
        assert_eq!(stats_full["topSubIds"][0]["value"], secret_sub_id);
        let sources_full: serde_json::Value =
            auth(client.get(format!("{admin_base}/api/admin/aggregation/sources")))
                .send()
                .await
                .unwrap()
                .json()
                .await
                .unwrap();
        assert_eq!(sources_full["items"][0]["url"], secret_source);

        // 4. 已 Star 时可随时重新开启脱敏；若解除 Star 验证，即使开关曾关闭也立即自动恢复打码。
        let turned_on: serde_json::Value =
            auth(client.put(format!("{admin_base}/api/admin/subscription-url-mask")))
                .json(&json!({ "masked": true }))
                .send()
                .await
                .unwrap()
                .json()
                .await
                .unwrap();
        assert_eq!(turned_on["effectiveMasked"], true);
        auth(client.put(format!("{admin_base}/api/admin/subscription-url-mask")))
            .json(&json!({ "masked": false }))
            .send()
            .await
            .unwrap();
        auth(client.post(format!("{admin_base}/api/admin/star/reset")))
            .send()
            .await
            .unwrap();
        let after_reset: Vec<serde_json::Value> =
            auth(client.get(format!("{admin_base}/api/admin/subscriptions?hours=24")))
                .send()
                .await
                .unwrap()
                .json()
                .await
                .unwrap();
        assert!(!after_reset[0]["subUrls"][0].as_str().unwrap().contains("secret123456"));
    }

    #[tokio::test]
    async fn masked_blacklist_reason_and_write_guards() {
        let mut cfg = ServerConfig::from_env();
        cfg.host = "127.0.0.1".into();
        cfg.port = 0;
        cfg.admin_host = "127.0.0.1".into();
        cfg.admin_port = 0;
        cfg.admin_password = Some("mask-bl-secret".into());
        cfg.db_path = ":memory:".into();
        cfg.dev_frontend_url = None;
        cfg.dev_public_url = None;
        cfg.default_settings = RuntimeSettings {
            rate_limit_enabled: false,
            ..RuntimeSettings::default()
        };
        let state = AppState::new(cfg).unwrap();
        let db = state.db.clone();
        let secret_sub_id = "f400c54473c8beec7f01289f70307269";
        let secret_url = "https://panel.example.com/api/v1/sub?token=secret987654";

        // 预设一条带敏感订阅 ID 的 IP 黑名单备注与一条带内联 URL 的域名黑名单备注。
        db.upsert_blacklist(
            &crate::models::BlacklistInput {
                rule_type: crate::models::BlacklistType::Ip,
                pattern: "203.0.113.10".into(),
                reason: Some(format!("来自订阅统计 {secret_sub_id}")),
                enabled: Some(true),
                expires_in_minutes: None,
                expires_at: None,
            },
            "manual",
        )
        .unwrap();
        db.upsert_blacklist(
            &crate::models::BlacklistInput {
                rule_type: crate::models::BlacklistType::Domain,
                pattern: "bad.example.com".into(),
                reason: Some(format!("备注 {secret_url}")),
                enabled: Some(true),
                expires_in_minutes: None,
                expires_at: None,
            },
            "manual",
        )
        .unwrap();

        let (_public, admin_base) = spawn_dual(state).await;
        let client = Client::new();
        let auth = |request: reqwest::RequestBuilder| {
            request.header(header::AUTHORIZATION, "Bearer mask-bl-secret")
        };

        // 1. 脱敏态下 GET /api/admin/blacklist 应对 IP/域名规则的 reason 打码。
        let rules: Vec<serde_json::Value> =
            auth(client.get(format!("{admin_base}/api/admin/blacklist")))
                .send()
                .await
                .unwrap()
                .json()
                .await
                .unwrap();
        let ip_rule = rules.iter().find(|r| r["pattern"] == "203.0.113.10").unwrap();
        assert_eq!(ip_rule["reason"], "来自订阅统计 f4•••69");
        let domain_rule = rules.iter().find(|r| r["pattern"] == "bad.example.com").unwrap();
        let domain_reason = domain_rule["reason"].as_str().unwrap();
        assert!(domain_reason.contains("panel.example.com"));
        assert!(domain_reason.contains(crate::secure_store::MASK_BULLET));
        assert!(!domain_reason.contains("secret987654"));

        // 2. 脱敏态下新增含 ••• 的 url / sub_id 黑名单规则应返回 400。
        let reject_url = auth(client.post(format!("{admin_base}/api/admin/blacklist")))
            .json(&json!({ "type": "url", "pattern": "https://panel.example.com/sub?token=se•••54" }))
            .send()
            .await
            .unwrap();
        assert_eq!(reject_url.status(), StatusCode::BAD_REQUEST);
        let reject_sub_id = auth(client.post(format!("{admin_base}/api/admin/blacklist")))
            .json(&json!({ "type": "sub_id", "pattern": "f4•••69" }))
            .send()
            .await
            .unwrap();
        assert_eq!(reject_sub_id.status(), StatusCode::BAD_REQUEST);

        // 3. 导入含脱敏 url / sub_id 条目的备份时跳过损坏条目，非脱敏条目正常导入。
        let import_res = auth(client.post(format!("{admin_base}/api/admin/config/import")))
            .json(&json!({
                "blacklist": [
                    { "type": "url", "pattern": "https://panel.example.com/sub?token=se•••54" },
                    { "type": "sub_id", "pattern": "f4•••69" },
                    { "type": "ip", "pattern": "203.0.113.99", "reason": "imported ok" }
                ]
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(import_res.status(), StatusCode::OK);
        let after_import = db.list_blacklist(None, true).unwrap();
        assert!(after_import.iter().any(|r| r.pattern == "203.0.113.99"));
        assert!(!after_import.iter().any(|r| r.pattern.contains(crate::secure_store::MASK_BULLET)));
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
        cfg.admin_password = Some("test-admin-secret".into());
        cfg.default_settings.version_provider = "mus".into();
        cfg.db_path = ":memory:".into();
        cfg.dev_frontend_url = None;
        cfg.default_settings.rate_limit_enabled = false;

        let state = AppState::new(cfg).unwrap();
        seed_unmasked_admin(&state);
        seed_test_backend(&state, "测试后端", &format!("http://{up_addr}"), "up-secret");
        let (public_base, admin_base) = spawn_dual(state).await;
        let client = Client::new();
        let no_redirect = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap();

        // 1. Embedded Vue UI served under /admin/ on the admin listener.
        let ui_res = client.get(format!("{admin_base}/admin/")).send().await.unwrap();
        assert_eq!(ui_res.status(), 200);
        let ui_html = ui_res.text().await.unwrap();
        assert!(ui_html.contains("<title>Subgate · 订阅转换防护后台</title>"));
        assert!(ui_html.contains("name=\"copyright\" content=\"Copyright (c)"));
        assert!(ui_html.contains("name=\"source\" content=\"https://github.com/geekMus/subgate\""));
        assert!(ui_html.contains("application/ld+json"));
        assert!(ui_html.contains("data-copyright=\"Copyright (c)"));
        assert!(ui_html.contains("data-app=\"subgate\""));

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
        assert!(info_html.contains("<title>Subgate · 订阅转换</title>"));
        assert!(info_html.contains("<div id=\"app\">"));
        assert!(info_html.contains("/ui/assets/"));
        assert!(info_html.contains("name=\"copyright\" content=\"Copyright (c)"));
        assert!(info_html.contains("name=\"source\" content=\"https://github.com/geekMus/subgate\""));
        assert!(info_html.contains("application/ld+json"));
        assert!(info_html.contains("id=\"project-jsonld\""));
        assert!(info_html.contains("data-copyright=\"Copyright (c)"));
        assert!(info_html.contains("data-app=\"subgate\""));
        assert!(info_html.contains("data-source=\"https://github.com/geekMus/subgate\""));
        assert!(!info_html.contains("id=\"entry-url\""));
        assert!(!info_html.contains("app-version-info"));
        assert!(!info_html.contains("build-commit"));
        assert!(!info_html.contains("build-time"));
        assert!(!info_html.contains("build-branch"));
        assert!(!info_html.contains(env!("SUBGATE_VERSION")));
        assert!(!info_html.contains(env!("SUBGATE_BUILD_COMMIT")));
        assert!(!info_html.contains("humans.txt"));
        assert!(!info_html.contains("version.json"));
        assert!(!info_html.contains("__VERSION__"));
        assert!(!info_html.contains("__PAGE_BODY__"));
        assert!(!info_html.contains("/api/admin"));
        let public_config: serde_json::Value = client
            .get(format!("{public_base}/api/public/config"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(public_config["brandName"], "Subgate");
        assert_eq!(public_config["shortLink"]["enabled"], true);
        assert_eq!(public_config["shortLink"]["defaultTtlDays"], 90);
        assert_eq!(public_config["shortLink"]["slidingRenewal"], true);
        assert!(public_config.get("shortLinkPublicBaseUrl").is_none());
        if let Some(rest) = info_html.split("/ui/assets/").nth(1) {
            let file = rest.split('"').next().unwrap_or("");
            if !file.is_empty() {
                let asset_res = client
                    .get(format!("{public_base}/ui/assets/{file}"))
                    .send()
                    .await
                    .unwrap();
                assert_eq!(asset_res.status(), StatusCode::OK);
                assert_eq!(
                    asset_res.headers().get(header::CACHE_CONTROL).unwrap(),
                    "public, max-age=31536000, immutable"
                );
            }
        }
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
        assert!(not_found_html.contains("name=\"copyright\" content=\"Copyright (c)"));
        assert!(not_found_html.contains("name=\"source\" content=\"https://github.com/geekMus/subgate\""));
        assert!(not_found_html.contains("id=\"project-jsonld\""));
        assert!(not_found_html.contains("id=\"app-version-info\""));
        assert!(not_found_html.contains("__SUBGATE_ATTRIBUTION__"));
        assert!(not_found_html.contains("__SUBCONVERTER_GUARD_ATTRIBUTION__"));
        assert!(not_found_html.contains("data-copyright=\"Copyright (c)"));
        assert!(not_found_html.contains("data-app=\"subgate\""));
        assert!(!not_found_html.contains("内部管理端口"));
        assert!(!not_found_html.contains("/api/admin"));
        assert!(!not_found_html.contains(env!("SUBGATE_BUILD_COMMIT")));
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
        assert!(forbidden_html.contains("name=\"copyright\" content=\"Copyright (c)"));
        assert!(forbidden_html.contains("id=\"project-jsonld\""));
        assert!(forbidden_html.contains("data-copyright=\"Copyright (c)"));
        assert!(forbidden_html.contains("__SUBGATE_ATTRIBUTION__"));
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

        // 5. Logs contain subscription identity, parsed node count and traffic metadata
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
        assert_eq!(logs.items[0].response_kind.as_deref(), Some("subscription"));
        assert_eq!(logs.items[0].node_count, Some(1));
        let userinfo = logs.items[0]
            .userinfo
            .as_ref()
            .expect("subscription userinfo should be recorded");
        assert_eq!(userinfo.upload, Some(100));
        assert_eq!(userinfo.download, Some(200));
        assert_eq!(userinfo.total, Some(10000));
        assert_eq!(userinfo.expire, Some(1893456000));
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
        assert_eq!(log_detail.id, logs.items[0].id);
        assert_eq!(log_detail.node_count, Some(1));
        assert_eq!(
            log_detail.userinfo.as_ref().and_then(|info| info.total),
            Some(10000)
        );
        assert!(log_detail_text.contains("nodeCount"));
        assert!(log_detail_text.contains("userinfo"));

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
        // 请求地址与查询串已加密，无法按 URL 片段检索；改为取最近日志后按响应类型定位。
        let non_sub_logs_text = client
            .get(format!("{admin_base}/api/admin/logs?page_size=200"))
            .header(header::COOKIE, &cookie_pair)
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap();
        let non_sub_logs: PaginatedResponse<RequestLogRecord> =
            serde_json::from_str(&non_sub_logs_text).unwrap();
        assert!(non_sub_logs.total >= 1);
        let non_sub_row = non_sub_logs
            .items
            .iter()
            .find(|item| item.response_kind.as_deref() == Some("other"))
            .expect("non-subscription log should be recorded");
        assert_eq!(non_sub_row.node_count, None);
        assert!(non_sub_row.userinfo.is_none());
        // 命中记录读回时仍是解密后的明文。
        assert!(non_sub_row.query_raw.contains("not_a_subscription_token"));
        assert!(non_sub_row.sub_urls.is_empty());
        assert!(non_sub_row.sub_domains.is_empty());
        assert!(non_sub_row.sub_ids.is_empty());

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
        assert_eq!(subs[0]["latestLogId"], logs.items[0].id);
        assert_eq!(subs[0]["nodeCount"], 1);
        assert_eq!(subs[0]["upload"], 100);
        assert_eq!(subs[0]["download"], 200);
        assert_eq!(subs[0]["total"], 10000);
        assert_eq!(subs[0]["expire"], 1893456000);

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

        // 9. Storage overview and cleanup endpoints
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

        // LAN clients are sent to the Vite dev port on the host they used,
        // not to their own loopback interface.
        let res = client
            .get(format!("{base}/admin/logs?tab=2&q=abc"))
            .header(header::HOST, "192.168.31.133:27101")
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::FOUND);
        assert_eq!(
            res.headers().get(header::LOCATION).unwrap().to_str().unwrap(),
            "http://192.168.31.133:27102/admin/logs?tab=2&q=abc"
        );

        let res = client
            .get(format!("{base}/admin"))
            .header(header::HOST, "subgate.lan:27101")
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::FOUND);
        assert_eq!(
            res.headers().get(header::LOCATION).unwrap().to_str().unwrap(),
            "http://subgate.lan:27102/admin/"
        );

        let res = client
            .get(format!("{base}/"))
            .header(header::HOST, "192.168.31.133:27101")
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::FOUND);
        assert_eq!(
            res.headers().get(header::LOCATION).unwrap().to_str().unwrap(),
            "http://192.168.31.133:27102/admin/"
        );

        // API endpoints are unaffected by the dev redirect.
        let res = client.get(format!("{base}/healthz")).send().await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
    }

    #[test]
    fn dev_redirect_origin_rewrites_loopback_host_only() {
        assert_eq!(
            dev_redirect_origin("http://127.0.0.1:27102", Some("192.168.1.20:27101")),
            "http://192.168.1.20:27102"
        );
        assert_eq!(
            dev_redirect_origin("http://localhost:27102/", Some("subgate.lan:27101")),
            "http://subgate.lan:27102"
        );
        assert_eq!(
            dev_redirect_origin("http://127.0.0.1:27102", Some("[::1]:27101")),
            "http://[::1]:27102"
        );
        assert_eq!(
            dev_redirect_origin("http://127.0.0.1:27102", None),
            "http://127.0.0.1:27102"
        );
        // Explicit non-loopback dev origins are respected verbatim.
        assert_eq!(
            dev_redirect_origin("https://dev.example.com:27102", Some("192.168.1.20:27101")),
            "https://dev.example.com:27102"
        );
        // Malformed Host headers fall back to the configured origin.
        assert_eq!(
            dev_redirect_origin("http://127.0.0.1:27102", Some("bad host")),
            "http://127.0.0.1:27102"
        );
    }

    #[tokio::test]
    async fn dev_public_url_proxies_public_page_to_vite() {
        let vite_router = Router::new()
            .route(
                "/ui/",
                axum_get(|| async {
                    (
                        [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
                        "<div id=\"app\"></div><script type=\"module\" src=\"/ui/@vite/client\"></script>",
                    )
                }),
            )
            .route(
                "/ui/main.ts",
                axum_get(|uri: axum::http::Uri| async move {
                    (
                        [(header::CONTENT_TYPE, "text/javascript")],
                        format!("// {}", uri.path_and_query().map(|v| v.as_str()).unwrap_or("")),
                    )
                }),
            );
        let vite_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let vite_addr = vite_listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(vite_listener, vite_router).await.unwrap();
        });

        let mut cfg = ServerConfig::from_env();
        cfg.host = "127.0.0.1".into();
        cfg.port = 0;
        cfg.db_path = ":memory:".into();
        cfg.dev_frontend_url = None;
        cfg.dev_public_url = Some(format!("http://{vite_addr}"));
        cfg.default_settings.rate_limit_enabled = false;

        let state = AppState::new(cfg).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(
                listener,
                build_public_router(state).into_make_service_with_connect_info::<SocketAddr>(),
            )
            .await
            .unwrap();
        });

        let client = Client::new();
        let base = format!("http://{addr}");

        let page = client.get(format!("{base}/")).send().await.unwrap();
        assert_eq!(page.status(), StatusCode::OK);
        assert_eq!(
            page.headers().get(header::CONTENT_TYPE).unwrap(),
            "text/html; charset=utf-8"
        );
        assert_eq!(page.headers().get(header::CACHE_CONTROL).unwrap(), "no-store");
        let csp = page
            .headers()
            .get(header::CONTENT_SECURITY_POLICY)
            .unwrap()
            .to_str()
            .unwrap();
        assert!(csp.contains("connect-src 'self' ws:"));
        assert!(page.text().await.unwrap().contains("/ui/@vite/client"));

        let module = client
            .get(format!("{base}/ui/main.ts?import&t=123"))
            .send()
            .await
            .unwrap();
        assert_eq!(module.status(), StatusCode::OK);
        assert_eq!(
            module.headers().get(header::CONTENT_TYPE).unwrap(),
            "text/javascript"
        );
        assert_eq!(
            module.text().await.unwrap(),
            "// /ui/main.ts?import&t=123"
        );

        // Other public endpoints never go through the Vite proxy.
        let version = client.get(format!("{base}/version")).send().await.unwrap();
        assert_eq!(version.status(), StatusCode::OK);
        assert!(version.text().await.unwrap().starts_with("subgate v"));
    }

    #[test]
    fn dev_public_target_url_maps_index_to_vite_base() {
        assert_eq!(
            dev_public_target_url("http://127.0.0.1:27103", "/", ""),
            "http://127.0.0.1:27103/ui/"
        );
        assert_eq!(
            dev_public_target_url("http://127.0.0.1:27103/", "/ui/main.ts", "import&t=1"),
            "http://127.0.0.1:27103/ui/main.ts?import&t=1"
        );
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
        cfg.admin_password = Some("test-admin-secret".into());
        cfg.secret_key = Some("test-master-key".into());
        cfg.alert_webhook_url = None;
        cfg.dev_frontend_url = None;
        cfg.default_settings = RuntimeSettings {
            rate_limit_enabled: false,
            ..RuntimeSettings::default()
        };

        let state = AppState::new(cfg).unwrap();
        seed_unmasked_admin(&state);
        let (public_base, admin_base) = spawn_dual(state).await;
        let base = admin_base;
        let client = Client::new();
        // Authenticate admin API calls with the configured admin password.
        let auth = |req: reqwest::RequestBuilder| req.bearer_auth("test-admin-secret");

        // A fresh instance has no default backend; add failing + healthy backends.
        let list: serde_json::Value = auth(client.get(format!("{base}/api/admin/backends")))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(list["items"].as_array().unwrap().len(), 0);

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

        // 2) Probe + routing update.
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

        // 5) Subscriptions insight, audit, metrics, config export/import.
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
        cfg.admin_password = Some("test-admin-secret".into());
        cfg.dev_frontend_url = None;
        cfg.default_settings = RuntimeSettings {
            rate_limit_enabled: false,
            ..RuntimeSettings::default()
        };
        let state = AppState::new(cfg).unwrap();
        seed_unmasked_admin(&state);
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
        assert!(public_html.contains("<title>Subgate · 订阅转换</title>"));
        assert!(public_html.contains("/ui/assets/"));
        assert!(public_html.contains("name=\"copyright\" content=\"Copyright (c)"));
        assert!(public_html.contains("name=\"source\" content=\"https://github.com/geekMus/subgate\""));
        assert!(public_html.contains("id=\"project-jsonld\""));
        assert!(public_html.contains("data-copyright=\"Copyright (c)"));
        assert!(public_html.contains("data-app=\"subgate\""));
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
        assert!(admin_csp.contains("frame-src 'none'"));
        assert!(admin_csp.contains("connect-src 'self'"));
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
        let not_found_page = render_public_error_page(StatusCode::NOT_FOUND);
        assert!(not_found_page.contains("404 · Subgate"));
        assert!(not_found_page.contains("页面不存在"));
        assert!(not_found_page.contains("noindex,nofollow"));
        assert!(not_found_page.contains("error-hero"));
        assert!(not_found_page.contains("id=\"error-back\""));
        assert!(not_found_page.contains("返回首页"));
        assert!(not_found_page.contains("返回上一页"));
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
    async fn admin_password_uses_fixed_default_when_not_configured_and_can_be_changed() {
        let mut cfg = ServerConfig::from_env();
        cfg.host = "127.0.0.1".into();
        cfg.port = 0;
        cfg.admin_host = "127.0.0.1".into();
        cfg.admin_port = 0;
        cfg.admin_password = None;
        cfg.db_path = ":memory:".into();
        cfg.dev_frontend_url = None;
        cfg.default_settings = RuntimeSettings {
            rate_limit_enabled: false,
            ..RuntimeSettings::default()
        };
        let state = AppState::new(cfg).unwrap();
        let initial_password = DEFAULT_ADMIN_PASSWORD;
        assert_eq!(initial_password, "password");
        assert!(state.using_default_admin_password());
        assert!(state.verify_admin_password(initial_password));
        assert!(!state.verify_admin_password("anything"));

        let (_public_base, admin_base) = spawn_dual(state).await;
        let client = Client::new();
        let unauth_me: serde_json::Value = client
            .get(format!("{admin_base}/api/admin/me"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(unauth_me["usingDefaultPassword"], false);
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
        let login_json: serde_json::Value = login.json().await.unwrap();
        assert_eq!(login_json["usingDefaultPassword"], true);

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
        let new_login_json: serde_json::Value = new_login.json().await.unwrap();
        assert_eq!(new_login_json["usingDefaultPassword"], false);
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
        cfg.default_settings = RuntimeSettings {
            rate_limit_enabled: false,
            ..RuntimeSettings::default()
        };
        let state = AppState::new(cfg).unwrap();
        assert!(state.using_default_admin_password());
        assert!(state.verify_admin_password(DEFAULT_ADMIN_PASSWORD));
        state.update_admin_password("persisted-secret-123").unwrap();
        drop(state);

        let mut cfg2 = ServerConfig::from_env();
        cfg2.host = "127.0.0.1".into();
        cfg2.port = 0;
        cfg2.admin_host = "127.0.0.1".into();
        cfg2.admin_port = 0;
        cfg2.db_path = db_path_str;
        cfg2.admin_password = Some("env-password-123".into());
        cfg2.default_settings = RuntimeSettings {
            rate_limit_enabled: false,
            ..RuntimeSettings::default()
        };
        let state2 = AppState::new(cfg2).unwrap();
        assert!(!state2.using_default_admin_password());
        assert!(state2.verify_admin_password("persisted-secret-123"));
        assert!(!state2.verify_admin_password("env-password-123"));
        assert!(!state2.verify_admin_password(DEFAULT_ADMIN_PASSWORD));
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
        for _ in 0..5 {
            let res = client
                .get(format!("{admin_base}/api/admin/me"))
                .bearer_auth("wrong-token")
                .send()
                .await
                .unwrap();
            assert_eq!(res.status(), StatusCode::OK);
        }
        let me_locked = client
            .get(format!("{admin_base}/api/admin/me"))
            .bearer_auth("test-admin-secret")
            .send()
            .await
            .unwrap();
        assert_eq!(me_locked.status(), StatusCode::TOO_MANY_REQUESTS);
        assert!(me_locked.headers().contains_key(header::RETRY_AFTER));
        let stats_locked = client
            .get(format!("{admin_base}/api/admin/stats"))
            .bearer_auth("test-admin-secret")
            .send()
            .await
            .unwrap();
        assert_eq!(stats_locked.status(), StatusCode::TOO_MANY_REQUESTS);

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
        let base_secs = (crate::db::now_ms() / 1000) as u64;
        let enable_code =
            crate::auth::totp_code(&secret_hex, base_secs.saturating_sub(30)).expect("TOTP code");
        let enabled = client
            .post(format!("{admin_base}/api/admin/security/totp/enable"))
            .bearer_auth("test-admin-secret")
            .json(&json!({ "code": enable_code }))
            .send()
            .await
            .unwrap();
        assert_eq!(enabled.status(), StatusCode::OK);

        // Password-as-Bearer must be rejected while TOTP is enabled.
        let bearer_blocked = client
            .get(format!("{admin_base}/api/admin/security/totp"))
            .bearer_auth("test-admin-secret")
            .send()
            .await
            .unwrap();
        assert_eq!(bearer_blocked.status(), StatusCode::UNAUTHORIZED);

        // Replaying the enable TOTP step must be rejected.
        let replay = client
            .post(format!("{admin_base}/api/admin/login"))
            .json(&json!({ "password": "test-admin-secret", "totp": enable_code }))
            .send()
            .await
            .unwrap();
        assert_eq!(replay.status(), StatusCode::UNAUTHORIZED);

        let missing = client
            .post(format!("{admin_base}/api/admin/login"))
            .json(&json!({ "password": "test-admin-secret" }))
            .send()
            .await
            .unwrap();
        assert_eq!(missing.status(), StatusCode::UNAUTHORIZED);
        let missing_json: serde_json::Value = missing.json().await.unwrap();
        assert_eq!(missing_json["totpRequired"], true);

        let current_code = crate::auth::totp_code(&secret_hex, base_secs).unwrap();
        let login_ok = client
            .post(format!("{admin_base}/api/admin/login"))
            .json(&json!({ "password": "test-admin-secret", "totp": current_code }))
            .send()
            .await
            .unwrap();
        assert_eq!(login_ok.status(), StatusCode::OK);
        let session_cookie = login_ok
            .headers()
            .get(reqwest::header::SET_COOKIE)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.split(';').next())
            .expect("session cookie")
            .to_string();

        let disable_code = crate::auth::totp_code(&secret_hex, base_secs + 30).unwrap();
        let disabled = client
            .post(format!("{admin_base}/api/admin/security/totp/disable"))
            .header(reqwest::header::COOKIE, &session_cookie)
            .json(&json!({ "currentPassword": "test-admin-secret", "code": disable_code }))
            .send()
            .await
            .unwrap();
        assert_eq!(disabled.status(), StatusCode::OK);
        let status_after: serde_json::Value = client
            .get(format!("{admin_base}/api/admin/security/totp"))
            .header(reqwest::header::COOKIE, &session_cookie)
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
            cfg.admin_password = Some("test-admin-secret".into());
            cfg.db_path = db_path.into();
            cfg.dev_frontend_url = None;
            cfg.alert_webhook_url = None;
            cfg.alert_cooldown_sec = 300;
            cfg.allow_private_outbound = true;
            cfg.default_settings.rate_limit_enabled = false;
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
        assert_eq!(initial["webhookUrl"], "");
        assert_eq!(initial["cooldownSec"], 300);
        assert!(initial.get("webhookType").is_none());
        assert!(initial.get("telegramChatId").is_none());

        let unconfigured_test = auth(client.post(format!("{admin_base}/api/admin/alerts/test")))
            .send()
            .await
            .unwrap();
        assert_eq!(unconfigured_test.status(), StatusCode::BAD_REQUEST);

        for (body, expected) in [
            (json!({"webhookUrl": "not-a-url"}), "Webhook 地址"),
            (json!({"webhookUrl": "ftp://example.com/hook"}), "Webhook 地址"),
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
        assert_eq!(saved["cooldownSec"], 45);
        assert!(saved.get("webhookType").is_none());
        assert!(saved.get("telegramChatId").is_none());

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

        // 旧版本数据库里的 webhookType / telegramChatId 字段在新版本中可安全忽略。
        let legacy_raw = json!({
            "webhookUrl": hook_url,
            "webhookType": "feishu",
            "telegramChatId": "chat-legacy",
            "cooldownSec": 120
        })
        .to_string();
        restarted
            .db
            .set_app_setting(crate::alert::ALERT_SETTINGS_KEY, &legacy_raw)
            .unwrap();
        let legacy_state = AppState::new(build_cfg(&db_path_str)).unwrap();
        let legacy = legacy_state.alerts.current_settings();
        assert_eq!(legacy.webhook_url, hook_url);
        assert_eq!(legacy.cooldown_sec, 120);

        let _ = std::fs::remove_file(&db_path);
        for suffix in ["-wal", "-shm"] {
            let mut raw = db_path.as_os_str().to_os_string();
            raw.push(suffix);
            let _ = std::fs::remove_file(std::path::PathBuf::from(raw));
        }
    }

    #[tokio::test]
    async fn config_export_and_import_roundtrip_alert_settings() {
        let (state, _public_base, admin_base, client) = test_admin_state().await;
        let auth = |req: reqwest::RequestBuilder| req.bearer_auth("test-admin-secret");
        let hook = "https://example.com/hook?token=abc";

        let saved: serde_json::Value = auth(client.put(format!("{admin_base}/api/admin/alerts/settings")))
            .json(&json!({
                "webhookUrl": hook,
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
        assert_eq!(secret_export["alerts"]["cooldownSec"], 60);
        assert!(secret_export["alerts"].get("webhookType").is_none());
        assert!(secret_export["alerts"].get("telegramChatId").is_none());

        let disabled: serde_json::Value = auth(client.put(format!("{admin_base}/api/admin/alerts/settings")))
            .json(&json!({
                "webhookUrl": "",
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
        assert_eq!(restored.cooldown_sec, 60);

        let bad_url = auth(client.post(format!("{admin_base}/api/admin/config/import")))
            .json(&json!({ "alerts": { "webhookUrl": "ftp://example.com/hook" } }))
            .send()
            .await
            .unwrap();
        assert_eq!(bad_url.status(), StatusCode::BAD_REQUEST);
        assert_eq!(state.alerts.current_settings().webhook_url, hook, "非法导入不应改变当前告警配置");

        // 旧版导出文件里的 webhookType / telegramChatId 应被忽略，仅按通用 Webhook 导入。
        let legacy_import: serde_json::Value = auth(client.post(format!("{admin_base}/api/admin/config/import")))
            .json(&json!({
                "alerts": {
                    "webhookUrl": hook,
                    "webhookType": "wecom",
                    "telegramChatId": "chat-123",
                    "cooldownSec": 90
                }
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(legacy_import["ok"], true, "{legacy_import}");
        assert_eq!(legacy_import["alertsImported"], true);
        let restored = state.alerts.current_settings();
        assert_eq!(restored.webhook_url, hook);
        assert_eq!(restored.cooldown_sec, 90);
    }

    // -----------------------------------------------------------------------
    // Converter / managed lifecycle test helpers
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
            );
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(listener, router).await.unwrap();
        });
        format!("http://{addr}")
    }

    #[tokio::test]
    async fn routing_endpoints_removed_and_subconverter_backend_flow() {
        let base_a = spawn_marker_upstream("backend-a").await;
        let base_b = spawn_marker_upstream("backend-b").await;

        let mut cfg = ServerConfig::from_env();
        cfg.host = "127.0.0.1".into();
        cfg.port = 0;
        cfg.admin_password = Some("test-admin-secret".into());
        cfg.db_path = ":memory:".into();
        cfg.dev_frontend_url = None;
        cfg.default_settings.rate_limit_enabled = false;
        let state = AppState::new(cfg).unwrap();
        seed_unmasked_admin(&state);
        let (public_base, admin_base) = spawn_dual(state).await;
        let client = Client::new();
        let auth = |req: reqwest::RequestBuilder| req.bearer_auth("test-admin-secret");

        let backends: serde_json::Value = auth(client.get(format!("{admin_base}/api/admin/backends")))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(
            backends["items"].as_array().unwrap().len(),
            0,
            "fresh instance must not seed a default backend"
        );

        // Capability probing and route simulation endpoints are removed.
        let probe_req = client.post(format!(
            "{admin_base}/api/admin/backends/1/capabilities/probe"
        ));
        let probe_removed = auth(probe_req).send().await.unwrap();
        assert_eq!(probe_removed.status(), StatusCode::NOT_FOUND);
        let simulate_req = client
            .post(format!("{admin_base}/api/admin/routing/simulate"))
            .json(&json!({ "target": "clash" }));
        let simulate_removed = auth(simulate_req).send().await.unwrap();
        assert_eq!(simulate_removed.status(), StatusCode::NOT_FOUND);
        for path in [
            "/api/admin/backends/1/action",
            "/api/admin/backends/action",
            "/api/admin/backend/action",
        ] {
            let removed = auth(
                client
                    .post(format!("{admin_base}{path}"))
                    .json(&json!({ "action": "readconf" })),
            )
            .send()
            .await
            .unwrap();
            assert!(
                matches!(
                    removed.status(),
                    StatusCode::NOT_FOUND | StatusCode::METHOD_NOT_ALLOWED
                ),
                "{path} should be removed, got {}",
                removed.status()
            );
        }

        // Legacy engine/capabilities fields are ignored; backends are plain subconverter nodes.
        let create_a = auth(client.post(format!("{admin_base}/api/admin/backends")))
            .json(&json!({
                "name": "backend-a",
                "url": base_a,
                "engine": "subconverter",
                "weight": 1,
                "enabled": true
            }))
            .send().await.unwrap();
        assert_eq!(create_a.status(), StatusCode::CREATED);
        let create_a_json: serde_json::Value = create_a.json().await.unwrap();
        assert!(create_a_json["backend"].get("engine").is_none());
        assert!(create_a_json["backend"].get("capabilities").is_none());

        let create_b = auth(client.post(format!("{admin_base}/api/admin/backends")))
            .json(&json!({
                "name": "backend-b",
                "url": base_b,
                "weight": 1,
                "enabled": true
            }))
            .send().await.unwrap();
        assert_eq!(create_b.status(), StatusCode::CREATED);

        // Legacy routing rules / capability filter fields are ignored and not persisted.
        let routing_saved: serde_json::Value = auth(client.put(format!("{admin_base}/api/admin/routing")))
            .json(&json!({
                "cacheEnabled": false,
                "capabilityFilterEnabled": true,
                "rules": [{
                    "id": "rename-rule",
                    "name": "legacy rule",
                    "enabled": true,
                    "match": { "targets": ["clash"] },
                    "action": { "requireTarget": true }
                }]
            }))
            .send().await.unwrap().json().await.unwrap();
        assert!(routing_saved.get("capabilityFilterEnabled").is_none());
        assert!(routing_saved.get("rules").is_none());

        let proxied = client
            .get(format!("{public_base}/sub?target=clash&url=https%3A%2F%2Fexample.com%2Fsub&rename=true&cb=route1"))
            .send().await.unwrap();
        assert_eq!(proxied.status(), StatusCode::OK);
        let proxied_text = proxied.text().await.unwrap();
        assert!(proxied_text.contains("backend-"), "unexpected body: {proxied_text}");

        let logs: serde_json::Value = auth(client.get(format!("{admin_base}/api/admin/logs?pageSize=10")))
            .send().await.unwrap().json().await.unwrap();
        let log = logs["items"].as_array().unwrap().first().expect("log entry");
        assert!(log.get("routeRule").is_none());
        assert!(log.get("routeReason").is_none());
        assert!(["backend-a", "backend-b"].contains(&log["backendName"].as_str().unwrap_or("")));
    }

    #[tokio::test]
    async fn subgate_can_chain_as_backend_with_bounded_cycle_guard() {
        use std::collections::HashMap;
        use std::sync::atomic::{AtomicUsize, Ordering};
        use axum::Router;
        use axum::extract::Query;
        use axum::http::HeaderMap;
        use axum::routing::get as axum_get;
        use tokio::net::TcpListener;

        let mock_body = "proxies:\n  - name: chained-node\n    type: vless\n    server: chain.example.com\n    port: 443\n";
        let calls = std::sync::Arc::new(AtomicUsize::new(0));
        let seen = std::sync::Arc::new(std::sync::Mutex::new((
            String::new(),
            String::new(),
            String::new(),
        )));
        let calls_route = std::sync::Arc::clone(&calls);
        let seen_route = std::sync::Arc::clone(&seen);
        let upstream_router = Router::new()
            .route("/version", axum_get(|| async { "subconverter v0.9.0 mock" }))
            .route(
                "/sub",
                axum_get(
                    move |Query(query): Query<HashMap<String, String>>, headers: HeaderMap| {
                        let calls = std::sync::Arc::clone(&calls_route);
                        let seen = std::sync::Arc::clone(&seen_route);
                        async move {
                            calls.fetch_add(1, Ordering::SeqCst);
                            *seen.lock().unwrap() = (
                                query.get("target").cloned().unwrap_or_default(),
                                headers
                                    .get("x-subgate-hop")
                                    .and_then(|value| value.to_str().ok())
                                    .unwrap_or("")
                                    .to_string(),
                                headers
                                    .get("x-subgate-depth")
                                    .and_then(|value| value.to_str().ok())
                                    .unwrap_or("")
                                    .to_string(),
                            );
                            Response::builder()
                                .status(StatusCode::OK)
                                .header("content-type", "text/yaml; charset=utf-8")
                                .header(
                                    "subscription-userinfo",
                                    "upload=1; download=2; total=3; expire=1893456000",
                                )
                                .body(Body::from(mock_body))
                                .unwrap()
                        }
                    },
                ),
            );
        let upstream_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let upstream_addr = upstream_listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(upstream_listener, upstream_router).await.unwrap();
        });

        let make_state = |backend_url: Option<&str>| {
            let mut cfg = ServerConfig::from_env();
            cfg.host = "127.0.0.1".into();
            cfg.port = 0;
            cfg.allow_private_outbound = true;
            cfg.db_path = ":memory:".into();
            cfg.dev_frontend_url = None;
            cfg.dev_public_url = None;
            cfg.default_settings.rate_limit_enabled = false;
            cfg.default_settings.geo_mode = "off".into();
            cfg.default_settings.short_link_enabled = true;
            cfg.default_settings.short_link_create_per_minute = 20;
            let state = AppState::new(cfg).unwrap();
            if let Some(url) = backend_url {
                seed_test_backend(&state, "upstream", url, "");
            }
            state
        };

        let state_b = make_state(Some(&format!("http://{upstream_addr}")));
        let (public_b, _admin_b) = spawn_dual(state_b.clone()).await;
        let state_a = make_state(Some(&public_b));
        let (public_a, _admin_a) = spawn_dual(state_a.clone()).await;
        let client = Client::new();

        // Subgate B's /version is accepted by the normal backend probe.
        let backend = state_a.pool.backends().into_iter().next().expect("backend");
        let probe_http = state_a.http.current();
        let probe = crate::upstream::probe_backend(&probe_http, &backend)
            .await
            .expect("subgate backend probe should succeed");
        assert!(
            probe.0.to_ascii_lowercase().contains("subgate"),
            "unexpected probe version: {}",
            probe.0
        );

        let encode = |pairs: &[(&str, &str)]| {
            let mut serializer = url::form_urlencoded::Serializer::new(String::new());
            for (key, value) in pairs {
                serializer.append_pair(key, value);
            }
            serializer.finish()
        };
        let source = "https://example.com/sub";
        let query = encode(&[
            ("target", "auto"),
            ("url", source),
            ("config", "https://example.com/config.ini"),
        ]);
        let chained = client
            .get(format!("{public_a}/sub?{query}"))
            .header("user-agent", "FlClash/0.8.80")
            .send()
            .await
            .unwrap();
        assert_eq!(chained.status(), StatusCode::OK);
        let body = chained.text().await.unwrap();
        assert!(body.contains("chained-node"), "{body}");
        let (seen_target, seen_hop, seen_depth) = seen.lock().unwrap().clone();
        assert_eq!(seen_target, "clash");
        assert!(seen_hop.is_empty(), "legacy hop header leaked: {seen_hop}");
        assert_eq!(seen_depth, "2");
        assert_eq!(calls.load(Ordering::SeqCst), 1);

        // The legacy x-subgate-hop marker no longer blocks an upstream Subgate.
        let legacy = client
            .get(format!(
                "{public_b}/sub?{}",
                encode(&[("target", "clash"), ("url", source)])
            ))
            .header("x-subgate-hop", "1")
            .send()
            .await
            .unwrap();
        assert_eq!(legacy.status(), StatusCode::OK);
        assert_eq!(calls.load(Ordering::SeqCst), 2);

        // Forwarding depth is bounded before cache/singleflight work.
        let too_deep = client
            .get(format!(
                "{public_a}/sub?{}",
                encode(&[("target", "clash"), ("url", source)])
            ))
            .header("x-subgate-depth", "17")
            .send()
            .await
            .unwrap();
        assert_eq!(too_deep.status(), StatusCode::BAD_REQUEST);
        assert!(too_deep.text().await.unwrap().contains("嵌套层级过深"));

        // Finite nesting through this site's own short link remains allowed.
        let now = crate::db::now_ms();
        let finite_url = format!("{public_a}/d/finite12");
        state_a
            .db
            .insert_short_link(
                "finite12",
                "/sub?target=clash&url=https%3A%2F%2Fexample.com%2Fsub",
                "finite",
                90,
                now + 86_400_000,
                now,
            )
            .unwrap();
        let finite = client
            .get(format!(
                "{public_a}/sub?{}",
                encode(&[("target", "clash"), ("url", &finite_url)])
            ))
            .send()
            .await
            .unwrap();
        assert_eq!(finite.status(), StatusCode::OK);
        assert!(finite.text().await.unwrap().contains("chained-node"));
        let create_finite = client
            .post(format!("{public_a}/api/public/short-links"))
            .json(&json!({
                "targetPath": format!("/sub?{}", encode(&[("target", "clash"), ("url", &finite_url)]))
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(create_finite.status(), StatusCode::CREATED);

        // A self-referencing short link is still rejected to avoid infinite recursion.
        let loop_url = format!("{public_a}/d/loop1234");
        let loop_query = encode(&[("target", "clash"), ("url", &loop_url)]);
        state_a
            .db
            .insert_short_link(
                "loop1234",
                &format!("/sub?{loop_query}"),
                "cycle",
                90,
                now + 86_400_000,
                now,
            )
            .unwrap();
        for (url, expected) in [
            (format!("{public_a}/d/loop1234"), "循环嵌套"),
            (
                format!(
                    "{public_a}/sub?{}",
                    encode(&[("target", "clash"), ("url", &loop_url)])
                ),
                "循环嵌套",
            ),
        ] {
            let cyclic = client.get(url).send().await.unwrap();
            assert_eq!(cyclic.status(), StatusCode::BAD_REQUEST);
            assert!(cyclic.text().await.unwrap().contains(expected));
        }
        let create_cycle = client
            .post(format!("{public_a}/api/public/short-links"))
            .json(&json!({
                "targetPath": format!("/sub?{}", encode(&[("target", "clash"), ("url", &loop_url)]))
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(create_cycle.status(), StatusCode::BAD_REQUEST);
        assert!(create_cycle.text().await.unwrap().contains("循环嵌套"));
        // Rejected cyclic requests must not have reached any backend.
        assert_eq!(calls.load(Ordering::SeqCst), 3);
    }

    #[derive(Clone)]
    struct MockConverterState {
        version: String,
        name: String,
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

    async fn wait_converter_task<A>(
        client: &reqwest::Client,
        admin_base: &str,
        task_id: u64,
        auth: &A,
    ) -> serde_json::Value
    where
        A: Fn(reqwest::RequestBuilder) -> reqwest::RequestBuilder,
    {
        for _ in 0..200 {
            let detail: serde_json::Value = auth(client
                .get(format!("{admin_base}/api/admin/converters/tasks/{task_id}")))
                .send()
                .await
                .unwrap()
                .json()
                .await
                .unwrap();
            let task = detail["task"].clone();
            if matches!(task["status"].as_str(), Some("success" | "error")) {
                return task;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        panic!("converter task {task_id} did not finish in time");
    }

    fn mock_converter_router(state: MockConverterState) -> Router {
        Router::new()
            .route("/version", axum_get(mock_conv_version))
            .route("/sub", axum_get(mock_conv_sub))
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
        let mut containers = st.containers.lock().unwrap();
        if containers.values().any(|container| container.name == name) {
            return (
                StatusCode::CONFLICT,
                Json(json!({ "message": format!("Conflict. The container name \"/{name}\" is already in use") })),
            )
                .into_response();
        }
        containers.insert(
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
        drop(containers);
        (StatusCode::CREATED, Json(json!({ "Id": id }))).into_response()
    }

    async fn mock_docker_start(
        axum::extract::State(st): axum::extract::State<MockDockerState>,
        axum::extract::Path(id): axum::extract::Path<String>,
    ) -> Response {
        let (ip, port, image, name, _token) = {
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
        let app = mock_converter_router(MockConverterState { version: image, name });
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

    async fn mock_docker_rename(
        axum::extract::State(st): axum::extract::State<MockDockerState>,
        axum::extract::Path(id): axum::extract::Path<String>,
        axum::extract::Query(q): axum::extract::Query<HashMap<String, String>>,
    ) -> Response {
        let new_name = q.get("name").cloned().unwrap_or_default();
        if new_name.trim().is_empty() {
            return (StatusCode::BAD_REQUEST, Json(json!({ "message": "name is required" }))).into_response();
        }
        let mut containers = st.containers.lock().unwrap();
        if containers
            .values()
            .any(|container| container.id != id && container.name == new_name)
        {
            return (
                StatusCode::CONFLICT,
                Json(json!({ "message": format!("Conflict. The container name \"/{new_name}\" is already in use") })),
            )
                .into_response();
        }
        let Some(container) = containers.get_mut(&id) else {
            return (StatusCode::NOT_FOUND, Json(json!({ "message": "No such container" }))).into_response();
        };
        container.name = new_name;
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
            .route("/v1.41/containers/{id}/rename", axum_post(mock_docker_rename))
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

    fn mock_single_container_name(st: &MockDockerState) -> String {
        let guard = st.containers.lock().unwrap();
        guard
            .values()
            .next()
            .map(|container| container.name.clone())
            .unwrap_or_default()
    }

    async fn test_admin_state() -> (AppState, String, String, reqwest::Client) {
        let mut cfg = ServerConfig::from_env();
        cfg.host = "127.0.0.1".into();
        cfg.port = 0;
        cfg.allow_private_outbound = true;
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
        let state = AppState::new(cfg).unwrap();
        seed_unmasked_admin(&state);
        let (public_base, admin_base) = spawn_dual(state.clone()).await;
        (state, public_base, admin_base, Client::new())
    }

    fn seed_unmasked_admin(state: &AppState) {
        let now = crate::db::now_ms();
        state.star.insert_session(
            crate::star_gate::StarSessionView {
                login: "test-user".into(),
                avatar_url: String::new(),
                starred: true,
                owner_exempt: false,
                verified_at: now,
                expires_at: now + crate::star_gate::SESSION_TTL_MS,
            },
            "test-gh-token".into(),
        );
        let mut settings = state.get_settings().as_ref().clone();
        settings.mask_subscription_urls = false;
        let _ = state.db.save_settings(&settings);
        state.set_settings(settings);
    }

    fn seed_test_backend(state: &AppState, name: &str, url: &str, token: &str) -> i64 {
        let encrypted = state.encrypt_secret(token);
        let record = state
            .db
            .insert_backend(name, url, &encrypted, 1, true, false, None, "", "manual")
            .unwrap();
        crate::admin::reload_pool_from_db(state).unwrap();
        record.id
    }

    #[tokio::test]
    async fn builtin_rule_ini_route_and_public_config_value() {
        let (state, public_base, _admin_base, client) = test_admin_state().await;
        let route = "/__sg/rules/subgate-online-full-cf.ini";
        let res = client
            .get(format!("{public_base}{route}"))
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let etag = res
            .headers()
            .get("etag")
            .and_then(|value| value.to_str().ok())
            .unwrap()
            .to_string();
        assert_eq!(
            res.headers().get("content-type").and_then(|value| value.to_str().ok()),
            Some("text/plain; charset=utf-8")
        );
        let body = res.text().await.unwrap();
        assert!(body.contains("custom_proxy_group=🚀 节点选择"));
        assert!(body.contains("ruleset=🎯 全球直连"));
        let cached = client
            .get(format!("{public_base}{route}"))
            .header("if-none-match", &etag)
            .send()
            .await
            .unwrap();
        assert_eq!(cached.status(), StatusCode::NOT_MODIFIED);

        let mut settings = (*state.get_settings()).clone();
        settings.public_base_url = "https://sub.example.com".into();
        state.set_settings(settings);
        let public_config: serde_json::Value = client
            .get(format!("{public_base}/api/public/config"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(
            public_config["remoteConfigs"][0]["options"][0]["value"],
            "https://sub.example.com/__sg/rules/subgate-default.ini"
        );
        assert_eq!(public_config["remoteConfigs"][0]["options"][0]["dynamic"], true);

        let mut settings = (*state.get_settings()).clone();
        settings.builtin_rules_enabled = false;
        state.set_settings(settings);
        let disabled = client
            .get(format!("{public_base}{route}"))
            .send()
            .await
            .unwrap();
        assert_eq!(disabled.status(), StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn default_rule_library_inspection_sources_and_deletion_flow() {
        let fixture = r#"[custom]
ruleset=Proxy,[]DOMAIN-SUFFIX,example.org
ruleset=Proxy,[]FINAL
custom_proxy_group=Proxy`select`.*
"#;
        let rule_router = Router::new().route(
            "/rules.ini",
            axum_get(move || async move {
                Response::builder()
                    .status(StatusCode::OK)
                    .header("content-type", "text/plain; charset=utf-8")
                    .body(Body::from(fixture))
                    .unwrap()
            }),
        );
        let rule_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let rule_addr = rule_listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(rule_listener, rule_router).await.unwrap();
        });

        let (_state, public_base, admin_base, client) = test_admin_state().await;
        let auth = |req: reqwest::RequestBuilder| req.bearer_auth("test-admin-secret");

        let rules: serde_json::Value = auth(
            client.get(format!("{admin_base}/api/admin/rules")),
        )
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        let default_rule = rules["rules"]
            .as_array()
            .unwrap()
            .iter()
            .find(|rule| rule["id"] == "subgate-default")
            .expect("default rule seeded in library");
        assert_eq!(default_rule["status"], "published");
        assert_eq!(default_rule["publicGroups"], json!(["内置规则"]));

        let public_config: serde_json::Value = client
            .get(format!("{public_base}/api/public/config"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let default_option = &public_config["remoteConfigs"][0]["options"][0];
        assert_eq!(
            default_option["label"],
            crate::rule_center::DEFAULT_RULE_NAME
        );
        assert_eq!(default_option["dynamic"], true);
        assert!(default_option["value"]
            .as_str()
            .unwrap()
            .ends_with("/__sg/rules/subgate-default.ini"));

        let local_url = format!("http://{rule_addr}/rules.ini");
        let mut settings: serde_json::Value = auth(
            client.get(format!("{admin_base}/api/admin/settings")),
        )
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        settings["remoteConfigs"].as_array_mut().unwrap().push(json!({
            "group": "自建规则",
            "label": "本地测试规则",
            "url": local_url,
            "tags": []
        }));
        let saved = auth(client.put(format!("{admin_base}/api/admin/settings")))
            .json(&settings)
            .send()
            .await
            .unwrap();
        assert_eq!(saved.status(), StatusCode::OK);

        let inspect_sources: serde_json::Value = auth(
            client.get(format!("{admin_base}/api/admin/rules/inspect/sources")),
        )
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        let targets = inspect_sources["targets"].as_array().unwrap();
        assert!(targets
            .iter()
            .any(|target| target["kind"] == "rule" && target["ruleId"] == "subgate-default"));
        assert!(targets.iter().any(|target| {
            target["kind"] == "public"
                && target["label"] == "本地测试规则"
                && target["url"] == local_url
        }));

        let inspected_default: serde_json::Value = auth(
            client
                .post(format!("{admin_base}/api/admin/rules/inspect"))
                .json(&json!({ "ruleId": "subgate-default" })),
        )
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        assert_eq!(inspected_default["targetKind"], "internal");
        assert_eq!(
            inspected_default["name"],
            crate::rule_center::DEFAULT_RULE_NAME
        );

        let inspected_public: serde_json::Value = auth(
            client
                .post(format!("{admin_base}/api/admin/rules/inspect"))
                .json(&json!({ "url": local_url, "name": "本地测试规则" })),
        )
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        assert_eq!(inspected_public["name"], "本地测试规则");
        assert_eq!(inspected_public["summary"]["format"], "ini");
        assert_eq!(inspected_public["routing"]["finalTarget"], "Proxy");
        assert!(inspected_public["entries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["value"] == "DOMAIN-SUFFIX,example.org"));

        let deleted: serde_json::Value = auth(
            client.delete(format!("{admin_base}/api/admin/rules/subgate-default")),
        )
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        assert_eq!(deleted["ok"], true);
        assert_eq!(deleted["removedPublicEntries"], 1);
        let settings_after: serde_json::Value = auth(
            client.get(format!("{admin_base}/api/admin/settings")),
        )
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        assert!(settings_after["dynamicRules"]
            .as_array()
            .unwrap()
            .iter()
            .all(|rule| rule["id"] != "subgate-default"));
        assert!(settings_after["remoteConfigs"]
            .as_array()
            .unwrap()
            .iter()
            .all(|item| item["dynamicRuleId"] != "subgate-default"));

        let restored: serde_json::Value = auth(
            client.post(format!("{admin_base}/api/admin/rules/restore-preset")),
        )
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        assert_eq!(restored["id"], "subgate-default");
        assert_eq!(restored["name"], crate::rule_center::DEFAULT_RULE_NAME);
        assert_eq!(restored["status"], "published");
        assert_eq!(restored["publicGroups"], json!(["内置规则"]));

        let public_after_restore: serde_json::Value = client
            .get(format!("{public_base}/api/public/config"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let restored_option = &public_after_restore["remoteConfigs"][0]["options"][0];
        assert_eq!(
            restored_option["label"],
            crate::rule_center::DEFAULT_RULE_NAME
        );
        assert_eq!(restored_option["dynamic"], true);

        let settings_restored: serde_json::Value = auth(
            client.get(format!("{admin_base}/api/admin/settings")),
        )
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        assert!(settings_restored["dynamicRules"]
            .as_array()
            .unwrap()
            .iter()
            .any(|rule| rule["id"] == "subgate-default"));
    }

    #[tokio::test]
    async fn builtin_rule_request_rewrites_config_and_applies_policy() {
        let fixture = r#"proxies:
  - name: "🇩🇪 德国 01"
    type: vless
    server: de.example.com
    port: 443
  - name: "TR Istanbul"
    type: vless
    server: tr.example.com
    port: 443
  - name: "node-in-01"
    type: vless
    server: in.example.com
    port: 443
proxy-groups:
  - name: "🚀 节点选择"
    type: select
    proxies: ["🇭🇰 香港节点", "DIRECT"]
  - name: "🇭🇰 香港节点"
    type: url-test
    proxies: []
    url: http://www.gstatic.com/generate_204
    interval: 300
rules:
  - MATCH,🚀 节点选择
"#;
        let seen_config = Arc::new(Mutex::new(Vec::<String>::new()));
        let seen_clone = Arc::clone(&seen_config);
        let upstream_router = Router::new()
            .route("/version", axum_get(|| async { "subconverter v0.9.0 mock" }))
            .route(
                "/sub",
                axum_get(move |axum::extract::Query(q): axum::extract::Query<std::collections::HashMap<String, String>>| {
                    let seen = Arc::clone(&seen_clone);
                    async move {
                        if let Some(config) = q.get("config") {
                            seen.lock().unwrap().push(config.clone());
                        }
                        Response::builder()
                            .status(StatusCode::OK)
                            .header("content-type", "text/yaml; charset=utf-8")
                            .body(Body::from(fixture))
                            .unwrap()
                    }
                }),
            );
        let upstream_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let upstream_addr = upstream_listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(upstream_listener, upstream_router).await.unwrap();
        });

        let (state, public_base, admin_base, client) = test_admin_state().await;
        seed_test_backend(&state, "mock", &format!("http://{upstream_addr}"), "");

        let config = "https://rules.subgate.invalid/__sg/rules/subgate-online-full-cf.ini";
        let mut serializer = url::form_urlencoded::Serializer::new(String::new());
        serializer.append_pair("target", "clash");
        serializer.append_pair("url", "https://sub.example.com/sub");
        serializer.append_pair("config", config);
        let query = serializer.finish();
        let res = client
            .get(format!("{public_base}/sub?{query}"))
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let body = res.text().await.unwrap();
        assert!(body.contains("🇩🇪 德国节点"), "{body}");
        assert!(body.contains("🇹🇷 土耳其节点"), "{body}");
        assert!(body.contains("🇮🇳 印度节点"), "{body}");
        let doc: serde_yaml::Value = serde_yaml::from_str(&body).unwrap();
        let groups = doc.get("proxy-groups").and_then(serde_yaml::Value::as_sequence).unwrap();
        let main = groups
            .iter()
            .find(|group| group.get("name").and_then(serde_yaml::Value::as_str) == Some("🚀 节点选择"))
            .and_then(|group| group.get("proxies"))
            .and_then(serde_yaml::Value::as_sequence)
            .unwrap();
        let main_names: Vec<&str> = main.iter().filter_map(serde_yaml::Value::as_str).collect();
        for expected in ["🇩🇪 德国节点", "🇹🇷 土耳其节点", "🇮🇳 印度节点"] {
            assert!(main_names.contains(&expected), "{main_names:?}");
        }
        let configs = seen_config.lock().unwrap().clone();
        assert_eq!(configs.len(), 1);
        assert_eq!(configs[0], crate::builtin_rules::ACL4SSR_ONLINE_FULL_CF_SOURCE);

        assert_eq!(state.metrics.region_policy_applied_total.load(Ordering::Relaxed), 1);
        assert_eq!(state.metrics.region_policy_groups_created_total.load(Ordering::Relaxed), 3);

        let diagnostics: serde_json::Value = client
            .get(format!("{admin_base}/api/admin/region-diagnostics"))
            .bearer_auth("test-admin-secret")
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let entries = diagnostics["entries"].as_array().unwrap();
        assert_eq!(entries.len(), 1);
        let report = &entries[0]["report"];
        assert_eq!(report["ruleId"], "subgate-online-full-cf");
        assert_eq!(report["countryCounts"]["DE"], 1);
        assert_eq!(report["countryCounts"]["TR"], 1);
        assert_eq!(report["countryCounts"]["IN"], 1);
        assert_eq!(report["groupsCreated"].as_array().unwrap().len(), 3);
        assert_eq!(report["sourceCounts"]["fallback"], 0);
        let raw = diagnostics.to_string();
        assert!(!raw.contains("🇩🇪 德国 01"));
        assert!(!raw.contains("de.example.com"));
    }

    #[tokio::test]
    async fn builtin_rule_region_policy_uses_local_geo_fallback() {
        let fixture = r#"proxies:
  - name: "专线 01"
    type: vless
    server: 81.2.69.142
    port: 443
proxy-groups:
  - name: "🚀 节点选择"
    type: select
    proxies: ["🇭🇰 香港节点", "DIRECT"]
  - name: "🇭🇰 香港节点"
    type: url-test
    proxies: []
    url: http://www.gstatic.com/generate_204
    interval: 300
rules:
  - MATCH,🚀 节点选择
"#;
        let upstream_router = Router::new()
            .route("/version", axum_get(|| async { "subconverter v0.9.0 mock" }))
            .route(
                "/sub",
                axum_get(move || async move {
                    Response::builder()
                        .status(StatusCode::OK)
                        .header("content-type", "text/yaml; charset=utf-8")
                        .body(Body::from(fixture))
                        .unwrap()
                }),
            );
        let upstream_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let upstream_addr = upstream_listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(upstream_listener, upstream_router).await.unwrap();
        });
        let (state, public_base, _admin_base, client) = test_admin_state().await;
        seed_test_backend(&state, "mock", &format!("http://{upstream_addr}"), "");
        let db_path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("server/tests/fixtures/GeoIP2-City-Test.mmdb")
            .to_string_lossy()
            .into_owned();
        let mut settings = (*state.get_settings()).clone();
        settings.geo_mode = "local".into();
        settings.geo_local_db_path = db_path;
        settings.region_policy_geo_fallback = true;
        state.set_settings(settings);

        let mut serializer = url::form_urlencoded::Serializer::new(String::new());
        serializer.append_pair("target", "clash");
        serializer.append_pair("url", "https://sub.example.com/sub");
        serializer.append_pair(
            "config",
            "https://rules.subgate.invalid/__sg/rules/subgate-online-full-cf.ini",
        );
        let query = serializer.finish();
        let res = client
            .get(format!("{public_base}/sub?{query}"))
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let body = res.text().await.unwrap();
        assert!(body.contains("🇬🇧 英国节点"), "{body}");
        assert!(body.contains("专线 01"), "{body}");
        assert_eq!(state.metrics.region_geo_lookups_total.load(Ordering::Relaxed), 1);
        assert_eq!(
            state.metrics.region_geo_cache_hits_total.load(Ordering::Relaxed),
            0
        );

        let cached = client
            .get(format!("{public_base}/sub?{query}"))
            .send()
            .await
            .unwrap();
        assert!(cached.text().await.unwrap().contains("🇬🇧 英国节点"));
        assert_eq!(state.metrics.region_geo_lookups_total.load(Ordering::Relaxed), 1);
        assert_eq!(
            state.metrics.region_geo_cache_hits_total.load(Ordering::Relaxed),
            1
        );

        let mut settings = (*state.get_settings()).clone();
        settings.region_policy_geo_fallback = false;
        state.set_settings(settings);
        let disabled = client
            .get(format!("{public_base}/sub?{query}"))
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap();
        assert!(disabled.contains("🌐 其他节点"), "{disabled}");
        assert!(!disabled.contains("🇬🇧 英国节点"), "{disabled}");
    }

    #[tokio::test]
    async fn region_policy_settings_validate_and_persist() {
        let (state, public_base, admin_base, client) = test_admin_state().await;
        let auth = |req: reqwest::RequestBuilder| req.bearer_auth("test-admin-secret");
        let mut settings: serde_json::Value = auth(
            client.get(format!("{admin_base}/api/admin/settings")),
        )
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        settings["publicBaseUrl"] = json!("https://sub.example.com");
        settings["builtinFetchMode"] = json!("mirror");
        settings["regionPolicyGeoFallback"] = json!(false);
        settings["regionPolicyConflict"] = json!("geo_first");
        settings["regionPriority"] = json!(["tr", " IN ", "TR"]);
        let saved: serde_json::Value = auth(
            client.put(format!("{admin_base}/api/admin/settings")),
        )
        .json(&settings)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        assert_eq!(saved["publicBaseUrl"], "https://sub.example.com");
        assert_eq!(saved["builtinFetchMode"], "mirror");
        assert_eq!(saved["regionPolicyGeoFallback"], false);
        assert_eq!(saved["regionPolicyConflict"], "geo_first");
        assert_eq!(saved["regionPriority"], json!(["TR", "IN"]));

        let public_config: serde_json::Value = client
            .get(format!("{public_base}/api/public/config"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(
            public_config["remoteConfigs"][0]["options"][0]["value"],
            "https://sub.example.com/__sg/rules/subgate-default.ini"
        );

        for (key, value) in [
            ("regionPriority", json!(["ZZ"])),
            ("builtinFetchMode", json!("invalid")),
            ("regionPolicyConflict", json!("invalid")),
            ("publicBaseUrl", json!("https://sub.example.com/path")),
        ] {
            let mut bad = saved.clone();
            bad[key] = value;
            let rejected = auth(client.put(format!("{admin_base}/api/admin/settings")))
                .json(&bad)
                .send()
                .await
                .unwrap();
            assert_eq!(rejected.status(), StatusCode::BAD_REQUEST, "{key}");
        }
        assert_eq!(
            state.get_settings().region_priority,
            vec!["TR".to_string(), "IN".to_string()]
        );
    }

    #[tokio::test]
    async fn announcements_validate_persist_and_publish_only_active() {
        let (state, public_base, admin_base, client) = test_admin_state().await;
        let auth = |req: reqwest::RequestBuilder| req.bearer_auth("test-admin-secret");
        let mut settings: serde_json::Value = auth(
            client.get(format!("{admin_base}/api/admin/settings")),
        )
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();

        let now = now_ms();
        settings["announcements"] = json!([
            {
                "id": "maint",
                "title": " 维护通知 ",
                "content": "今晚维护\r\n请提前保存配置",
                "level": "WARNING",
                "enabled": true,
                "dismissible": true,
                "startAt": now - 60_000,
                "endAt": now + 3_600_000,
                "updatedAt": 0
            },
            {
                "id": "future",
                "title": "稍后生效",
                "content": "明天见",
                "level": "info",
                "enabled": true,
                "dismissible": true,
                "startAt": now + 3_600_000
            },
            {
                "id": "off",
                "title": "已停用",
                "content": "",
                "level": "info",
                "enabled": false,
                "dismissible": true
            },
            { "title": "", "content": "" }
        ]);
        let saved: serde_json::Value = auth(
            client.put(format!("{admin_base}/api/admin/settings")),
        )
        .json(&settings)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        let items = saved["announcements"].as_array().unwrap();
        assert_eq!(items.len(), 3);
        assert_eq!(items[0]["title"], "维护通知");
        assert_eq!(items[0]["content"], "今晚维护\n请提前保存配置");
        assert_eq!(items[0]["level"], "warning");
        assert!(items[0]["updatedAt"].as_i64().unwrap() > 0);
        assert_eq!(state.get_settings().announcements.len(), 3);

        // 公告能力已下线：公开引导配置不再下发公告。
        let public_config: serde_json::Value = client
            .get(format!("{public_base}/api/public/config"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert!(public_config.get("announcements").is_none());

        for bad in [
            json!({ "title": "级别无效", "content": "x", "level": "urgent" }),
            json!({ "title": "时间倒置", "content": "x", "startAt": now + 10_000, "endAt": now }),
            json!({ "title": "不可关闭", "content": "x", "dismissible": false }),
            json!({
                "title": "x".repeat(crate::models::MAX_ANNOUNCEMENT_TITLE_CHARS + 1),
                "content": "x"
            }),
        ] {
            let mut rejected_settings = saved.clone();
            rejected_settings["announcements"] = json!([bad]);
            let rejected = auth(
                client.put(format!("{admin_base}/api/admin/settings")),
            )
            .json(&rejected_settings)
            .send()
            .await
            .unwrap();
            assert_eq!(rejected.status(), StatusCode::BAD_REQUEST);
        }
        assert_eq!(state.get_settings().announcements.len(), 3);
    }

    #[tokio::test]
    async fn rule_postprocess_defaults_and_settings_validation_persist() {
        let (state, _public_base, admin_base, client) = test_admin_state().await;
        let auth = |req: reqwest::RequestBuilder| req.bearer_auth("test-admin-secret");

        let unauthorized = client
            .get(format!("{admin_base}/api/admin/rule-postprocess/defaults"))
            .send()
            .await
            .unwrap();
        assert_eq!(unauthorized.status(), StatusCode::UNAUTHORIZED);

        let defaults: serde_json::Value = auth(
            client.get(format!("{admin_base}/api/admin/rule-postprocess/defaults")),
        )
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        let profile = &defaults["defaults"];
        assert_eq!(profile["baseSource"], "builtin");
        assert!(profile["regionNamingFormat"]
            .as_str()
            .unwrap()
            .contains("{flag}"));
        assert_eq!(profile["regionFallbackEnabled"], true);
        assert_eq!(profile["regionPruneUnused"], true);
        assert_eq!(profile["regionGroupTemplate"]["type"], "url-test");
        assert!(!profile["regionSelectors"]["all"].as_array().unwrap().is_empty());
        assert_eq!(
            profile["regionSelectors"]["preferred"]["📺 巴哈姆特"],
            json!(["TW"])
        );

        let mut settings: serde_json::Value = auth(
            client.get(format!("{admin_base}/api/admin/settings")),
        )
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        settings["rulePostprocess"]["baseSource"] = json!("upstream");
        settings["rulePostprocess"]["upstreamUrl"] =
            json!(" https://rules.example.com/custom.ini ");
        settings["rulePostprocess"]["regionNamingFormat"] = json!(" [{iso}] {name_en} ");
        settings["rulePostprocess"]["regionFallbackName"] = json!(" Other ");
        settings["rulePostprocess"]["regionFallbackEnabled"] = json!(false);
        settings["rulePostprocess"]["regionPruneUnused"] = json!(false);
        settings["rulePostprocess"]["regionGroupTemplate"] = json!({
            "type": "fallback",
            "url": "https://example.com/204",
            "interval": 120,
            "timeout": 10,
            "tolerance": 100
        });
        settings["rulePostprocess"]["regionSelectors"]["preferred"] =
            json!({"🚀 节点选择": ["hk", " jp "]});
        settings["rulePostprocess"]["regionAliases"] =
            json!([{"token": " Hinet ", "iso2": "tw"}]);
        settings["rulePostprocess"]["extraRules"] = json!([
            " DOMAIN-SUFFIX,example.com,🚀 节点选择 ",
            "DOMAIN-SUFFIX,example.com,🚀 节点选择",
            ""
        ]);
        let saved: serde_json::Value = auth(
            client.put(format!("{admin_base}/api/admin/settings")),
        )
        .json(&settings)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        assert_eq!(saved["rulePostprocess"]["baseSource"], "upstream");
        assert_eq!(
            saved["rulePostprocess"]["upstreamUrl"],
            "https://rules.example.com/custom.ini"
        );
        assert_eq!(
            saved["rulePostprocess"]["regionNamingFormat"],
            "[{iso}] {name_en}"
        );
        assert_eq!(saved["rulePostprocess"]["regionFallbackName"], "Other");
        assert_eq!(saved["rulePostprocess"]["regionFallbackEnabled"], false);
        assert_eq!(saved["rulePostprocess"]["regionPruneUnused"], false);
        assert_eq!(
            saved["rulePostprocess"]["regionGroupTemplate"]["type"],
            "fallback"
        );
        assert_eq!(
            saved["rulePostprocess"]["regionSelectors"]["preferred"]["🚀 节点选择"],
            json!(["HK", "JP"])
        );
        assert_eq!(
            saved["rulePostprocess"]["regionAliases"],
            json!([{"token": "Hinet", "iso2": "TW"}])
        );
        assert_eq!(
            saved["rulePostprocess"]["extraRules"],
            json!(["DOMAIN-SUFFIX,example.com,🚀 节点选择"])
        );

        let live = state.get_settings();
        assert_eq!(live.rule_postprocess.base_source, "upstream");
        assert_eq!(
            live.rule_postprocess.region_selectors.preferred["🚀 节点选择"],
            vec!["HK".to_string(), "JP".to_string()]
        );
        let reloaded = state
            .db
            .load_settings(&crate::models::RuntimeSettings::default());
        assert_eq!(reloaded.rule_postprocess, live.rule_postprocess);

        for (key, value) in [
            ("baseSource", json!("invalid")),
            ("upstreamUrl", json!("ftp://rules.example.com/custom.ini")),
            ("regionNamingFormat", json!("no-placeholder")),
            ("regionNamingFormat", json!("{unknown}")),
            (
                "regionGroupTemplate",
                json!({"type":"invalid","url":"https://example.com/204","interval":300,"tolerance":50}),
            ),
            (
                "regionGroupTemplate",
                json!({"type":"url-test","url":"not-a-url","interval":300,"tolerance":50}),
            ),
            (
                "regionSelectors",
                json!({"all":[],"regions":[],"append":[],"keep":[],"none":[],"preferred":{"🚀 节点选择":["ZZ"]}}),
            ),
            ("regionAliases", json!([{"token":"Hinet","iso2":"ZZ"}])),
            ("extraRules", json!(["BADRULE"])),
        ] {
            let mut bad = saved.clone();
            bad["rulePostprocess"][key] = value;
            let rejected = auth(client.put(format!("{admin_base}/api/admin/settings")))
                .json(&bad)
                .send()
                .await
                .unwrap();
            assert_eq!(rejected.status(), StatusCode::BAD_REQUEST, "{key}");
        }
        let mut missing_upstream = saved.clone();
        missing_upstream["rulePostprocess"]["upstreamUrl"] = json!(" ");
        let rejected = auth(client.put(format!("{admin_base}/api/admin/settings")))
            .json(&missing_upstream)
            .send()
            .await
            .unwrap();
        assert_eq!(rejected.status(), StatusCode::BAD_REQUEST);
        assert_eq!(
            state.get_settings().rule_postprocess.upstream_url,
            "https://rules.example.com/custom.ini"
        );
    }

    #[tokio::test]
    async fn dynamic_rule_authoring_publish_public_route_and_conversion_flow() {
        use std::sync::Mutex;

        let fixture = r#"proxies:
  - name: "🇩🇪 德国 01"
    type: vless
    server: de.example.com
    port: 443
  - name: "TR Istanbul"
    type: vless
    server: tr.example.com
    port: 443
  - name: "node-in-01"
    type: vless
    server: in.example.com
    port: 443
proxy-groups:
  - name: "🚀 节点选择"
    type: select
    proxies: ["🇭🇰 香港节点", "DIRECT"]
  - name: "🇭🇰 香港节点"
    type: url-test
    proxies: []
    url: http://www.gstatic.com/generate_204
    interval: 300
rules:
  - MATCH,🚀 节点选择
"#;
        let seen_config = Arc::new(Mutex::new(Vec::<String>::new()));
        let seen_clone = Arc::clone(&seen_config);
        let upstream_router = Router::new()
            .route("/version", axum_get(|| async { "subconverter v0.9.0 mock" }))
            .route(
                "/sub",
                axum_get(
                    move |axum::extract::Query(q): axum::extract::Query<
                        std::collections::HashMap<String, String>,
                    >| {
                        let seen = Arc::clone(&seen_clone);
                        async move {
                            if let Some(config) = q.get("config") {
                                seen.lock().unwrap().push(config.clone());
                            }
                            Response::builder()
                                .status(StatusCode::OK)
                                .header("content-type", "text/yaml; charset=utf-8")
                                .body(Body::from(fixture))
                                .unwrap()
                        }
                    },
                ),
            );
        let upstream_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let upstream_addr = upstream_listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(upstream_listener, upstream_router).await.unwrap();
        });

        let (state, public_base, admin_base, client) = test_admin_state().await;
        let mut seeded = (*state.get_settings()).clone();
        seeded.remote_configs.push(crate::models::RemoteConfigItem {
            group: "静态".into(),
            label: "静态 ACL".into(),
            url: "https://example.com/ACL4SSR_Online.ini".into(),
            tags: vec![],
            is_default: false,
            builtin_id: None,
            dynamic_rule_id: None,
        });
        state.set_settings(seeded);
        seed_test_backend(&state, "mock", &format!("http://{upstream_addr}"), "");
        let auth = |req: reqwest::RequestBuilder| req.bearer_auth("test-admin-secret");

        let sources: serde_json::Value = auth(
            client.get(format!("{admin_base}/api/admin/rules/sources")),
        )
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        assert!(sources["sources"]
            .as_array()
            .unwrap()
            .iter()
            .all(|source| source["kind"] == "remote" && source["builtinId"].is_null()));
        assert_eq!(sources["defaultGroup"], "内置规则");

        let inspect_sources: serde_json::Value = auth(
            client.get(format!("{admin_base}/api/admin/rules/inspect/sources")),
        )
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        let targets = inspect_sources["targets"].as_array().unwrap();
        assert!(targets
            .iter()
            .any(|target| target["kind"] == "rule" && target["ruleId"] == "subgate-default"));
        assert!(targets.iter().any(|target| target["kind"] == "public"
            && target["url"].as_str().unwrap_or("").contains("ACL4SSR_Online.ini")));

        let parsed: serde_json::Value = auth(
            client
                .post(format!("{admin_base}/api/admin/rules/parse"))
                .json(&json!({
                    "kind": "content",
                    "label": crate::rule_center::DEFAULT_RULE_NAME,
                    "group": "内置规则",
                    "content": crate::builtin_rules::all()[0].static_config
                })),
        )
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        assert_eq!(parsed["validation"]["ok"], true, "{parsed}");
        assert_eq!(parsed["source"]["kind"], "manual");
        let mut spec = parsed["spec"].clone();
        let mut profile = parsed["profile"].clone();
        let entries = spec["entries"].as_array_mut().unwrap();
        let final_index = entries
            .iter()
            .position(|entry| entry["kind"] == "inline" && entry["value"] == "FINAL")
            .expect("final entry");
        entries.insert(
            final_index,
            json!({
                "id": "custom1",
                "target": "🚀 节点选择",
                "value": "DOMAIN-SUFFIX,dyn-test.example",
                "kind": "inline",
                "enabled": true
            }),
        );
        profile["extraRules"] = json!(["DOMAIN-SUFFIX,extra-test.example,DIRECT"]);

        let validation: serde_json::Value = auth(
            client
                .post(format!("{admin_base}/api/admin/rules/validate"))
                .json(&json!({
                    "name": "My Rule",
                    "spec": spec.clone(),
                    "profile": profile.clone()
                })),
        )
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        assert_eq!(validation["ok"], true, "{validation}");

        let preview: serde_json::Value = auth(
            client
                .post(format!("{admin_base}/api/admin/rules/preview"))
                .json(&json!({
                    "name": "My Rule",
                    "spec": spec.clone(),
                    "profile": profile.clone(),
                    "routeTest": "www.google.com"
                })),
        )
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        assert_eq!(preview["validation"]["ok"], true, "{preview}");
        assert!(preview["renderedIni"]
            .as_str()
            .unwrap()
            .contains("ruleset=🚀 节点选择,[]DOMAIN-SUFFIX,dyn-test.example"));
        assert_eq!(preview["routeTest"]["kind"], "final");
        assert_eq!(preview["routeTest"]["target"], "🐟 漏网之鱼");

        let created: serde_json::Value = auth(
            client
                .post(format!("{admin_base}/api/admin/rules"))
                .json(&json!({
                    "name": "我的规则",
                    "description": "integration",
                    "source": parsed["source"].clone(),
                    "spec": spec.clone(),
                    "profile": profile.clone()
                })),
        )
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        let rule_id = created["id"].as_str().unwrap().to_string();
        assert!(rule_id.starts_with("dyn-"), "{rule_id}");
        assert_eq!(created["status"], "draft");
        assert_eq!(created["publicGroups"], json!([]));
        assert!(created["publicUrl"]
            .as_str()
            .unwrap()
            .ends_with(&format!("/__sg/rules/{rule_id}.ini")));

        let list: serde_json::Value = auth(
            client.get(format!("{admin_base}/api/admin/rules")),
        )
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        assert!(list["rules"]
            .as_array()
            .unwrap()
            .iter()
            .any(|rule| rule["id"] == rule_id && rule["status"] == "draft"));

        let published: serde_json::Value = auth(
            client
                .post(format!("{admin_base}/api/admin/rules/{rule_id}/publish"))
                .json(&json!({
                    "name": "我的发布规则",
                    "group": "我的分组",
                    "addToPublicConfig": true
                })),
        )
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        assert_eq!(published["status"], "published");
        assert_eq!(published["name"], "我的发布规则");
        assert_eq!(published["publicGroups"], json!(["我的分组"]));

        let public_config: serde_json::Value = client
            .get(format!("{public_base}/api/public/config"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let groups = public_config["remoteConfigs"].as_array().unwrap();
        let custom_group = groups
            .iter()
            .find(|group| group["label"] == "我的分组")
            .expect("custom public group");
        assert_eq!(custom_group["options"][0]["label"], "我的发布规则");
        assert_eq!(custom_group["options"][0]["dynamic"], true);
        assert_eq!(
            custom_group["options"][0]["value"],
            format!("/__sg/rules/{rule_id}.ini")
        );

        let route = format!("/__sg/rules/{rule_id}.ini");
        let res = client
            .get(format!("{public_base}{route}"))
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let etag = res
            .headers()
            .get("etag")
            .and_then(|value| value.to_str().ok())
            .unwrap()
            .to_string();
        let body = res.text().await.unwrap();
        assert!(body.contains("ruleset=🚀 节点选择,[]DOMAIN-SUFFIX,dyn-test.example"));
        assert!(body.contains("custom_proxy_group=🚀 节点选择"));
        let cached = client
            .get(format!("{public_base}{route}"))
            .header("if-none-match", etag)
            .send()
            .await
            .unwrap();
        assert_eq!(cached.status(), StatusCode::NOT_MODIFIED);

        let config = format!("https://rules.subgate.invalid{route}");
        let mut serializer = url::form_urlencoded::Serializer::new(String::new());
        serializer.append_pair("target", "clash");
        serializer.append_pair("url", "https://sub.example.com/sub");
        serializer.append_pair("config", &config);
        let query = serializer.finish();
        let res = client
            .get(format!("{public_base}/sub?{query}"))
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let body = res.text().await.unwrap();
        assert!(body.contains("🇩🇪 德国节点"), "{body}");
        assert!(body.contains("DOMAIN-SUFFIX,extra-test.example,DIRECT"), "{body}");
        let seen = seen_config.lock().unwrap().clone();
        assert_eq!(seen.len(), 1);
        assert!(seen[0].starts_with("http://127.0.0.1:"), "{}", seen[0]);
        assert!(seen[0].ends_with(&route), "{}", seen[0]);

        let mut updated_profile = profile.clone();
        updated_profile["extraRules"] = json!(["DOMAIN-SUFFIX,new-test.example,DIRECT"]);
        let updated: serde_json::Value = auth(
            client
                .put(format!("{admin_base}/api/admin/rules/{rule_id}"))
                .json(&json!({
                    "name": "我的发布规则",
                    "description": "updated",
                    "source": published["source"].clone(),
                    "spec": spec.clone(),
                    "profile": updated_profile.clone()
                })),
        )
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        assert_eq!(updated["status"], "published");
        assert_eq!(updated["publicGroups"], json!(["我的分组"]));

        let res = client
            .get(format!("{public_base}/sub?{query}"))
            .send()
            .await
            .unwrap();
        let body = res.text().await.unwrap();
        assert!(body.contains("DOMAIN-SUFFIX,new-test.example,DIRECT"), "{body}");
        assert!(
            !body.contains("DOMAIN-SUFFIX,extra-test.example,DIRECT"),
            "updated rule should not reuse stale cached response: {body}"
        );

        let inspection: serde_json::Value = auth(
            client
                .post(format!("{admin_base}/api/admin/rules/inspect"))
                .json(&json!({ "ruleId": rule_id })),
        )
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        assert_eq!(inspection["targetKind"], "internal");
        assert_eq!(inspection["ruleId"], rule_id);
        assert_eq!(inspection["routing"]["finalRole"], "proxy");
        let caps: Vec<&str> = inspection["capabilities"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["id"].as_str().unwrap())
            .collect();
        assert!(caps.contains(&"adblock"), "{caps:?}");
        assert!(caps.contains(&"china"), "{caps:?}");
        assert!(caps.contains(&"extraRules"), "{caps:?}");

        let external: serde_json::Value = auth(
            client
                .post(format!("{admin_base}/api/admin/rules/inspect"))
                .json(&json!({
                    "name": "外部规则",
                    "content": "DOMAIN-SUFFIX,doubleclick.net,REJECT\nDOMAIN-SUFFIX,openai.com,AI\nGEOIP,CN,DIRECT\nMATCH,Proxy\n"
                })),
        )
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        assert_eq!(external["targetKind"], "external");
        assert_eq!(external["routing"]["chinaMode"], "china_direct_proxy_split");
        assert!(external["capabilities"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["id"] == "adblock"));

        let mut settings: serde_json::Value = auth(
            client.get(format!("{admin_base}/api/admin/settings")),
        )
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        let mut dangling = settings.clone();
        dangling["remoteConfigs"] = json!([{
            "group": "test",
            "label": "bad",
            "url": "https://rules.subgate.invalid/__sg/rules/dyn-missing.ini",
            "dynamicRuleId": "dyn-missing"
        }]);
        let rejected = auth(
            client
                .put(format!("{admin_base}/api/admin/settings"))
                .json(&dangling),
        )
        .send()
        .await
        .unwrap();
        assert_eq!(rejected.status(), StatusCode::BAD_REQUEST);

        let removed: serde_json::Value = auth(
            client.delete(format!("{admin_base}/api/admin/rules/{rule_id}/public-config")),
        )
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        assert_eq!(removed["removed"], 1);
        let readded: serde_json::Value = auth(
            client
                .post(format!("{admin_base}/api/admin/rules/{rule_id}/public-config"))
                .json(&json!({ "group": "内置规则" })),
        )
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        assert_eq!(readded["publicGroups"], json!(["内置规则"]));

        let deleted: serde_json::Value = auth(
            client.delete(format!("{admin_base}/api/admin/rules/{rule_id}")),
        )
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        assert_eq!(deleted["ok"], true);
        assert_eq!(deleted["removedPublicEntries"], 1);
        let missing = auth(
            client.get(format!("{admin_base}/api/admin/rules/{rule_id}")),
        )
        .send()
        .await
        .unwrap();
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);
        let gone = client
            .get(format!("{public_base}{route}"))
            .send()
            .await
            .unwrap();
        assert_eq!(gone.status(), StatusCode::NOT_FOUND);

        settings = auth(
            client.get(format!("{admin_base}/api/admin/settings")),
        )
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        let remaining_rules = settings["dynamicRules"].as_array().unwrap();
        assert_eq!(remaining_rules.len(), 1);
        assert_eq!(remaining_rules[0]["id"], "subgate-default");
        assert!(!settings["remoteConfigs"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["dynamicRuleId"] == rule_id));
    }

    #[tokio::test]
    async fn network_proxy_settings_validate_persist_and_apply_immediately() {
        use std::time::Duration;
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let (state, _public_base, admin_base, client) = test_admin_state().await;
        let auth = |req: reqwest::RequestBuilder| req.bearer_auth("test-admin-secret");
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let proxy_addr = listener.local_addr().unwrap();
        let proxy_task = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut buf = Vec::new();
            let mut chunk = [0_u8; 512];
            loop {
                let read = stream.read(&mut chunk).await.unwrap();
                if read == 0 {
                    break;
                }
                buf.extend_from_slice(&chunk[..read]);
                if buf.windows(4).any(|window| window == b"\r\n\r\n") {
                    break;
                }
            }
            let request = String::from_utf8_lossy(&buf).to_string();
            stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 7\r\nConnection: close\r\n\r\nproxied")
                .await
                .unwrap();
            request
        });

        let mut settings: serde_json::Value = auth(
            client.get(format!("{admin_base}/api/admin/settings")),
        )
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        assert_eq!(settings["proxyMode"], "direct");

        settings["proxyMode"] = json!("proxy");
        settings["proxyUrl"] = json!("ftp://127.0.0.1:21");
        let rejected = auth(
            client.put(format!("{admin_base}/api/admin/settings")),
        )
        .json(&settings)
        .send()
        .await
        .unwrap();
        assert_eq!(rejected.status(), StatusCode::BAD_REQUEST);

        settings["proxyMode"] = json!("toggle");
        settings["proxyUrl"] = json!("");
        let rejected_mode = auth(
            client.put(format!("{admin_base}/api/admin/settings")),
        )
        .json(&settings)
        .send()
        .await
        .unwrap();
        assert_eq!(rejected_mode.status(), StatusCode::BAD_REQUEST);

        let target = url::Url::parse("http://proxy-target.test/").unwrap();
        assert!(state.outbound.check_resolved(&target).await.is_err());

        settings["proxyMode"] = json!("proxy");
        settings["proxyUrl"] = json!(format!("http://{proxy_addr}"));
        settings["proxyBypass"] = json!("example.com, .internal");
        let saved: serde_json::Value = auth(
            client.put(format!("{admin_base}/api/admin/settings")),
        )
        .json(&settings)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        assert_eq!(saved["proxyMode"], "proxy");
        assert_eq!(saved["proxyUrl"], format!("http://{proxy_addr}/"));
        assert_eq!(saved["proxyBypass"], "example.com, .internal");
        assert!(state.outbound.check_resolved(&target).await.is_ok());

        let http = state.http.current();
        let response = http
            .get("http://proxy-target.test/probe")
            .timeout(Duration::from_secs(5))
            .send()
            .await
            .unwrap();
        assert_eq!(response.text().await.unwrap(), "proxied");
        let request = proxy_task.await.unwrap();
        let first_line = request.lines().next().unwrap_or("");
        assert!(
            first_line.starts_with("GET http://proxy-target.test/probe"),
            "unexpected proxy request line: {first_line}"
        );

        // 系统代理模式允许留空地址，由环境变量决定出站代理
        settings["proxyMode"] = json!("system");
        settings["proxyUrl"] = json!("");
        let saved_system: serde_json::Value = auth(
            client.put(format!("{admin_base}/api/admin/settings")),
        )
        .json(&settings)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        assert_eq!(saved_system["proxyMode"], "system");
        assert_eq!(saved_system["proxyUrl"], "");

        settings["proxyUrl"] = json!("http://user:pw@127.0.0.1:7890");
        settings["proxyMode"] = json!("direct");
        let saved_disabled: serde_json::Value = auth(
            client.put(format!("{admin_base}/api/admin/settings")),
        )
        .json(&settings)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        assert_eq!(saved_disabled["proxyMode"], "direct");
        assert!(saved_disabled["proxyUrl"].as_str().unwrap().starts_with("http://user:"));
    }

    #[tokio::test]
    async fn proxy_check_validates_mode_and_settings() {
        let (_state, _public_base, admin_base, client) = test_admin_state().await;
        let auth = |req: reqwest::RequestBuilder| req.bearer_auth("test-admin-secret");
        for body in [
            json!({ "proxyMode": "toggle" }),
            json!({ "proxyMode": "proxy", "proxyUrl": "" }),
        ] {
            let response = auth(
                client.post(format!("{admin_base}/api/admin/network/proxy-check")),
            )
            .json(&body)
            .send()
            .await
            .unwrap();
            assert_eq!(response.status(), StatusCode::BAD_REQUEST, "body={body}");
        }
        let unauthorized = client
            .post(format!("{admin_base}/api/admin/network/proxy-check"))
            .json(&json!({ "proxyMode": "direct" }))
            .send()
            .await
            .unwrap();
        assert_eq!(unauthorized.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn brand_settings_persist_and_expose_in_auth_state() {
        let (state, public_base, admin_base, client) = test_admin_state().await;
        let auth = |req: reqwest::RequestBuilder| req.bearer_auth("test-admin-secret");
        let icon = "data:image/png;base64,AAAA";
        let mut settings: serde_json::Value = auth(
            client.get(format!("{admin_base}/api/admin/settings")),
        )
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        settings["brandName"] = json!("  My Panel  ");
        settings["brandIcon"] = json!(icon);
        let saved: serde_json::Value = auth(
            client.put(format!("{admin_base}/api/admin/settings")),
        )
        .json(&settings)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        assert_eq!(saved["brandName"], "My Panel");
        assert_eq!(saved["brandIcon"], icon);

        let me: serde_json::Value = client
            .get(format!("{admin_base}/api/admin/me"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(me["authenticated"], false);
        assert_eq!(me["brandName"], "My Panel");
        assert_eq!(me["brandIcon"], icon);

        let public_config: serde_json::Value = client
            .get(format!("{public_base}/api/public/config"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(public_config["brandName"], "My Panel");
        assert_eq!(public_config["brandIcon"], icon);

        let mut bad = saved;
        bad["brandIcon"] = json!("https://example.com/icon.png");
        let rejected = auth(client.put(format!("{admin_base}/api/admin/settings")))
            .json(&bad)
            .send()
            .await
            .unwrap();
        assert_eq!(rejected.status(), StatusCode::BAD_REQUEST);
        assert_eq!(state.get_settings().brand_name, "My Panel");
    }

    #[tokio::test]
    async fn admin_remote_config_crud_and_public_config_exposure() {
        let (state, public_base, admin_base, client) = test_admin_state().await;
        let auth = |req: reqwest::RequestBuilder| req.bearer_auth("test-admin-secret");

        let mut settings: serde_json::Value = auth(
            client.get(format!("{admin_base}/api/admin/settings")),
        )
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        assert_eq!(settings["remoteConfigs"].as_array().unwrap().len(), 1);
        assert_eq!(settings["remoteConfigs"][0]["tags"][0]["text"], "推荐");
        assert_eq!(settings["remoteConfigs"][0]["builtinId"], serde_json::Value::Null);
        assert_eq!(settings["remoteConfigs"][0]["dynamicRuleId"], "subgate-default");
        assert_eq!(settings["remoteConfigTagPalette"].as_array().unwrap().len(), 8);

        let public_config: serde_json::Value = client
            .get(format!("{public_base}/api/public/config"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let groups = public_config["remoteConfigs"].as_array().unwrap();
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0]["label"], "内置规则");
        assert!(
            groups[0]["options"][0]["value"]
                .as_str()
                .unwrap()
                .contains("/__sg/rules/subgate-default.ini")
        );
        assert_eq!(groups[0]["options"][0]["builtin"], false);
        assert_eq!(groups[0]["options"][0]["dynamic"], true);
        assert_eq!(groups[0]["options"][0]["tags"][0]["text"], "推荐");
        assert_eq!(groups[0]["options"][0]["tags"][0]["color"], "#2563eb");
        assert!(
            public_config["defaultRemoteConfig"]
                .as_str()
                .unwrap()
                .contains("/__sg/rules/subgate-default.ini")
        );

        settings["remoteConfigs"] = json!([
            {
                "group": " 自定义 ",
                "label": " 我的配置 ",
                "url": " https://example.com/custom.ini ",
                "tags": [{"text": " 推荐 ", "color": " #2F6BFF "}, {"text": "稳定", "color": "#16a34a"}]
            },
            {"group": "自定义", "label": "第二个", "url": "https://example.com/second.ini"}
        ]);
        settings["remoteConfigTagPalette"] = json!([" #2563eb ", "#ABC", "#2563eb"]);
        let saved: serde_json::Value = auth(
            client.put(format!("{admin_base}/api/admin/settings")),
        )
        .json(&settings)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        assert_eq!(saved["remoteConfigs"][0]["group"], "自定义");
        assert_eq!(saved["remoteConfigs"][0]["label"], "我的配置");
        assert_eq!(saved["remoteConfigs"][0]["url"], "https://example.com/custom.ini");
        assert_eq!(saved["remoteConfigs"][0]["tags"].as_array().unwrap().len(), 2);
        assert_eq!(saved["remoteConfigs"][0]["tags"][0]["text"], "推荐");
        assert_eq!(saved["remoteConfigs"][0]["tags"][0]["color"], "#2f6bff");
        assert_eq!(
            saved["remoteConfigTagPalette"],
            json!(["#2563eb", "#aabbcc"])
        );
        assert_eq!(state.get_settings().remote_configs.len(), 2);

        let public_after: serde_json::Value = client
            .get(format!("{public_base}/api/public/config"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let groups_after = public_after["remoteConfigs"].as_array().unwrap();
        assert_eq!(groups_after.len(), 1);
        assert_eq!(groups_after[0]["label"], "自定义");
        assert_eq!(groups_after[0]["options"].as_array().unwrap().len(), 2);
        assert_eq!(groups_after[0]["options"][0]["tags"][0]["text"], "推荐");
        assert_eq!(groups_after[0]["options"][0]["tags"][1]["color"], "#16a34a");
        assert_eq!(
            public_after["defaultRemoteConfig"],
            "https://example.com/custom.ini"
        );

        for bad in [
            json!([{"group": "x", "label": "y", "url": "ftp://example.com/a.ini"}]),
            json!([{"group": "", "label": "y", "url": "https://example.com/a.ini"}]),
            json!([{"group": "x", "label": "", "url": "https://example.com/a.ini"}]),
            json!([{"group": "x", "label": "y", "url": "https://example.com/a b.ini"}]),
        ] {
            let mut invalid = saved.clone();
            invalid["remoteConfigs"] = bad;
            let res = auth(client.put(format!("{admin_base}/api/admin/settings")))
                .json(&invalid)
                .send()
                .await
                .unwrap();
            assert_eq!(res.status(), StatusCode::BAD_REQUEST);
            assert_eq!(state.get_settings().remote_configs.len(), 2);
        }

        for bad_tag in [
            json!([{"group": "x", "label": "y", "url": "https://example.com/a.ini", "tags": [{"text": "推荐", "color": "red"}]}]),
            json!([{"group": "x", "label": "y", "url": "https://example.com/a.ini", "tags": [{"text": "", "color": "#2563eb"}]}]),
        ] {
            let mut invalid = saved.clone();
            invalid["remoteConfigs"] = bad_tag;
            let res = auth(client.put(format!("{admin_base}/api/admin/settings")))
                .json(&invalid)
                .send()
                .await
                .unwrap();
            assert_eq!(res.status(), StatusCode::BAD_REQUEST);
            assert_eq!(state.get_settings().remote_configs.len(), 2);
        }
        let mut bad_palette = saved.clone();
        bad_palette["remoteConfigTagPalette"] = json!(["not-a-color"]);
        let res = auth(client.put(format!("{admin_base}/api/admin/settings")))
            .json(&bad_palette)
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);
        assert_eq!(state.get_settings().remote_config_tag_palette.len(), 2);

        settings["remoteConfigs"] = json!([]);
        let cleared: serde_json::Value = auth(
            client.put(format!("{admin_base}/api/admin/settings")),
        )
        .json(&settings)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        assert!(cleared["remoteConfigs"].as_array().unwrap().is_empty());
        let public_empty: serde_json::Value = client
            .get(format!("{public_base}/api/public/config"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert!(public_empty["remoteConfigs"].as_array().unwrap().is_empty());
        assert_eq!(public_empty["defaultRemoteConfig"], "");
    }

    #[tokio::test]
    async fn admin_remote_config_default_flag_preserves_order_and_updates_public_default() {
        let (state, public_base, admin_base, client) = test_admin_state().await;
        let auth = |req: reqwest::RequestBuilder| req.bearer_auth("test-admin-secret");
        let mut settings: serde_json::Value = auth(
            client.get(format!("{admin_base}/api/admin/settings")),
        )
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        settings["remoteConfigs"] = json!([
            {"group": "分组 A", "label": "A1", "url": "https://example.com/a1.ini"},
            {"group": "分组 B", "label": "B1", "url": "https://example.com/b1.ini"},
            {"group": "分组 C", "label": "C1", "url": "https://example.com/c1.ini"},
            {"group": "分组 B", "label": "B2", "url": "https://example.com/b2.ini", "isDefault": true}
        ]);
        let saved: serde_json::Value = auth(
            client.put(format!("{admin_base}/api/admin/settings")),
        )
        .json(&settings)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        assert_eq!(saved["remoteConfigs"][0]["isDefault"], false);
        assert_eq!(saved["remoteConfigs"][3]["isDefault"], true);
        assert_eq!(saved["remoteConfigs"][1]["group"], "分组 B");
        assert_eq!(saved["remoteConfigs"][3]["group"], "分组 B");

        let public_config: serde_json::Value = client
            .get(format!("{public_base}/api/public/config"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let groups = public_config["remoteConfigs"].as_array().unwrap();
        let labels: Vec<&str> = groups
            .iter()
            .map(|group| group["label"].as_str().unwrap())
            .collect();
        assert_eq!(labels, vec!["分组 A", "分组 B", "分组 C"]);
        assert_eq!(
            groups[1]["options"][0]["value"],
            "https://example.com/b1.ini"
        );
        assert_eq!(
            groups[1]["options"][1]["value"],
            "https://example.com/b2.ini"
        );
        assert_eq!(
            public_config["defaultRemoteConfig"],
            "https://example.com/b2.ini"
        );

        settings["remoteConfigs"] = json!([
            {"group": "分组 A", "label": "A1", "url": "https://example.com/a1.ini"},
            {"group": "分组 B", "label": "B1", "url": "https://example.com/b1.ini"}
        ]);
        auth(client.put(format!("{admin_base}/api/admin/settings")))
            .json(&settings)
            .send()
            .await
            .unwrap();
        let public_fallback: serde_json::Value = client
            .get(format!("{public_base}/api/public/config"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(
            public_fallback["defaultRemoteConfig"],
            "https://example.com/a1.ini"
        );
        assert_eq!(state.get_settings().remote_configs.len(), 2);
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
        assert_eq!(catalog["engines"].as_array().unwrap().len(), 1);
        assert_eq!(catalog["engines"][0]["id"], "subconverter");
        assert!(catalog.get("adapterProtocol").is_none());
        assert!(catalog["warnings"].as_array().unwrap().iter().any(|w| w.as_str().unwrap().contains("docker-socket-proxy")));

        // Install managed docker subconverter instance.
        let install = auth(client.post(format!("{admin_base}/api/admin/converters")))
            .json(&json!({
                "name": "dock1",
                "engine": "subconverter",
                "driver": "docker",
                "image": "asdlokj1qpi23/subconverter:latest",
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
        let installed_backends: serde_json::Value = auth(client
            .get(format!("{admin_base}/api/admin/backends")))
            .send().await.unwrap().json().await.unwrap();
        let managed_backend = installed_backends["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["id"] == dock_backend_id)
            .expect("managed backend present");
        assert_eq!(managed_backend["name"], "dock1");
        assert_eq!(managed_backend["source"], "managed");
        let dock_url1 = installed["instance"]["url"].as_str().unwrap().to_string();
        assert!(dock_url1.starts_with("http://127.0.0."), "{dock_url1}");
        assert_eq!(mock_container_count(&docker_state), 1);
        assert_eq!(installed["instance"]["containerName"], "dock1");
        assert_eq!(mock_single_container_name(&docker_state), "dock1");
        assert_eq!(installed["instance"]["dockerConfig"]["network"], "DockerBridge");
        assert_eq!(installed["instance"]["dockerConfig"]["restartPolicy"], "on-failure");
        let body1 = mock_single_container_body(&docker_state);
        assert_eq!(body1["HostConfig"]["NetworkMode"], "DockerBridge");
        assert_eq!(
            body1["HostConfig"]["Binds"][0],
            "/srv/subgate/conf:/etc/subconverter:ro"
        );
        let port_key = format!("{conv_port}/tcp");
        assert!(body1["ExposedPorts"].get(&port_key).is_some(), "{body1}");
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
        assert_eq!(
            body1["NetworkingConfig"]["EndpointsConfig"]["DockerBridge"]["Aliases"],
            json!(["dock1"])
        );

        // Legacy generated container names are migrated to the user-defined name on startup.
        {
            let mut containers = docker_state.containers.lock().unwrap();
            containers.values_mut().next().unwrap().name = "subgate-dock1-1-1".into();
        }
        let mut legacy_record = state.db.get_converter(dock_id).unwrap().unwrap();
        legacy_record.container_name = "subgate-dock1-1-1".into();
        state.db.update_converter(&legacy_record).unwrap();
        crate::converters::migrate_managed_container_names(&state).await;
        assert_eq!(mock_single_container_name(&docker_state), "dock1");
        assert_eq!(
            state.db.get_converter(dock_id).unwrap().unwrap().container_name,
            "dock1"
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
        assert_eq!(mock_single_container_name(&docker_state), "dock1");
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
        assert!(res.text().await.unwrap().contains("dock1-sub"));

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
            assert!(body.contains("dock1-sub"), "unexpected body: {body}");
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
        assert!(res.text().await.unwrap().contains("dock1-sub"));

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
        assert!(res.text().await.unwrap().contains("dock1-sub"));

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
        assert!(res.text().await.unwrap().contains("dock1-sub"));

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
            .insert("asdlokj1qpi23/subconverter:latest".into(), "sha256:image01".into());
        let restarted: serde_json::Value = auth(client
            .post(format!("{admin_base}/api/admin/converters/{dock_id}/start")))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(restarted["instance"]["status"], "running", "{restarted}");
        assert_eq!(mock_container_count(&docker_state), 1);
        let body_stopped_re = mock_single_container_body(&docker_state);
        assert_eq!(body_stopped_re["HostConfig"]["DNS"][0], "9.9.9.9");
        assert_eq!(body_stopped_re["HostConfig"]["RestartPolicy"]["Name"], "unless-stopped");

        // Only subconverter is supported: adapter engine installs are rejected.
        let rejected_adapter = auth(client.post(format!("{admin_base}/api/admin/converters")))
            .json(&json!({
                "name": "adapt1",
                "engine": "adapter",
                "driver": "docker",
                "image": "mock/adapter:latest",
                "port": conv_port
            }))
            .send().await.unwrap();
        assert_eq!(rejected_adapter.status(), StatusCode::BAD_REQUEST);
        assert_eq!(mock_container_count(&docker_state), 1);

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
        assert!(res.text().await.unwrap().contains("dock1-sub"));

        // Async operation tasks expose status and incremental logs.
        let async_check = auth(client
            .post(format!("{admin_base}/api/admin/converters/{dock_id}/check-update?async=1")))
            .send().await.unwrap();
        assert_eq!(async_check.status(), StatusCode::ACCEPTED);
        let async_check_body: serde_json::Value = async_check.json().await.unwrap();
        let check_task_id = async_check_body["task"]["id"].as_u64().unwrap();
        let check_task = wait_converter_task(&client, &admin_base, check_task_id, &auth).await;
        assert_eq!(check_task["status"], "success", "{check_task}");
        assert_eq!(check_task["action"], "check-update");
        assert!(check_task["logs"].as_array().unwrap().len() >= 3, "{check_task}");
        let task_list: serde_json::Value = auth(client.get(format!("{admin_base}/api/admin/converters/tasks")))
            .send().await.unwrap().json().await.unwrap();
        assert!(task_list["tasks"].as_array().unwrap().iter().any(|t| t["id"] == check_task_id));

        // Uninstall removes containers and managed backends.
        let del_dock = auth(client.delete(format!("{admin_base}/api/admin/converters/{dock_id}")))
            .send().await.unwrap();
        assert!(del_dock.status().is_success());
        assert_eq!(mock_container_count(&docker_state), 0);
        let backends_final: serde_json::Value = auth(client.get(format!("{admin_base}/api/admin/backends")))
            .send().await.unwrap().json().await.unwrap();
        let items_final = backends_final["items"].as_array().unwrap();
        assert!(!items_final.iter().any(|item| item["id"] == dock_backend_id));

        // Async install and async uninstall complete as tracked tasks with logs.
        docker_state.local_images.lock().unwrap().clear();
        docker_state.image_refs.lock().unwrap().clear();
        let async_install = auth(client.post(format!("{admin_base}/api/admin/converters?async=1")))
            .json(&json!({
                "name": "dock2",
                "engine": "subconverter",
                "driver": "docker",
                "image": "asdlokj1qpi23/subconverter:latest",
                "port": conv_port,
                "dockerConfig": { "network": "bridge", "mounts": [], "ports": [], "dns": [], "extraHosts": [], "restartPolicy": "no" }
            }))
            .send().await.unwrap();
        assert_eq!(async_install.status(), StatusCode::ACCEPTED);
        let async_install_body: serde_json::Value = async_install.json().await.unwrap();
        let install_task_id = async_install_body["task"]["id"].as_u64().unwrap();
        let install_task = wait_converter_task(&client, &admin_base, install_task_id, &auth).await;
        assert_eq!(install_task["status"], "success", "{install_task}");
        assert_eq!(install_task["action"], "install");
        let install_logs = install_task["logs"].as_array().unwrap();
        assert!(
            install_logs.iter().any(|line| line["text"].as_str().unwrap_or("").contains("健康检查通过")),
            "{install_task}"
        );
        assert!(
            install_logs.iter().any(|line| line["text"].as_str().unwrap_or("").contains("镜像拉取完成")),
            "{install_task}"
        );
        let installed_async: serde_json::Value = auth(client.get(format!("{admin_base}/api/admin/converters")))
            .send().await.unwrap().json().await.unwrap();
        let dock2 = installed_async["items"].as_array().unwrap().iter()
            .find(|item| item["name"] == "dock2").expect("dock2 installed");
        assert_eq!(dock2["status"], "running");
        let dock2_id = dock2["id"].as_i64().unwrap();
        let async_delete = auth(client
            .delete(format!("{admin_base}/api/admin/converters/{dock2_id}?async=1")))
            .send().await.unwrap();
        assert_eq!(async_delete.status(), StatusCode::ACCEPTED);
        let async_delete_body: serde_json::Value = async_delete.json().await.unwrap();
        let delete_task_id = async_delete_body["task"]["id"].as_u64().unwrap();
        let delete_task = wait_converter_task(&client, &admin_base, delete_task_id, &auth).await;
        assert_eq!(delete_task["status"], "success", "{delete_task}");
        assert_eq!(delete_task["action"], "uninstall");
        assert_eq!(mock_container_count(&docker_state), 0);
        let after_async_delete: serde_json::Value = auth(client.get(format!("{admin_base}/api/admin/converters")))
            .send().await.unwrap().json().await.unwrap();
        assert!(!after_async_delete["items"].as_array().unwrap().iter().any(|item| item["name"] == "dock2"));
        let _ = std::fs::remove_dir_all(&state.config.converters_dir);
    }

    #[tokio::test]
    async fn bind_deployed_converter_reuses_runtime() {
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
        let saved = auth(client.put(format!("{admin_base}/api/admin/converters/settings")))
            .json(&json!({ "dockerApiUrl": docker_base, "dockerNetwork": "bridge" }))
            .send().await.unwrap();
        assert_eq!(saved.status(), StatusCode::OK);

        let install = auth(client.post(format!("{admin_base}/api/admin/converters")))
            .json(&json!({
                "name": "bind1",
                "engine": "subconverter",
                "driver": "docker",
                "image": "asdlokj1qpi23/subconverter:latest",
                "port": conv_port
            }))
            .send().await.unwrap();
        let install_status = install.status();
        let installed: serde_json::Value = install.json().await.unwrap();
        assert_eq!(install_status, StatusCode::OK, "install failed: {installed}");
        let conv_id = installed["instance"]["id"].as_i64().unwrap();
        let old_backend_id = installed["instance"]["backendId"].as_i64().unwrap();

        // Managed backend can be adjusted without resending URL/token.
        let edit_res = auth(client.patch(format!("{admin_base}/api/admin/backends/{old_backend_id}")))
            .json(&json!({
                "name": "bind1",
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
        assert_eq!(managed_edit["name"], "bind1");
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
        // Simulate a legacy/unbound instance: binding recreates the managed backend from converter runtime.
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
        assert_eq!(rebound["backend"]["name"], "bind1");
        assert_eq!(rebound["backend"]["weight"], 37);
        assert_eq!(rebound["backend"]["timeoutMs"], 8000);
        assert!(rebound["backend"]["url"].as_str().unwrap().starts_with("http://127.0.0."));
        let rebound_tags = rebound["backend"]["tags"].as_str().unwrap();
        assert!(rebound_tags.contains("managed") && rebound_tags.contains("subconverter") && rebound_tags.contains("高配"));
        assert_eq!(state.db.list_backends().unwrap().len(), backends_before_unlink);
        let res = client
            .get(format!("{public_base}/sub?target=clash&url=https%3A%2F%2Fexample.com%2Fsub&cb=boundrebind"))
            .send().await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        assert!(res.text().await.unwrap().contains("bind1-sub"));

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
    async fn process_converter_mode_is_removed_and_legacy_instances_can_be_uninstalled() {
        let (state, _public_base, admin_base, client) = test_admin_state().await;
        let auth = |req: reqwest::RequestBuilder| req.bearer_auth("test-admin-secret");

        let rejected = auth(client.post(format!("{admin_base}/api/admin/converters")))
            .json(&json!({
                "name": "proc1",
                "engine": "subconverter",
                "driver": "process",
                "port": 25500,
                "command": "bun",
                "args": ["{binary}"],
                "binaryUrl": "https://example.com/converter-linux-arm64"
            }))
            .send().await.unwrap();
        assert_eq!(rejected.status(), StatusCode::BAD_REQUEST);
        let rejected_body: serde_json::Value = rejected.json().await.unwrap();
        assert!(rejected_body["error"].as_str().unwrap().contains("仅支持 Docker"), "{rejected_body}");

        let mut legacy = crate::converters::ConverterRecord::new("proc-legacy", "subconverter", "process");
        legacy.status = "running".into();
        legacy.port = 25500;
        let legacy = state.db.insert_converter(&legacy).unwrap();
        let started = auth(client.post(format!("{admin_base}/api/admin/converters/{}/start", legacy.id)))
            .send().await.unwrap();
        assert_eq!(started.status(), StatusCode::BAD_REQUEST);
        let deleted = auth(client.delete(format!("{admin_base}/api/admin/converters/{}", legacy.id)))
            .send().await.unwrap();
        assert!(deleted.status().is_success());
        assert!(state.db.get_converter(legacy.id).unwrap().is_none());
    }

    #[tokio::test]
    async fn public_short_link_flow_admin_management_and_logs() {
        let upstream_router = Router::new()
            .route("/version", axum_get(|| async { "subconverter v0.9.0 mock" }))
            .route(
                "/sub",
                axum_get(
                    |axum::extract::Query(q): axum::extract::Query<
                        std::collections::HashMap<String, String>,
                    >| async move {
                        let target = q.get("target").map(String::as_str).unwrap_or("unknown");
                        Response::builder()
                            .status(StatusCode::OK)
                            .header("content-type", "text/plain; charset=utf-8")
                            .header(
                                "subscription-userinfo",
                                "upload=1; download=2; total=10; expire=1893456000",
                            )
                            .body(Body::from(format!(
                                "proxies:\n  - name: mock-node-{target}\n"
                            )))
                            .unwrap()
                    },
                ),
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
        cfg.admin_password = Some("shortlink-admin-secret".into());
        cfg.db_path = ":memory:".into();
        cfg.dev_frontend_url = None;
        cfg.default_settings.rate_limit_enabled = false;
        cfg.default_settings.sub_id_rate_limit_enabled = false;
        cfg.default_settings.short_link_enabled = true;
        cfg.default_settings.short_link_default_ttl_days = 90;
        cfg.default_settings.short_link_sliding_renewal = true;
        cfg.default_settings.short_link_create_per_minute = 10;
        let state = AppState::new(cfg).unwrap();
        seed_unmasked_admin(&state);
        seed_test_backend(&state, "shortlink backend", &format!("http://{up_addr}"), "");
        let (public_base, admin_base) = spawn_dual(state.clone()).await;
        let client = Client::new();
        let auth = |req: reqwest::RequestBuilder| req.bearer_auth("shortlink-admin-secret");
        let day = 86_400_000_i64;

        // Admin APIs reject anonymous access.
        assert_eq!(
            client
                .get(format!("{admin_base}/api/admin/short-links"))
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::UNAUTHORIZED
        );

        // Public creation validates targets and returns a本站 /d path.
        let target = "/sub?target=clash&url=https%3A%2F%2Fexample.com%2Fsub%3Ftoken%3Dshortlinktoken1234&emoji=true";
        for bad in ["/admin?x=1", "https://evil.example/admin?x=1", "/sub?target=clash"] {
            let res = client
                .post(format!("{public_base}/api/public/short-links"))
                .json(&json!({ "targetPath": bad }))
                .send()
                .await
                .unwrap();
            assert_eq!(res.status(), StatusCode::BAD_REQUEST, "bad target {bad}");
        }
        let created_res = client
            .post(format!("{public_base}/api/public/short-links"))
            .json(&json!({ "targetPath": target }))
            .send()
            .await
            .unwrap();
        assert_eq!(created_res.status(), StatusCode::CREATED);
        let created: serde_json::Value = created_res.json().await.unwrap();
        let code = created["code"].as_str().unwrap().to_string();
        assert_eq!(code.len(), 8);
        assert_eq!(created["path"], format!("/d/{code}"));
        assert_eq!(created["ttlDays"], 90);
        assert_eq!(created["reused"], false);
        let created_at = now_ms();
        let created_expiry = created["expiresAt"].as_i64().unwrap();
        assert!(created_expiry > created_at + 89 * day);
        assert!(created_expiry <= created_at + 91 * day);

        // Repeating the same conversion reuses the active link instead of creating a duplicate.
        let reused_res = client
            .post(format!("{public_base}/api/public/short-links"))
            .json(&json!({ "targetPath": target }))
            .send()
            .await
            .unwrap();
        assert_eq!(reused_res.status(), StatusCode::OK);
        let reused: serde_json::Value = reused_res.json().await.unwrap();
        assert_eq!(reused["code"], code);
        assert_eq!(reused["path"], format!("/d/{code}"));
        assert_eq!(reused["reused"], true);
        assert_eq!(reused["ttlDays"], 90);
        assert_eq!(reused["expiresAt"], created["expiresAt"]);

        // /d/<code> reuses the conversion pipeline and produces one detailed log row.
        let short_res = client
            .get(format!("{public_base}/d/{code}"))
            .send()
            .await
            .unwrap();
        assert_eq!(short_res.status(), StatusCode::OK);
        assert_eq!(short_res.headers().get("x-subgate-action").unwrap(), "allow");
        let short_body = short_res.text().await.unwrap();
        assert!(short_body.contains("mock-node-clash"), "{short_body}");
        let logs = state
            .db
            .query_logs(&crate::db::LogQueryFilter {
                q: Some(code.clone()),
                page: 1,
                page_size: 20,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(logs.total, 1);
        let log = &logs.items[0];
        assert_eq!(log.path, format!("/d/{code}"));
        assert_eq!(log.short_code.as_deref(), Some(code.as_str()));
        assert_eq!(log.target, "clash");
        assert!(log.resolved_url.as_deref().unwrap().contains("/sub?target=clash"));
        assert!(log.request_url.ends_with(&format!("/d/{code}")));
        assert!(log.sub_ids.iter().any(|id| id == "shortlinktoken1234"));
        assert_eq!(log.response_kind.as_deref(), Some("subscription"));

        // Admin list and log detail expose the short code and resolved link.
        let list: serde_json::Value = auth(
            client.get(format!("{admin_base}/api/admin/short-links?page=1&pageSize=20")),
        )
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        assert_eq!(list["total"], 1);
        assert_eq!(list["items"][0]["code"], code);
        assert_eq!(list["items"][0]["targetPath"], target);
        assert_eq!(list["items"][0]["accessCount"], 1);
        let link_id = list["items"][0]["id"].as_i64().unwrap();
        let detail: serde_json::Value = auth(
            client.get(format!("{admin_base}/api/admin/logs/{}", log.id)),
        )
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        assert_eq!(detail["shortCode"], code);
        assert!(detail["resolvedUrl"]
            .as_str()
            .unwrap()
            .contains("/sub?target=clash"));
        // Remaining one day -> a valid hit renews expiry to ~90 days from now.
        let renewal_now = now_ms();
        state
            .db
            .insert_short_link(
                "near2345",
                "/sub?target=clash&url=https%3A%2F%2Fexample.com%2Fsub",
                "near expiry",
                90,
                renewal_now + day,
                renewal_now,
            )
            .unwrap();
        let renewed_res = client
            .get(format!("{public_base}/d/near2345"))
            .send()
            .await
            .unwrap();
        assert_eq!(renewed_res.status(), StatusCode::OK);
        let renewed_row = state.db.get_short_link_by_code("near2345").unwrap().unwrap();
        assert!(renewed_row.expires_at >= renewal_now + 89 * day);
        assert_eq!(renewed_row.access_count, 1);

        // Settings expose and validate short link fields.
        let mut settings: serde_json::Value = auth(
            client.get(format!("{admin_base}/api/admin/settings")),
        )
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        assert_eq!(settings["shortLinkEnabled"], true);
        assert_eq!(settings["shortLinkDefaultTtlDays"], 90);
        assert_eq!(settings["shortLinkSlidingRenewal"], true);
        assert_eq!(settings["shortLinkPublicBaseUrl"], "");
        assert_eq!(settings["shortLinkCreatePerMinute"], 10);
        settings["shortLinkPublicBaseUrl"] = json!("https://sub.example.com/");
        settings["shortLinkDefaultTtlDays"] = json!(45);
        settings["shortLinkCreatePerMinute"] = json!(20);
        let saved: serde_json::Value = auth(
            client.put(format!("{admin_base}/api/admin/settings")),
        )
        .json(&settings)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        assert_eq!(saved["shortLinkPublicBaseUrl"], "https://sub.example.com");
        assert_eq!(saved["shortLinkDefaultTtlDays"], 45);
        assert_eq!(saved["shortLinkCreatePerMinute"], 20);
        let mut bad_settings = saved.clone();
        bad_settings["shortLinkPublicBaseUrl"] = json!("https://sub.example.com/path");
        let bad_res = auth(
            client.put(format!("{admin_base}/api/admin/settings")),
        )
        .json(&bad_settings)
        .send()
        .await
        .unwrap();
        assert_eq!(bad_res.status(), StatusCode::BAD_REQUEST);

        // Admin update/disable/renew/delete lifecycle.
        let disabled: serde_json::Value = auth(
            client.patch(format!("{admin_base}/api/admin/short-links/{link_id}")),
        )
        .json(&json!({ "note": "updated note", "enabled": false }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        assert_eq!(disabled["enabled"], false);
        assert_eq!(disabled["note"], "updated note");
        assert_eq!(
            client
                .get(format!("{public_base}/d/{code}"))
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::NOT_FOUND
        );
        // A disabled short link is not reused: a fresh code is issued for the same target.
        let disabled_replacement_res = client
            .post(format!("{public_base}/api/public/short-links"))
            .json(&json!({ "targetPath": target }))
            .send()
            .await
            .unwrap();
        assert_eq!(disabled_replacement_res.status(), StatusCode::CREATED);
        let disabled_replacement: serde_json::Value =
            disabled_replacement_res.json().await.unwrap();
        assert_eq!(disabled_replacement["reused"], false);
        assert_ne!(disabled_replacement["code"], code);
        let reenabled: serde_json::Value = auth(
            client.patch(format!("{admin_base}/api/admin/short-links/{link_id}")),
        )
        .json(&json!({ "enabled": true, "ttlDays": 7 }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        assert_eq!(reenabled["enabled"], true);
        assert_eq!(reenabled["ttlDays"], 7);
        let reenabled_expiry = reenabled["expiresAt"].as_i64().unwrap();
        assert!(reenabled_expiry > now_ms() + 6 * day);

        // Duplicate custom code conflict.
        let duplicate = auth(
            client.post(format!("{admin_base}/api/admin/short-links")),
        )
        .json(&json!({
            "targetPath": "/sub?target=clash&url=https%3A%2F%2Fexample.com%2Fsub",
            "code": code
        }))
        .send()
        .await
        .unwrap();
        assert_eq!(duplicate.status(), StatusCode::CONFLICT);

        // Expired links are skipped and replaced with a fresh active code.
        let expired_target = "/sub?target=clash&url=https%3A%2F%2Fexample.com%2Fexpired";
        let expired_now = now_ms();
        state
            .db
            .insert_short_link(
                "expired2",
                expired_target,
                "",
                30,
                expired_now - 1,
                expired_now - 30 * day,
            )
            .unwrap();
        let expired_res = client
            .post(format!("{public_base}/api/public/short-links"))
            .json(&json!({ "targetPath": expired_target }))
            .send()
            .await
            .unwrap();
        assert_eq!(expired_res.status(), StatusCode::CREATED);
        let expired_created: serde_json::Value = expired_res.json().await.unwrap();
        assert_eq!(expired_created["reused"], false);
        assert_ne!(expired_created["code"], "expired2");

        // Creation rate limit and global switch.
        let mut live = state.get_settings().as_ref().clone();
        live.short_link_create_per_minute = 1;
        live.short_link_public_base_url = String::new();
        state.set_settings(live.clone());
        let limited = client
            .post(format!("{public_base}/api/public/short-links"))
            .json(&json!({ "targetPath": target }))
            .send()
            .await
            .unwrap();
        assert_eq!(limited.status(), StatusCode::TOO_MANY_REQUESTS);
        live.short_link_enabled = false;
        state.set_settings(live.clone());
        assert_eq!(
            client
                .get(format!("{public_base}/d/{code}"))
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::NOT_FOUND
        );
        let disabled_create = client
            .post(format!("{public_base}/api/public/short-links"))
            .json(&json!({ "targetPath": target }))
            .send()
            .await
            .unwrap();
        assert_eq!(disabled_create.status(), StatusCode::NOT_FOUND);
        live.short_link_enabled = true;
        state.set_settings(live);

        let deleted = auth(
            client.delete(format!("{admin_base}/api/admin/short-links/{link_id}")),
        )
        .send()
        .await
        .unwrap();
        assert_eq!(deleted.status(), StatusCode::OK);
        assert_eq!(
            client
                .get(format!("{public_base}/d/{code}"))
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::NOT_FOUND
        );
        // Logs retain the short code and resolved URL even after deletion.
        let retained = state
            .db
            .query_logs(&crate::db::LogQueryFilter {
                q: Some(code.clone()),
                page: 1,
                page_size: 20,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(retained.total, 1);
        assert_eq!(retained.items[0].short_code.as_deref(), Some(code.as_str()));
    }

    #[tokio::test]
    async fn aggregation_source_profile_and_public_link_flow() {
        use axum::response::IntoResponse;

        let (state, public_base, admin_base, client) = test_admin_state().await;
        let auth = |req: reqwest::RequestBuilder| req.bearer_auth("test-admin-secret");
        let body_text = format!(
            "proxies:\n  - {{name: '香港 01', type: ss, server: hk.example.com, port: 8388, cipher: aes-128-gcm, pass{}: secret}}\n  - {{name: '日本 东京', type: ss, server: jp.example.com, port: 8388, cipher: aes-128-gcm, pass{}: secret2}}\n  - {{name: '剩余流量：100GB', type: ss, server: info.example.com, port: 1, cipher: aes-128-gcm, pass{}: x}}\n",
            "word", "word", "word"
        );
        let upstream_router = Router::new().route(
            "/sub",
            axum_get(move || {
                let body = body_text.clone();
                async move {
                    Response::builder()
                        .status(StatusCode::OK)
                        .header("content-type", "text/yaml; charset=utf-8")
                        .header(
                            "subscription-userinfo",
                            "upload=100; download=200; total=1000; expire=1798761600",
                        )
                        .body(Body::from(body))
                        .unwrap()
                        .into_response()
                }
            }),
        );
        let upstream_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let upstream_addr = upstream_listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(upstream_listener, upstream_router).await.unwrap();
        });

        // Unauthenticated admin API must be rejected.
        let unauth = client
            .get(format!("{admin_base}/api/admin/aggregation/sources"))
            .send()
            .await
            .unwrap();
        assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);

        let created_source: serde_json::Value = auth(
            client.post(format!("{admin_base}/api/admin/aggregation/sources")),
        )
        .json(&json!({
            "name": "E2E 机场",
            "url": format!("http://{upstream_addr}/sub?token=source-secret"),
            "note": "测试订阅源"
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        let source_id = created_source["id"].as_i64().unwrap();
        assert_eq!(created_source["lastStatus"], "ok", "{created_source}");
        assert_eq!(created_source["nodeCount"], 3);
        assert_eq!(created_source["total"], 1000);
        assert_eq!(created_source["download"], 200);
        assert_eq!(created_source["refreshIntervalMinutes"], 0);

        // 订阅源列表返回默认刷新间隔；每源可单独设置分钟间隔并校验下限。
        let listed_sources: serde_json::Value = auth(
            client.get(format!("{admin_base}/api/admin/aggregation/sources")),
        )
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        assert_eq!(listed_sources["defaultRefreshIntervalMinutes"], 360);
        assert_eq!(listed_sources["items"][0]["refreshIntervalMinutes"], 0);
        let updated_source: serde_json::Value = auth(
            client.patch(format!("{admin_base}/api/admin/aggregation/sources/{source_id}")),
        )
        .json(&json!({ "refreshIntervalMinutes": 1 }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        assert_eq!(updated_source["refreshIntervalMinutes"], 1);
        let bad_interval = auth(
            client.patch(format!("{admin_base}/api/admin/aggregation/sources/{source_id}")),
        )
        .json(&json!({ "refreshIntervalMinutes": -1 }))
        .send()
        .await
        .unwrap();
        assert_eq!(bad_interval.status(), StatusCode::BAD_REQUEST);

        // 全局默认刷新间隔可在设置中修改并即时反映到订阅源列表。
        let mut settings: serde_json::Value = auth(
            client.get(format!("{admin_base}/api/admin/settings")),
        )
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        assert_eq!(settings["aggDefaultRefreshMinutes"], 360);
        settings["aggDefaultRefreshMinutes"] = json!(90);
        let saved_settings: serde_json::Value = auth(
            client.put(format!("{admin_base}/api/admin/settings")),
        )
        .json(&settings)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        assert_eq!(saved_settings["aggDefaultRefreshMinutes"], 90);
        let listed_after: serde_json::Value = auth(
            client.get(format!("{admin_base}/api/admin/aggregation/sources")),
        )
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        assert_eq!(listed_after["defaultRefreshIntervalMinutes"], 90);
        settings["aggDefaultRefreshMinutes"] = json!(0);
        let clamped_settings: serde_json::Value = auth(
            client.put(format!("{admin_base}/api/admin/settings")),
        )
        .json(&settings)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        assert_eq!(clamped_settings["aggDefaultRefreshMinutes"], 1);

        let created_profile: serde_json::Value = auth(
            client.post(format!("{admin_base}/api/admin/aggregation/profiles")),
        )
        .json(&json!({
            "name": "E2E 分组",
            "description": "端到端聚合测试",
            "sourceIds": [source_id],
            "regionGroups": true
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        let profile_id = created_profile["id"].as_i64().unwrap();
        let token = created_profile["token"].as_str().unwrap().to_string();
        assert_eq!(created_profile["nodeCount"], 2);
        assert_eq!(created_profile["link"], format!("/agg/{token}"));

        let agg = client
            .get(format!("{public_base}/agg/{token}"))
            .send()
            .await
            .unwrap();
        assert_eq!(agg.status(), StatusCode::OK);
        assert_eq!(
            agg.headers().get("content-type").unwrap().to_str().unwrap(),
            "text/yaml; charset=utf-8"
        );
        assert_eq!(
            agg.headers()
                .get("subscription-userinfo")
                .unwrap()
                .to_str()
                .unwrap(),
            "upload=100; download=200; total=1000; expire=1798761600"
        );
        assert!(agg.headers().get("profile-update-interval").is_some());
        let yaml = agg.text().await.unwrap();
        assert!(yaml.contains("proxies:"), "{yaml}");
        assert!(yaml.contains("香港 01"), "{yaml}");
        assert!(yaml.contains("日本 东京"), "{yaml}");
        assert!(yaml.contains("🇭🇰 香港"), "{yaml}");
        assert!(yaml.contains("🇯🇵 日本"), "{yaml}");
        assert!(!yaml.contains("剩余流量"), "{yaml}");
        assert!(!yaml.contains("/sub?token=source-secret"), "{yaml}");

        // Source nodes endpoint must return node details without leaking credentials.
        let source_nodes_resp = auth(
            client.get(format!("{admin_base}/api/admin/aggregation/sources/{source_id}/nodes")),
        )
        .send()
        .await
        .unwrap();
        assert_eq!(source_nodes_resp.status(), StatusCode::OK);
        let source_nodes_text = source_nodes_resp.text().await.unwrap();
        assert!(!source_nodes_text.contains("secret2"), "{source_nodes_text}");
        let source_nodes: serde_json::Value = serde_json::from_str(&source_nodes_text).unwrap();
        assert_eq!(source_nodes["total"], 3);
        assert_eq!(source_nodes["infoCount"], 1);
        assert_eq!(source_nodes["supportedCount"], 3);

        // Profile preview endpoint supports prefix/dedup/sort options.
        let preview_resp: serde_json::Value = auth(
            client.post(format!("{admin_base}/api/admin/aggregation/profiles/preview")),
        )
        .json(&json!({
            "sourceIds": [source_id],
            "regionGroups": true,
            "prefixSourceName": true,
            "dedupNodes": true,
            "nodeSort": "name"
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        assert_eq!(preview_resp["total"], 2);
        assert_eq!(preview_resp["totalRaw"], 3);
        assert_eq!(preview_resp["filteredOutCount"], 1);
        assert!(preview_resp["nodes"][0]["name"].as_str().unwrap().starts_with("[E2E 机场] "));

        // Profile nodes endpoint returns final filtered output.
        let profile_nodes: serde_json::Value = auth(
            client.get(format!("{admin_base}/api/admin/aggregation/profiles/{profile_id}/nodes")),
        )
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        assert_eq!(profile_nodes["total"], 2);
        assert_eq!(profile_nodes["nodes"][0]["sourceName"], "E2E 机场");

        // Subset concurrent refresh endpoint.
        let subset_refresh: serde_json::Value = auth(
            client.post(format!("{admin_base}/api/admin/aggregation/sources/refresh")),
        )
        .json(&json!({ "sourceIds": [source_id] }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        assert_eq!(subset_refresh["refreshed"], 1);
        assert_eq!(subset_refresh["failed"], 0);

        // Multi-format public outputs (uri & base64).
        let uri_resp = client
            .get(format!("{public_base}/agg/{token}?format=uri"))
            .send()
            .await
            .unwrap();
        assert_eq!(uri_resp.status(), StatusCode::OK);
        assert_eq!(
            uri_resp.headers().get("content-type").unwrap().to_str().unwrap(),
            "text/plain; charset=utf-8"
        );
        let uri_body = uri_resp.text().await.unwrap();
        assert!(uri_body.starts_with("ss://"), "{uri_body}");
        assert_eq!(uri_body.lines().count(), 2);

        let b64_resp = client
            .get(format!("{public_base}/agg/{token}?format=base64"))
            .send()
            .await
            .unwrap();
        assert_eq!(b64_resp.status(), StatusCode::OK);
        assert_eq!(
            b64_resp.headers().get("content-type").unwrap().to_str().unwrap(),
            "text/plain; charset=utf-8"
        );
        assert_eq!(
            b64_resp.headers().get("vary").unwrap().to_str().unwrap(),
            "User-Agent"
        );
        let b64_body = b64_resp.text().await.unwrap();
        assert!(!b64_body.contains("ss://"), "{b64_body}");
        assert!(!b64_body.is_empty());

        // Auto-detect client via User-Agent & explicit target=singbox override.
        let ua_sb = client
            .get(format!("{public_base}/agg/{token}"))
            .header("user-agent", "sing-box/1.11.0")
            .send()
            .await
            .unwrap();
        assert_eq!(ua_sb.status(), StatusCode::OK);
        assert_eq!(
            ua_sb.headers().get("content-type").unwrap().to_str().unwrap(),
            "application/json; charset=utf-8"
        );
        let ua_sb_json: serde_json::Value = ua_sb.json().await.unwrap();
        assert!(ua_sb_json["outbounds"].is_array());

        let ua_sr = client
            .get(format!("{public_base}/agg/{token}"))
            .header("user-agent", "Shadowrocket/2100 CFNetwork")
            .send()
            .await
            .unwrap();
        assert_eq!(ua_sr.status(), StatusCode::OK);
        assert_eq!(
            ua_sr.headers().get("content-type").unwrap().to_str().unwrap(),
            "text/plain; charset=utf-8"
        );

        let target_sb = client
            .get(format!("{public_base}/agg/{token}?target=singbox"))
            .header("user-agent", "Shadowrocket/2100")
            .send()
            .await
            .unwrap();
        assert_eq!(target_sb.status(), StatusCode::OK);
        assert_eq!(
            target_sb.headers().get("content-type").unwrap().to_str().unwrap(),
            "application/json; charset=utf-8"
        );

        // Reset token invalidates the old link.
        let reset: serde_json::Value = auth(
            client.post(format!("{admin_base}/api/admin/aggregation/profiles/{profile_id}/reset-token")),
        )
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        let new_token = reset["token"].as_str().unwrap().to_string();
        assert_ne!(new_token, token);
        assert_eq!(
            client
                .get(format!("{public_base}/agg/{token}"))
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            client
                .get(format!("{public_base}/agg/{new_token}"))
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::OK
        );

        // Save default rule URL on profile and verify response exposes it.
        let patched_profile: serde_json::Value = auth(
            client.patch(format!("{admin_base}/api/admin/aggregation/profiles/{profile_id}")),
        )
        .json(&json!({ "ruleConfigUrl": "https://example.com/custom-rule.ini" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        assert_eq!(
            patched_profile["ruleConfigUrl"],
            "https://example.com/custom-rule.ini"
        );

        // Clear default rule URL before verifying direct /d short-link aggregation.
        let cleared_rule: serde_json::Value = auth(
            client.patch(format!("{admin_base}/api/admin/aggregation/profiles/{profile_id}")),
        )
        .json(&json!({ "ruleConfigUrl": "" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        assert_eq!(cleared_rule["ruleConfigUrl"], "");

        // Create an admin short link targeting /agg/<new_token> directly and fetch via /d/<code>.
        let agg_short_resp = auth(client.post(format!("{admin_base}/api/admin/short-links")))
            .json(&json!({
                "targetPath": format!("/agg/{new_token}"),
                "note": "E2E 短链"
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(agg_short_resp.status(), StatusCode::CREATED);
        let agg_short: serde_json::Value = agg_short_resp.json().await.unwrap();
        let agg_short_code = agg_short["code"].as_str().unwrap().to_string();
        let via_short = client
            .get(format!("{public_base}/d/{agg_short_code}"))
            .header("user-agent", "sing-box/1.11.0")
            .send()
            .await
            .unwrap();
        assert_eq!(via_short.status(), StatusCode::OK);
        assert_eq!(
            via_short.headers().get("content-type").unwrap().to_str().unwrap(),
            "application/json; charset=utf-8"
        );

        // Stats endpoint reports issued links (1 direct + 1 active short link) and usage totals.
        let stats_resp: serde_json::Value = auth(
            client.get(format!("{admin_base}/api/admin/aggregation/profiles/{profile_id}/stats")),
        )
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        assert_eq!(stats_resp["issuedLinkCount"], 2);
        assert_eq!(stats_resp["activeShortLinkCount"], 1);
        assert_eq!(stats_resp["totalShortLinkCount"], 1);
        assert!(stats_resp["totalAccessCount"].as_i64().unwrap() >= 2);
        assert!(stats_resp["uniqueIpsTotal"].as_i64().unwrap() >= 1);
        assert_eq!(stats_resp["shortLinks"][0]["code"], agg_short_code);

        // Logs endpoint records exact access entries including short-link pull.
        let logs_resp: serde_json::Value = auth(
            client.get(format!("{admin_base}/api/admin/aggregation/profiles/{profile_id}/logs?via=short_link")),
        )
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        assert_eq!(logs_resp["total"], 1);
        assert_eq!(logs_resp["items"][0]["via"], "short_link");
        assert_eq!(logs_resp["items"][0]["shortCode"], agg_short_code);
        assert_eq!(logs_resp["items"][0]["format"], "singbox");
        assert!(logs_resp["items"][0]["ts"].as_i64().unwrap() > 0);

        let cleared: serde_json::Value = auth(
            client.delete(format!("{admin_base}/api/admin/aggregation/profiles/{profile_id}/logs")),
        )
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        assert_eq!(cleared["ok"], true);
        let logs_after: serde_json::Value = auth(
            client.get(format!("{admin_base}/api/admin/aggregation/profiles/{profile_id}/logs")),
        )
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        assert_eq!(logs_after["total"], 0);

        // Saving a site-local /__sg/rules/... rule URL must succeed.
        let local_rule_patch: serde_json::Value = auth(
            client.patch(format!("{admin_base}/api/admin/aggregation/profiles/{profile_id}")),
        )
        .json(&json!({ "ruleConfigUrl": "/__sg/rules/subgate-default.ini" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        assert_eq!(
            local_rule_patch["ruleConfigUrl"],
            "/__sg/rules/subgate-default.ini"
        );

        // Passing ?raw=1 bypasses the saved rule and returns direct aggregation.
        assert_eq!(
            client
                .get(format!("{public_base}/agg/{new_token}?raw=1"))
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::OK
        );
        // Resetting profile token disables existing short links so dead links stop counting as active.
        let reset_again: serde_json::Value = auth(
            client.post(format!("{admin_base}/api/admin/aggregation/profiles/{profile_id}/reset-token")),
        )
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        let new_token = reset_again["token"].as_str().unwrap().to_string();
        let stats_after_reset: serde_json::Value = auth(
            client.get(format!("{admin_base}/api/admin/aggregation/profiles/{profile_id}/stats")),
        )
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        assert_eq!(stats_after_reset["activeShortLinkCount"], 0);
        assert_eq!(stats_after_reset["totalShortLinkCount"], 1);
        assert_eq!(stats_after_reset["issuedLinkCount"], 1);

        // Bulk short-link revocation removes all issued short links for the profile.
        let revoked_all: serde_json::Value = auth(
            client.delete(format!("{admin_base}/api/admin/aggregation/profiles/{profile_id}/short-links")),
        )
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        assert_eq!(revoked_all["ok"], true);
        assert_eq!(revoked_all["deleted"], 1);
        let stats_after_revoke: serde_json::Value = auth(
            client.get(format!("{admin_base}/api/admin/aggregation/profiles/{profile_id}/stats")),
        )
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        assert_eq!(stats_after_revoke["totalShortLinkCount"], 0);

        // Closing the public aggregation service makes every existing /agg link
        // return 404 (including OPTIONS); re-enabling restores access.
        let mut live_settings: serde_json::Value = auth(
            client.get(format!("{admin_base}/api/admin/settings")),
        )
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        live_settings["publicAggregationEnabled"] = json!(false);
        assert_eq!(
            auth(client.put(format!("{admin_base}/api/admin/settings")))
                .json(&live_settings)
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::OK
        );
        assert_eq!(
            client
                .get(format!("{public_base}/agg/{new_token}"))
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            client
                .request(reqwest::Method::OPTIONS, format!("{public_base}/agg/{new_token}"))
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::NOT_FOUND
        );
        live_settings["publicAggregationEnabled"] = json!(true);
        assert_eq!(
            auth(client.put(format!("{admin_base}/api/admin/settings")))
                .json(&live_settings)
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::OK
        );
        assert_eq!(
            client
                .get(format!("{public_base}/agg/{new_token}?raw=1"))
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::OK
        );

        // Disabling the profile hides the link.
        let disabled: serde_json::Value = auth(
            client.patch(format!("{admin_base}/api/admin/aggregation/profiles/{profile_id}")),
        )
        .json(&json!({ "enabled": false }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        assert_eq!(disabled["enabled"], false);
        assert_eq!(
            client
                .get(format!("{public_base}/agg/{new_token}"))
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::NOT_FOUND
        );

        // Deleting the source cleans profile references; deleting profile succeeds.
        assert_eq!(
            auth(client.delete(format!("{admin_base}/api/admin/aggregation/sources/{source_id}")))
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::OK
        );
        let profiles: serde_json::Value = auth(
            client.get(format!("{admin_base}/api/admin/aggregation/profiles")),
        )
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        assert_eq!(profiles["items"][0]["sourceIds"].as_array().unwrap().len(), 0);
        assert_eq!(profiles["items"][0]["nodeCount"], 0);
        assert_eq!(
            auth(client.delete(format!("{admin_base}/api/admin/aggregation/profiles/{profile_id}")))
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::OK
        );
        let _ = state;
    }

    #[tokio::test]
    async fn agg_profile_backend_rule_conversion_ignores_bogus_public_base_url() {
        use axum::extract::Query;
        use std::sync::{Arc, Mutex};

        let (state, public_base, admin_base, client) = test_admin_state().await;
        let auth = |req: reqwest::RequestBuilder| req.bearer_auth("test-admin-secret");

        // Configure a bogus display-only publicBaseUrl; backend conversion must never use it.
        let mut settings = (*state.get_settings()).clone();
        settings.public_base_url = "https://bogus-display-only.invalid".into();
        settings.builtin_fetch_mode = "self_hosted".into();
        state.set_settings(settings);

        let body_text = format!(
            "proxies:\n  - {{name: '香港 01', type: ss, server: hk.example.com, port: 8388, cipher: aes-128-gcm, pass{}: secret}}\n",
            "word"
        );
        let source_router = Router::new().route(
            "/sub",
            axum_get(move || {
                let body = body_text.clone();
                async move {
                    Response::builder()
                        .status(StatusCode::OK)
                        .header("content-type", "text/yaml; charset=utf-8")
                        .header(
                            "subscription-userinfo",
                            "upload=10; download=20; total=100; expire=1798761600",
                        )
                        .body(Body::from(body))
                        .unwrap()
                }
            }),
        );
        let source_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let source_addr = source_listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(source_listener, source_router).await.unwrap();
        });

        // Mock subconverter that captures the callback/config URLs and actually fetches the ephemeral callback.
        let seen_queries: Arc<Mutex<Vec<(String, String, String)>>> = Arc::new(Mutex::new(Vec::new()));
        let seen_queries_ref = Arc::clone(&seen_queries);
        let mock_sub_router = Router::new().route(
            "/sub",
            axum_get(move |Query(params): Query<std::collections::HashMap<String, String>>| {
                let seen_queries_ref = Arc::clone(&seen_queries_ref);
                async move {
                    let target = params.get("target").cloned().unwrap_or_default();
                    let url_param = params.get("url").cloned().unwrap_or_default();
                    let config_param = params.get("config").cloned().unwrap_or_default();
                    let fetch_res = reqwest::Client::new()
                        .get(&url_param)
                        .send()
                        .await
                        .expect("subconverter must fetch ephemeral callback URL");
                    assert_eq!(fetch_res.status(), StatusCode::OK);
                    let callback_body = fetch_res.text().await.unwrap();
                    assert!(!callback_body.trim().is_empty());
                    seen_queries_ref
                        .lock()
                        .unwrap()
                        .push((target, url_param, config_param));
                    Response::builder()
                        .status(StatusCode::OK)
                        .header("content-type", "text/yaml; charset=utf-8")
                        .body(Body::from("proxies:\n  - {name: 'CONVERTED-HK', type: ss, server: hk.example.com, port: 8388}\n"))
                        .unwrap()
                }
            }),
        );
        let sub_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let sub_addr = sub_listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(sub_listener, mock_sub_router).await.unwrap();
        });

        state
            .db
            .insert_backend(
                "mock-sub",
                &format!("http://{sub_addr}"),
                "",
                1,
                true,
                false,
                None,
                "",
                "manual",
            )
            .unwrap();
        crate::admin::reload_pool_from_db(&state).unwrap();

        let source_res: serde_json::Value = auth(
            client.post(format!("{admin_base}/api/admin/aggregation/sources")),
        )
        .json(&json!({
            "name": "Convert Source",
            "url": format!("http://{source_addr}/sub")
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        let source_id = source_res["id"].as_i64().unwrap();

        let profile_res: serde_json::Value = auth(
            client.post(format!("{admin_base}/api/admin/aggregation/profiles")),
        )
        .json(&json!({
            "name": "Convert Group",
            "sourceIds": [source_id],
            "ruleConfigUrl": "/__sg/rules/subgate-default.ini"
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        let profile_id = profile_res["id"].as_i64().unwrap();
        let token = profile_res["token"].as_str().unwrap().to_string();

        // 1. Default rule applies inside backend /agg/<token> using live service origin (NOT bogus publicBaseUrl).
        let converted = client
            .get(format!("{public_base}/agg/{token}"))
            .header("user-agent", "ClashVerge/2.0")
            .send()
            .await
            .unwrap();
        assert_eq!(converted.status(), StatusCode::OK);
        assert_eq!(
            converted.headers().get("vary").and_then(|v| v.to_str().ok()),
            Some("User-Agent")
        );
        assert_eq!(
            converted
                .headers()
                .get("subscription-userinfo")
                .and_then(|v| v.to_str().ok()),
            Some("upload=10; download=20; total=100; expire=1798761600")
        );
        let converted_body = converted.text().await.unwrap();
        assert!(converted_body.contains("CONVERTED-HK"), "{converted_body}");

        let callback_token = {
            let captured = seen_queries.lock().unwrap();
            assert_eq!(captured.len(), 1);
            let (target, url_param, config_param) = &captured[0];
            assert_eq!(target, "clash");
            assert!(url_param.starts_with(&format!("{public_base}/__sg/f/")), "{url_param}");
            assert!(!url_param.contains("bogus-display-only"), "{url_param}");
            assert_eq!(
                config_param,
                &format!("{public_base}/__sg/rules/subgate-default.ini")
            );
            assert!(!config_param.contains("bogus-display-only"), "{config_param}");
            url_param
                .rsplit('/')
                .next()
                .unwrap()
                .to_string()
        };
        // Ephemeral callback must be removed immediately after request completes.
        assert!(state.node_mask.get_callback(&callback_token).is_none());

        // 2. ?raw=1 bypasses subconverter and returns direct aggregation.
        let raw_res = client
            .get(format!("{public_base}/agg/{token}?raw=1"))
            .header("user-agent", "ClashVerge/2.0")
            .send()
            .await
            .unwrap();
        assert_eq!(raw_res.status(), StatusCode::OK);
        let raw_body = raw_res.text().await.unwrap();
        assert!(raw_body.contains("香港 01"), "{raw_body}");
        assert_eq!(seen_queries.lock().unwrap().len(), 1);

        // 3. Invalid ?config= is rejected with 400 Bad Request.
        let bad_cfg = client
            .get(format!("{public_base}/agg/{token}?config=javascript%3Aalert(1)"))
            .send()
            .await
            .unwrap();
        assert_eq!(bad_cfg.status(), StatusCode::BAD_REQUEST);

        // 4. Exactly 2 agg access logs recorded (1 convert + 1 direct, zero double-logging).
        let logs: serde_json::Value = auth(
            client.get(format!("{admin_base}/api/admin/aggregation/profiles/{profile_id}/logs")),
        )
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        assert_eq!(logs["total"], 2, "{logs}");
        let vias: Vec<&str> = logs["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["via"].as_str().unwrap())
            .collect();
        assert!(vias.contains(&"convert"), "{vias:?}");
        assert!(vias.contains(&"direct"), "{vias:?}");
    }

    #[test]
    fn public_service_disabled_maps_each_public_surface() {
        let mut settings = RuntimeSettings::default();
        assert!(settings.public_page_enabled);
        assert!(settings.public_convert_enabled);
        assert!(settings.public_aggregation_enabled);
        assert!(settings.short_link_enabled);

        for path in [
            "/",
            "/ui/assets/app.js",
            "/api/public/config",
            "/api/public/rules/inspect/sources",
            "/api/public/rules/inspect",
        ] {
            assert!(!public_service_disabled(path, &settings), "{path}");
        }
        for path in ["/sub", "/convert", "/getprofile", "/getruleset", "/render", "/qx-rewrite", "/qx-script", "/sub2clashr", "/surge2clash"] {
            assert!(!public_service_disabled(path, &settings), "{path}");
        }
        for path in ["/d/abc", "/api/public/short-links", "/agg/token"] {
            assert!(!public_service_disabled(path, &settings), "{path}");
        }
        for path in ["/healthz", "/version", "/__sg/f/token", "/unknown"] {
            assert!(!public_service_disabled(path, &settings), "{path}");
        }

        settings.public_page_enabled = false;
        for path in [
            "/",
            "/ui/assets/app.js",
            "/api/public/config",
            "/api/public/short-links",
            "/api/public/rules/inspect/sources",
            "/api/public/rules/inspect",
        ] {
            assert!(public_service_disabled(path, &settings), "{path}");
        }
        for path in ["/sub", "/d/abc", "/agg/token", "/version", "/healthz"] {
            assert!(!public_service_disabled(path, &settings), "{path}");
        }
        settings.public_page_enabled = true;

        settings.public_convert_enabled = false;
        for path in ["/sub", "/convert", "/getprofile", "/getruleset", "/render", "/qx-rewrite", "/qx-script", "/sub2clashr", "/surge2clash", "/d/abc", "/api/public/short-links"] {
            assert!(public_service_disabled(path, &settings), "{path}");
        }
        for path in [
            "/",
            "/api/public/config",
            "/api/public/rules/inspect/sources",
            "/api/public/rules/inspect",
            "/agg/token",
            "/version",
            "/healthz",
            "/__sg/f/token",
        ] {
            assert!(!public_service_disabled(path, &settings), "{path}");
        }
        settings.public_convert_enabled = true;

        settings.short_link_enabled = false;
        assert!(public_service_disabled("/d/abc", &settings));
        assert!(public_service_disabled("/api/public/short-links", &settings));
        assert!(!public_service_disabled("/sub", &settings));
        assert!(!public_service_disabled("/", &settings));
        settings.short_link_enabled = true;

        settings.public_aggregation_enabled = false;
        assert!(public_service_disabled("/agg/token", &settings));
        assert!(!public_service_disabled("/sub", &settings));
        assert!(!public_service_disabled("/", &settings));
        assert!(!public_service_disabled("/version", &settings));
        settings.public_aggregation_enabled = true;
    }

    #[tokio::test]
    async fn public_rule_inspection_exposes_only_public_config_and_reports() {
        let fixture = r#"[custom]
ruleset=Proxy,[]DOMAIN-SUFFIX,example.org
ruleset=Proxy,[]FINAL
custom_proxy_group=Proxy`select`.*
"#;
        let (state, public_base, _admin_base, client) = test_admin_state().await;
        let mut settings = (*state.get_settings()).clone();
        assert!(!settings.remote_configs.is_empty());
        settings.remote_configs[0].label = "公开展示规则".into();
        settings.remote_configs.push(crate::models::RemoteConfigItem {
            group: "静态".into(),
            label: "静态 ACL".into(),
            url: "https://example.com/ACL4SSR_Online.ini".into(),
            tags: vec![],
            is_default: false,
            builtin_id: None,
            dynamic_rule_id: None,
        });
        let default_rule = settings
            .dynamic_rules
            .iter()
            .find(|rule| rule.id == "subgate-default")
            .cloned()
            .expect("default rule");
        let mut private_rule = default_rule.clone();
        private_rule.id = "dyn-private".into();
        private_rule.name = "仅内部规则".into();
        private_rule.status = "published".into();
        private_rule.published_at = Some(default_rule.published_at.unwrap_or(1));
        let mut draft_rule = default_rule.clone();
        draft_rule.id = "dyn-draft".into();
        draft_rule.name = "草稿规则".into();
        draft_rule.status = "draft".into();
        draft_rule.published_at = None;
        settings.dynamic_rules.push(private_rule);
        settings.dynamic_rules.push(draft_rule);
        state.set_settings(settings);

        let sources_res = client
            .get(format!("{public_base}/api/public/rules/inspect/sources"))
            .send()
            .await
            .unwrap();
        assert_eq!(sources_res.status(), StatusCode::OK);
        let sources: serde_json::Value = sources_res.json().await.unwrap();
        let targets = sources["targets"].as_array().unwrap();
        assert!(targets.iter().any(|target| {
            target["kind"] == "rule"
                && target["ruleId"] == "subgate-default"
                && target["label"] == "公开展示规则"
        }));
        assert!(targets.iter().any(|target| {
            target["kind"] == "public"
                && target["url"]
                    .as_str()
                    .unwrap_or("")
                    .contains("ACL4SSR_Online.ini")
        }));
        assert!(
            !targets
                .iter()
                .any(|target| target["label"] == "仅内部规则" || target["label"] == "草稿规则")
        );

        let report_res = client
            .post(format!("{public_base}/api/public/rules/inspect"))
            .json(&json!({ "ruleId": "subgate-default" }))
            .send()
            .await
            .unwrap();
        assert_eq!(report_res.status(), StatusCode::OK);
        let report: serde_json::Value = report_res.json().await.unwrap();
        assert_eq!(report["targetKind"], "internal");
        assert_eq!(report["name"], "公开展示规则");
        assert_eq!(report["status"], "published");
        assert!(!report["entries"].as_array().unwrap().is_empty());
        assert!(report["capabilities"].as_array().unwrap().len() > 3);

        for hidden_id in ["dyn-private", "dyn-draft"] {
            let hidden = client
                .post(format!("{public_base}/api/public/rules/inspect"))
                .json(&json!({ "ruleId": hidden_id }))
                .send()
                .await
                .unwrap();
            assert_eq!(hidden.status(), StatusCode::NOT_FOUND, "{hidden_id}");
        }

        let local_url_res = client
            .post(format!("{public_base}/api/public/rules/inspect"))
            .json(&json!({ "url": "https://rules.subgate.invalid/__sg/rules/subgate-default.ini" }))
            .send()
            .await
            .unwrap();
        assert_eq!(local_url_res.status(), StatusCode::OK);
        let local_url_report: serde_json::Value = local_url_res.json().await.unwrap();
        assert_eq!(local_url_report["targetKind"], "internal");
        assert_eq!(local_url_report["name"], "公开展示规则");
        assert_eq!(local_url_report["status"], "published");

        for hidden_url in [
            "https://rules.subgate.invalid/__sg/rules/dyn-private.ini",
            "https://rules.subgate.invalid/__sg/rules/dyn-draft.ini",
        ] {
            let hidden = client
                .post(format!("{public_base}/api/public/rules/inspect"))
                .json(&json!({ "url": hidden_url }))
                .send()
                .await
                .unwrap();
            assert_eq!(hidden.status(), StatusCode::NOT_FOUND, "{hidden_url}");
        }

        let external_res = client
            .post(format!("{public_base}/api/public/rules/inspect"))
            .json(&json!({ "content": fixture, "name": "外部测试" }))
            .send()
            .await
            .unwrap();
        assert_eq!(external_res.status(), StatusCode::OK);
        let external: serde_json::Value = external_res.json().await.unwrap();
        assert_eq!(external["targetKind"], "external");
        assert_eq!(external["name"], "外部测试");
        assert_eq!(external["summary"]["format"], "ini");

        let invalid = client
            .post(format!("{public_base}/api/public/rules/inspect"))
            .json(&json!({}))
            .send()
            .await
            .unwrap();
        assert_eq!(invalid.status(), StatusCode::BAD_REQUEST);

        let mut disabled = (*state.get_settings()).clone();
        disabled.public_page_enabled = false;
        state.set_settings(disabled);
        assert_eq!(
            client
                .get(format!("{public_base}/api/public/rules/inspect/sources"))
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            client
                .post(format!("{public_base}/api/public/rules/inspect"))
                .json(&json!({ "ruleId": "subgate-default" }))
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::NOT_FOUND
        );
    }

    #[tokio::test]
    async fn public_service_switches_return_404_for_disabled_entrypoints() {
        use axum::routing::get as axum_get;
        let upstream_router = Router::new()
            .route("/version", axum_get(|| async { "subconverter v0.9.0" }))
            .route("/sub", axum_get(|| async { "proxies:\n  - name: ok\n" }));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let upstream_addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(listener, upstream_router).await.unwrap();
        });

        let mut cfg = ServerConfig::from_env();
        cfg.host = "127.0.0.1".into();
        cfg.port = 0;
        cfg.db_path = ":memory:".into();
        cfg.admin_password = Some("test-admin-secret".into());
        cfg.dev_public_url = None;
        cfg.dev_frontend_url = None;
        cfg.default_settings = RuntimeSettings {
            rate_limit_enabled: false,
            geo_mode: "off".into(),
            ..RuntimeSettings::default()
        };
        let state = AppState::new(cfg).unwrap();
        state
            .db
            .insert_backend("mock", &format!("http://{upstream_addr}"), "", 1, true, false, None, "", "")
            .unwrap();
        crate::admin::reload_pool_from_db(&state).unwrap();
        let (public_base, admin_base) = spawn_dual(state).await;
        let client = Client::new();
        let auth = |req: reqwest::RequestBuilder| req.bearer_auth("test-admin-secret");
        let sub_url = format!(
            "{public_base}/sub?target=clash&url=https%3A%2F%2Fexample.com%2Fsub"
        );
        let short_target = "/sub?target=clash&url=https%3A%2F%2Fexample.com%2Fsub";

        // Defaults: all public services are reachable and exposed in admin settings.
        let mut settings: serde_json::Value = auth(client.get(format!("{admin_base}/api/admin/settings")))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(settings["publicPageEnabled"], true);
        assert_eq!(settings["publicConvertEnabled"], true);
        assert_eq!(settings["publicAggregationEnabled"], true);
        assert_eq!(settings["shortLinkEnabled"], true);
        assert_eq!(
            client.get(format!("{public_base}/")).send().await.unwrap().status(),
            StatusCode::OK
        );
        let public_config: serde_json::Value = client
            .get(format!("{public_base}/api/public/config"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(public_config["convertEnabled"], true);
        assert_eq!(public_config["shortLink"]["enabled"], true);
        assert_eq!(public_config["shortLink"]["serviceEnabled"], true);
        assert_eq!(public_config["shortLink"]["disabledReason"], "");
        assert_eq!(client.get(&sub_url).send().await.unwrap().status(), StatusCode::OK);
        let created: serde_json::Value = client
            .post(format!("{public_base}/api/public/short-links"))
            .json(&json!({ "targetPath": short_target }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let code = created["code"].as_str().unwrap().to_string();
        assert_eq!(
            client.get(format!("{public_base}/d/{code}")).send().await.unwrap().status(),
            StatusCode::OK
        );

        // Closing only the public page hides /, /ui/*, /api/public/config and the public
        // short-link creation API while conversion and existing short links keep working.
        settings["publicPageEnabled"] = json!(false);
        let saved = auth(client.put(format!("{admin_base}/api/admin/settings")))
            .json(&settings)
            .send()
            .await
            .unwrap();
        assert_eq!(saved.status(), StatusCode::OK);
        let page = client
            .get(format!("{public_base}/"))
            .header("accept", "text/html")
            .send()
            .await
            .unwrap();
        assert_eq!(page.status(), StatusCode::NOT_FOUND);
        assert!(page.headers().get("content-type").unwrap().to_str().unwrap().contains("text/html"));
        assert_eq!(page.headers().get("x-content-type-options").unwrap(), "nosniff");
        assert_eq!(page.headers().get("access-control-allow-origin").unwrap(), "*");
        assert!(page.text().await.unwrap().contains("404"));
        assert_eq!(
            client.get(format!("{public_base}/ui/missing.js")).send().await.unwrap().status(),
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            client.get(format!("{public_base}/api/public/config")).send().await.unwrap().status(),
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            client.post(format!("{public_base}/api/public/short-links"))
                .json(&json!({ "targetPath": short_target }))
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            client.get(format!("{public_base}/d/{code}")).send().await.unwrap().status(),
            StatusCode::OK
        );
        assert_eq!(client.get(&sub_url).send().await.unwrap().status(), StatusCode::OK);
        assert_eq!(
            client.get(format!("{public_base}/version")).send().await.unwrap().status(),
            StatusCode::OK
        );
        assert_eq!(
            client.get(format!("{public_base}/healthz")).send().await.unwrap().status(),
            StatusCode::OK
        );

        // Closing conversion APIs also hides short links and short-link creation.
        settings["publicPageEnabled"] = json!(true);
        settings["publicConvertEnabled"] = json!(false);
        auth(client.put(format!("{admin_base}/api/admin/settings")))
            .json(&settings)
            .send()
            .await
            .unwrap();
        assert_eq!(
            client.get(format!("{public_base}/")).send().await.unwrap().status(),
            StatusCode::OK
        );
        let public_config: serde_json::Value = client
            .get(format!("{public_base}/api/public/config"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(public_config["convertEnabled"], false);
        assert_eq!(public_config["shortLink"]["enabled"], false);
        assert_eq!(public_config["shortLink"]["serviceEnabled"], true);
        assert_eq!(public_config["shortLink"]["disabledReason"], "convert_disabled");
        assert_eq!(client.get(&sub_url).send().await.unwrap().status(), StatusCode::NOT_FOUND);
        assert_eq!(
            client.get(format!("{public_base}/convert?target=clash&url=https%3A%2F%2Fexample.com%2Fsub")).send().await.unwrap().status(),
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            client.request(reqwest::Method::OPTIONS, format!("{public_base}/sub")).send().await.unwrap().status(),
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            client.get(format!("{public_base}/d/{code}")).send().await.unwrap().status(),
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            client.post(format!("{public_base}/api/public/short-links"))
                .json(&json!({ "targetPath": short_target }))
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            client.get(format!("{public_base}/version")).send().await.unwrap().status(),
            StatusCode::OK
        );

        // Closing only the short link service hides /d and public creation while /sub remains available.
        settings["publicConvertEnabled"] = json!(true);
        settings["shortLinkEnabled"] = json!(false);
        auth(client.put(format!("{admin_base}/api/admin/settings")))
            .json(&settings)
            .send()
            .await
            .unwrap();
        assert_eq!(client.get(&sub_url).send().await.unwrap().status(), StatusCode::OK);
        assert_eq!(
            client.get(format!("{public_base}/d/{code}")).send().await.unwrap().status(),
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            client.post(format!("{public_base}/api/public/short-links"))
                .json(&json!({ "targetPath": short_target }))
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            client.get(format!("{public_base}/")).send().await.unwrap().status(),
            StatusCode::OK
        );
        let public_config: serde_json::Value = client
            .get(format!("{public_base}/api/public/config"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(public_config["convertEnabled"], true);
        assert_eq!(public_config["shortLink"]["enabled"], false);
        assert_eq!(public_config["shortLink"]["serviceEnabled"], false);
        assert_eq!(public_config["shortLink"]["disabledReason"], "short_link_disabled");

        // 聚合订阅独立受对应开关控制，关闭后仅隐藏自身入口。
        settings["shortLinkEnabled"] = json!(true);
        settings["publicAggregationEnabled"] = json!(false);
        auth(client.put(format!("{admin_base}/api/admin/settings")))
            .json(&settings)
            .send()
            .await
            .unwrap();
        assert_eq!(
            client.get(format!("{public_base}/agg/token")).send().await.unwrap().status(),
            StatusCode::NOT_FOUND
        );
        assert_eq!(client.get(&sub_url).send().await.unwrap().status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn public_proxy_blocks_private_and_metadata_targets_by_default() {
        let mut cfg = ServerConfig::from_env();
        cfg.host = "127.0.0.1".into();
        cfg.port = 0;
        cfg.admin_host = "127.0.0.1".into();
        cfg.admin_port = 0;
        cfg.db_path = ":memory:".into();
        cfg.dev_frontend_url = None;
        cfg.dev_public_url = None;
        cfg.allow_private_outbound = false;
        cfg.default_settings.rate_limit_enabled = false;
        cfg.default_settings.geo_mode = "off".into();
        let state = AppState::new(cfg).unwrap();
        let (public_base, _admin_base) = spawn_dual(state).await;
        let client = Client::new();
        let encode = |url: &str| {
            url::form_urlencoded::byte_serialize(url.as_bytes()).collect::<String>()
        };
        for (target, expected) in [
            ("http://127.0.0.1:9/sub", "目标地址指向本地、内网或其他受保护网络"),
            ("http://169.254.169.254/latest/meta-data", "目标地址指向受保护的元数据服务"),
            ("http://localhost/sub", "目标地址指向本地、内网或其他受保护网络"),
        ] {
            let res = client
                .get(format!("{public_base}/sub?target=clash&url={}", encode(target)))
                .send()
                .await
                .unwrap();
            assert_eq!(res.status(), StatusCode::BAD_REQUEST, "{target}");
            let text = res.text().await.unwrap();
            assert!(text.contains(expected), "{target}: {text}");
        }
    }

    #[tokio::test]
    async fn backend_adapter_api_accepts_default_and_rejects_unknown_adapters() {
        let (_state, _public_base, admin_base, client) = test_admin_state().await;
        let auth = |req: reqwest::RequestBuilder| req.bearer_auth("test-admin-secret");
        let created: serde_json::Value = auth(
            client.post(format!("{admin_base}/api/admin/backends")),
        )
        .json(&json!({"name": "adapter-default", "url": "http://127.0.0.1:25560"}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        assert_eq!(created["backend"]["adapter"], "subconverter", "{created}");
        let created_id = created["backend"]["id"].as_i64().unwrap();
        let updated: serde_json::Value = auth(
            client.patch(format!("{admin_base}/api/admin/backends/{created_id}")),
        )
        .json(&json!({"adapter": "subconverter", "name": "adapter-renamed"}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        assert_eq!(updated["backend"]["adapter"], "subconverter", "{updated}");
        let bad = auth(
            client.post(format!("{admin_base}/api/admin/backends")),
        )
        .json(&json!({
            "name": "adapter-unknown",
            "url": "http://127.0.0.1:25561",
            "adapter": "unknown-kind"
        }))
        .send()
        .await
        .unwrap();
        assert_eq!(bad.status(), StatusCode::BAD_REQUEST);
        let bad_text = bad.text().await.unwrap();
        assert!(bad_text.contains("不支持的后端适配器类型"), "{bad_text}");
    }
}

