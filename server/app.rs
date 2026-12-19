use std::net::SocketAddr;
use std::sync::{Arc, RwLock};
use std::time::Duration;

use axum::body::{to_bytes, Body};
use axum::extract::{ConnectInfo, State};
use axum::http::{header, Request, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{get, patch, post};
use axum::{Json, Router};
use reqwest::Client;
use serde_json::json;
use tokio::sync::broadcast;

use crate::admin;
use crate::assets::serve_admin_asset;
use crate::config::ServerConfig;
use crate::db::GuardDatabase;
use crate::guard::GuardEngine;
use crate::ip::resolve_client_ip;
use crate::models::{RequestLogRecord, RuntimeSettings};
use crate::proxy::{handle_guarded_proxy, is_blocked_public_admin_path, is_guarded_path};

#[derive(Clone)]
pub struct AppState {
    pub config: Arc<ServerConfig>,
    pub db: Arc<GuardDatabase>,
    pub guard: Arc<GuardEngine>,
    pub http: Client,
    pub log_tx: broadcast::Sender<RequestLogRecord>,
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

        Ok(Self {
            config: Arc::new(config),
            db,
            guard,
            http,
            log_tx,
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
            ticker.tick().await;
            loop {
                ticker.tick().await;
                if let Ok(expired) = state.db.cleanup_expired_blacklist()
                    && expired > 0
                {
                    state.guard.reload();
                }
                let _ = state.db.cleanup_expired_sessions();
                let retention = state.get_settings().log_retention_days;
                let _ = state.db.prune_logs_older_than_days(retention);
                state.guard.prune_memory_buckets();
            }
        })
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

async fn fallback_handler(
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
            .body(Body::from("Forbidden: manage backend via /admin"))
            .unwrap();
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
            .body(Body::from("subconverter-guard is running"))
            .unwrap();
    }

    Response::builder()
        .status(StatusCode::NOT_FOUND)
        .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
        .body(Body::from("Not Found"))
        .unwrap()
}

pub fn build_router(state: AppState) -> Router {
    Router::new()
        .route("/healthz", get(healthz))
        .route("/api/admin/me", get(admin::me))
        .route("/api/admin/login", post(admin::login))
        .route("/api/admin/logout", post(admin::logout))
        .route("/api/admin/stats", get(admin::stats))
        .route("/api/admin/events", get(admin::events))
        .route("/api/admin/logs", get(admin::list_logs).delete(admin::delete_logs))
        .route("/api/admin/logs/export", get(admin::export_logs))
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
        .fallback(fallback_handler)
        .with_state(state)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{BlacklistEntry, DashboardStats, PaginatedResponse};
    use axum::routing::get as axum_get;
    use tokio::net::TcpListener;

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
        cfg.admin_token = "test-admin-secret".into();
        cfg.admin_auth_required = true;
        cfg.db_path = ":memory:".into();
        cfg.dev_frontend_url = None;
        cfg.default_settings.rate_limit_enabled = false;

        let state = AppState::new(cfg).unwrap();
        let app = build_router(state);

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let base = format!("http://{addr}");
        tokio::spawn(async move {
            axum::serve(
                listener,
                app.into_make_service_with_connect_info::<SocketAddr>(),
            )
            .await
            .unwrap();
        });

        let client = Client::new();

        // 1. Embedded Vue UI served under /admin/
        let ui_res = client.get(format!("{base}/admin/")).send().await.unwrap();
        assert_eq!(ui_res.status(), 200);
        assert!(ui_res.text().await.unwrap().contains("Subconverter Guard"));

        // 2. Public /readconf blocked
        let raw_admin = client.get(format!("{base}/readconf")).send().await.unwrap();
        assert_eq!(raw_admin.status(), 403);

        // 3. Unauth admin API returns 401
        let unauth = client
            .get(format!("{base}/api/admin/stats"))
            .send()
            .await
            .unwrap();
        assert_eq!(unauth.status(), 401);

        // 4. Allowed /sub request proxies cleanly
        let encoded_sub =
            "https%3A%2F%2Fairport.example.com%2Fapi%2Fv1%2Fsubscribe%3Ftoken%3Duser_token_99";
        let sub_res = client
            .get(format!("{base}/sub?target=clash&url={encoded_sub}"))
            .header("user-agent", "ClashVerge/2.0")
            .send()
            .await
            .unwrap();
        assert_eq!(sub_res.status(), 200);
        assert!(sub_res.text().await.unwrap().contains("mock-node"));

        // 5. Logs contain extracted sub_id, domain, and userinfo
        let logs_text = client
            .get(format!("{base}/api/admin/logs?subId=user_token_99"))
            .bearer_auth("test-admin-secret")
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
            .post(format!("{base}/api/admin/blacklist"))
            .bearer_auth("test-admin-secret")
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
            .get(format!("{base}/sub?target=clash&url={encoded_sub}"))
            .send()
            .await
            .unwrap();
        assert_eq!(blocked.status(), 403);

        // 8. Stats reflect both requests
        let stats_text = client
            .get(format!("{base}/api/admin/stats?hours=24"))
            .bearer_auth("test-admin-secret")
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap();
        let stats: DashboardStats = serde_json::from_str(&stats_text).unwrap();
        assert_eq!(stats.total_requests, 2);
        assert_eq!(stats.blocked_requests, 1);

        // 9. Backend action injects UPSTREAM_TOKEN server-side
        let action_res = client
            .post(format!("{base}/api/admin/backend/action"))
            .bearer_auth("test-admin-secret")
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
        cfg.dev_frontend_url = Some("http://127.0.0.1:5173".into());
        cfg.default_settings.rate_limit_enabled = false;

        let state = AppState::new(cfg).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(
                listener,
                build_router(state).into_make_service_with_connect_info::<SocketAddr>(),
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
            "http://127.0.0.1:5173/admin/"
        );

        let res = client
            .get(format!("{base}/admin/logs?tab=2&q=abc"))
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::FOUND);
        assert_eq!(
            res.headers().get(header::LOCATION).unwrap().to_str().unwrap(),
            "http://127.0.0.1:5173/admin/logs?tab=2&q=abc"
        );

        let res = client.get(format!("{base}/")).send().await.unwrap();
        assert_eq!(res.status(), StatusCode::FOUND);
        assert_eq!(
            res.headers().get(header::LOCATION).unwrap().to_str().unwrap(),
            "http://127.0.0.1:5173/admin/"
        );

        // API endpoints are unaffected by the dev redirect.
        let res = client.get(format!("{base}/healthz")).send().await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
    }
}
