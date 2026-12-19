use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use reqwest::Client;
use serde_json::json;

use crate::config::ServerConfig;
use crate::db::now_ms;

#[derive(Debug, Clone)]
pub struct AlertEvent {
    pub key: String,
    pub level: String,
    pub title: String,
    pub message: String,
}

pub struct AlertManager {
    webhook_url: String,
    kind: String,
    telegram_chat_id: Option<String>,
    cooldown_sec: u64,
    http: Client,
    last_sent: Mutex<HashMap<String, i64>>,
}

impl AlertManager {
    pub fn from_config(config: &ServerConfig, http: Client) -> Option<Arc<Self>> {
        let webhook_url = config.alert_webhook_url.clone()?;
        Some(Arc::new(Self {
            webhook_url,
            kind: config.alert_webhook_type.clone(),
            telegram_chat_id: config.alert_telegram_chat_id.clone(),
            cooldown_sec: config.alert_cooldown_sec,
            http,
            last_sent: Mutex::new(HashMap::new()),
        }))
    }

    /// Fire-and-forget notification with per-key cooldown to avoid alert storms.
    pub fn emit(self: &Arc<Self>, event: AlertEvent) {
        let now = now_ms();
        {
            let mut guard = match self.last_sent.lock() {
                Ok(g) => g,
                Err(_) => return,
            };
            let cutoff = now - (self.cooldown_sec as i64 * 1000);
            guard.retain(|_, ts| *ts > cutoff);
            if let Some(prev) = guard.get(&event.key)
                && now - *prev < self.cooldown_sec as i64 * 1000
            {
                return;
            }
            guard.insert(event.key.clone(), now);
        }
        let manager = Arc::clone(self);
        tokio::spawn(async move {
            if let Err(err) = manager.send_now(&event).await {
                eprintln!("[subconverter-guard] alert webhook failed: {err}");
            }
        });
    }

    pub async fn send_now(&self, event: &AlertEvent) -> Result<(u16, String), String> {
        let payload = match self.kind.as_str() {
            "feishu" => json!({
                "msg_type": "text",
                "content": { "text": format!("[{}] {}\n{}", event.level.to_uppercase(), event.title, event.message) }
            }),
            "wecom" => json!({
                "msgtype": "markdown",
                "markdown": { "content": format!("**{}**\n> {}", event.title, event.message) }
            }),
            "telegram" => json!({
                "chat_id": self.telegram_chat_id.clone().unwrap_or_default(),
                "text": format!("[{}] {}\n{}", event.level.to_uppercase(), event.title, event.message),
            }),
            _ => json!({
                "event": event.key,
                "level": event.level,
                "title": event.title,
                "message": event.message,
                "timestamp": now_ms(),
                "service": "subconverter-guard",
            }),
        };

        let res = self
            .http
            .post(&self.webhook_url)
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
    async fn sends_generic_webhook_payload() {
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
        let manager = AlertManager {
            webhook_url: format!("http://{addr}/hook"),
            kind: "generic".into(),
            telegram_chat_id: None,
            cooldown_sec: 60,
            http: Client::new(),
            last_sent: Mutex::new(HashMap::new()),
        };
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
}
