use std::collections::HashMap;
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::config::ServerConfig;
use crate::db::now_ms;
use crate::net_guard::{OutboundClient, OutboundPolicy};

#[derive(Debug, Clone)]
pub struct AlertEvent {
    pub key: String,
    pub level: String,
    pub title: String,
    pub message: String,
}

pub const ALERT_SETTINGS_KEY: &str = "alert_settings";
pub const ALERT_WEBHOOK_URL_MAX_LEN: usize = 2048;
pub const ALERT_COOLDOWN_MIN_SEC: u64 = 10;
pub const ALERT_COOLDOWN_MAX_SEC: u64 = 86_400;

/// 通知设置。当前仅支持通用 Webhook；旧版本 JSON 中的 webhookType /
/// telegramChatId 等字段会被 serde 忽略，保存时会按新结构写回。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AlertSettings {
    pub webhook_url: String,
    pub cooldown_sec: u64,
}

impl Default for AlertSettings {
    fn default() -> Self {
        Self {
            webhook_url: String::new(),
            cooldown_sec: 300,
        }
    }
}

impl AlertSettings {
    pub fn from_config(config: &ServerConfig) -> Option<Self> {
        let webhook_url = config.alert_webhook_url.clone()?;
        Some(
            Self {
                webhook_url,
                cooldown_sec: config.alert_cooldown_sec,
            }
            .normalized(),
        )
    }

    pub fn disabled_default(config: &ServerConfig) -> Self {
        Self {
            webhook_url: String::new(),
            cooldown_sec: config.alert_cooldown_sec,
        }
        .normalized()
    }

    pub fn normalized(mut self) -> Self {
        self.webhook_url = self.webhook_url.trim().to_string();
        self.cooldown_sec = self
            .cooldown_sec
            .clamp(ALERT_COOLDOWN_MIN_SEC, ALERT_COOLDOWN_MAX_SEC);
        self
    }

    /// 当前仅支持通用 Webhook（HTTP/HTTPS POST JSON）；留空视为关闭通知。
    pub fn validate_with_policy(&self, policy: OutboundPolicy) -> Result<(), String> {
        if self.webhook_url.len() > ALERT_WEBHOOK_URL_MAX_LEN {
            return Err(format!(
                "Webhook 地址不能超过 {ALERT_WEBHOOK_URL_MAX_LEN} 个字符"
            ));
        }
        if self.webhook_url.is_empty() {
            return Ok(());
        }
        let parsed = url::Url::parse(&self.webhook_url).ok().filter(|parsed| {
            matches!(parsed.scheme(), "http" | "https") && parsed.host_str().is_some()
        });
        let Some(parsed) = parsed else {
            return Err("Webhook 地址必须是有效的 http:// 或 https:// 地址".into());
        };
        crate::net_guard::validate_url_syntax(&parsed, policy)
            .map_err(|err| err.message().to_string())
    }

    pub fn is_enabled(&self) -> bool {
        !self.webhook_url.is_empty()
    }
}

pub struct AlertManager {
    settings: RwLock<AlertSettings>,
    outbound: OutboundClient,
    last_sent: Mutex<HashMap<String, i64>>,
}

impl AlertManager {
    pub fn new(outbound: OutboundClient, settings: AlertSettings) -> Arc<Self> {
        Arc::new(Self {
            settings: RwLock::new(settings.normalized()),
            outbound,
            last_sent: Mutex::new(HashMap::new()),
        })
    }

    pub fn current_settings(&self) -> AlertSettings {
        self.settings
            .read()
            .map(|guard| guard.clone())
            .unwrap_or_default()
    }

    pub fn update_settings(&self, settings: AlertSettings) {
        let normalized = settings.normalized();
        if let Ok(mut guard) = self.settings.write() {
            *guard = normalized;
        }
        if let Ok(mut guard) = self.last_sent.lock() {
            guard.clear();
        }
    }

    pub fn is_configured(&self) -> bool {
        self.current_settings().is_enabled()
    }

    /// Fire-and-forget notification with per-key cooldown to avoid alert storms.
    pub fn emit(self: &Arc<Self>, event: AlertEvent) {
        let settings = self.current_settings();
        if !settings.is_enabled() {
            return;
        }
        let now = now_ms();
        {
            let mut guard = match self.last_sent.lock() {
                Ok(g) => g,
                Err(_) => return,
            };
            let cutoff = now - (settings.cooldown_sec as i64 * 1000);
            guard.retain(|_, ts| *ts > cutoff);
            if let Some(prev) = guard.get(&event.key)
                && now - *prev < settings.cooldown_sec as i64 * 1000
            {
                return;
            }
            guard.insert(event.key.clone(), now);
        }
        let manager = Arc::clone(self);
        tokio::spawn(async move {
            if let Err(err) = manager.post_webhook(&settings, &event).await {
                eprintln!("[subgate] alert webhook failed: {err}");
            }
        });
    }

    pub async fn send_now(&self, event: &AlertEvent) -> Result<(u16, String), String> {
        let settings = self.current_settings();
        if !settings.is_enabled() {
            return Err("未配置告警 Webhook".into());
        }
        self.post_webhook(&settings, event).await
    }

    async fn post_webhook(
        &self,
        settings: &AlertSettings,
        event: &AlertEvent,
    ) -> Result<(u16, String), String> {
        let payload = json!({
            "event": event.key,
            "level": event.level,
            "title": event.title,
            "message": event.message,
            "timestamp": now_ms(),
            "service": "subgate",
        });

        let url = self
            .outbound
            .validate_target(&settings.webhook_url)
            .map_err(|err| err.message().to_string())?;
        self.outbound
            .check_resolved(&url)
            .await
            .map_err(|err| err.message().to_string())?;
        let res = self
            .outbound
            .post(&url)
            .map_err(|err| err.message().to_string())?
            .timeout(Duration::from_secs(6))
            .json(&payload)
            .send()
            .await
            .map_err(|e| e.without_url().to_string())?;
        let status = res.status().as_u16();
        let body = res.text().await.unwrap_or_default();
        let snippet: String = body.chars().take(200).collect();
        if (200..300).contains(&status) {
            Ok((status, snippet))
        } else {
            Err(format!("HTTP {status}: {snippet}"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::routing::post;
    use axum::{Json, Router};
    use tokio::net::TcpListener;

    #[tokio::test]
    async fn sends_webhook_payload() {
        let captured = Arc::new(Mutex::new(String::new()));
        let cap = Arc::clone(&captured);
        let app = Router::new().route(
            "/hook",
            post(move |Json(body): Json<serde_json::Value>| {
                let cap = Arc::clone(&cap);
                async move {
                    *cap.lock().unwrap() = body.to_string();
                    "ok"
                }
            }),
        );
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        let manager = AlertManager::new(
            OutboundClient::new(OutboundPolicy::AllowPrivate, None).unwrap(),
            AlertSettings {
                webhook_url: format!("http://{addr}/hook"),
                cooldown_sec: 60,
            },
        );
        let (status, _) = manager
            .send_now(&AlertEvent {
                key: "backend-down-1".into(),
                level: "error".into(),
                title: "后端熔断".into(),
                message: "node A failed".into(),
            })
            .await
            .unwrap();
        assert_eq!(status, 200);
        let body = captured.lock().unwrap().clone();
        assert!(body.contains("backend-down-1"));
        assert!(body.contains("后端熔断"));
    }

    #[test]
    fn legacy_settings_json_is_read_as_webhook_only() {
        let legacy = r#"{
            "webhookUrl": "https://example.com/hook",
            "webhookType": "telegram",
            "telegramChatId": "chat-123",
            "cooldownSec": 90
        }"#;
        let parsed: AlertSettings = serde_json::from_str(legacy).unwrap();
        assert_eq!(parsed.webhook_url, "https://example.com/hook");
        assert_eq!(parsed.cooldown_sec, 90);
        assert!(parsed.validate_with_policy(OutboundPolicy::PublicOnly).is_ok());
        let saved = serde_json::to_string(&parsed).unwrap();
        assert!(!saved.contains("webhookType"));
        assert!(!saved.contains("telegramChatId"));
    }

    #[test]
    fn alert_settings_normalize_and_validate_webhook_url() {
        let mut settings = AlertSettings {
            webhook_url: "  https://example.com/hook  ".into(),
            cooldown_sec: 1,
        }
        .normalized();
        assert_eq!(settings.webhook_url, "https://example.com/hook");
        assert_eq!(settings.cooldown_sec, ALERT_COOLDOWN_MIN_SEC);
        assert!(settings.validate_with_policy(OutboundPolicy::PublicOnly).is_ok());

        settings.webhook_url = String::new();
        assert!(settings.validate_with_policy(OutboundPolicy::PublicOnly).is_ok(), "留空表示关闭通知");

        settings.webhook_url = "http://127.0.0.1:9000/hook".into();
        assert_eq!(
            settings.validate_with_policy(OutboundPolicy::PublicOnly).unwrap_err(),
            "目标地址指向本地、内网或其他受保护网络"
        );
        assert!(
            settings
                .validate_with_policy(OutboundPolicy::AllowPrivate)
                .is_ok()
        );
        settings.webhook_url = "http://169.254.169.254/latest/meta-data".into();
        assert_eq!(
            settings
                .validate_with_policy(OutboundPolicy::AllowPrivate)
                .unwrap_err(),
            "目标地址指向受保护的元数据服务"
        );

        settings.webhook_url = "ftp://example.com/hook".into();
        assert_eq!(
            settings.validate_with_policy(OutboundPolicy::PublicOnly).unwrap_err(),
            "Webhook 地址必须是有效的 http:// 或 https:// 地址"
        );

        settings.webhook_url = format!("https://example.com/{}", "a".repeat(ALERT_WEBHOOK_URL_MAX_LEN));
        assert_eq!(
            settings.validate_with_policy(OutboundPolicy::PublicOnly).unwrap_err(),
            "Webhook 地址不能超过 2048 个字符"
        );
    }

}
