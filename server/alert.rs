use std::collections::HashMap;
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::auth::sha256_hex;
use crate::config::ServerConfig;
use crate::db::now_ms;
use crate::models::SubscriptionUserInfo;

const DAY_MS: i64 = 86_400_000;

fn format_bytes(value: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    const TB: f64 = GB * 1024.0;
    let raw = value as f64;
    if raw >= TB {
        format!("{:.2} TB", raw / TB)
    } else if raw >= GB {
        format!("{:.2} GB", raw / GB)
    } else if raw >= MB {
        format!("{:.1} MB", raw / MB)
    } else if raw >= KB {
        format!("{:.1} KB", raw / KB)
    } else {
        format!("{value} B")
    }
}

/// 告警中只展示脱敏后的订阅标识，避免把完整订阅 Token 发送到外部 Webhook。
pub fn mask_subscription_label(raw: &str) -> String {
    let chars: Vec<char> = raw.trim().chars().collect();
    if chars.len() <= 8 {
        return format!("{}***", chars.iter().take(2).collect::<String>());
    }
    format!(
        "{}…{}",
        chars[..4].iter().collect::<String>(),
        chars[chars.len() - 4..].iter().collect::<String>()
    )
}

fn format_utc_date(epoch_secs: i64) -> String {
    chrono::DateTime::<chrono::Utc>::from_timestamp(epoch_secs, 0)
        .map(|value| value.format("%Y-%m-%d").to_string())
        .unwrap_or_else(|| epoch_secs.to_string())
}

/// 根据已确认订阅的流量信息生成到期与流量告警；去重键只包含订阅哈希与档位，不暴露订阅凭据。
pub fn subscription_health_alerts(
    sub_ids: &[String],
    sub_domains: &[String],
    userinfo: Option<&SubscriptionUserInfo>,
    now: i64,
) -> Vec<AlertEvent> {
    let Some(info) = userinfo else {
        return Vec::new();
    };
    let sub_id = sub_ids
        .iter()
        .map(|value| value.trim())
        .find(|value| !value.is_empty())
        .unwrap_or("");
    let domain = sub_domains
        .iter()
        .map(|value| value.trim())
        .find(|value| !value.is_empty())
        .unwrap_or("");
    let basis = if !sub_id.is_empty() {
        sub_id
    } else if !domain.is_empty() {
        domain
    } else {
        "unknown"
    };
    let hash = &sha256_hex(basis)[..12];
    let label = if !sub_id.is_empty() {
        mask_subscription_label(sub_id)
    } else if !domain.is_empty() {
        domain.chars().take(40).collect::<String>()
    } else {
        "未知订阅".to_string()
    };
    let mut events = Vec::new();
    let now = now.max(0);

    if let Some(expire) = info.expire.filter(|value| *value > 0) {
        let expire_ms = (expire as i64).saturating_mul(1000);
        if expire_ms <= now {
            events.push(AlertEvent {
                key: format!("sub-expired-{hash}-{expire}"),
                level: "error".into(),
                title: "订阅已过期".into(),
                message: format!(
                    "订阅 {} 已于 {} 过期，请及时续费或检查上游订阅。",
                    label,
                    format_utc_date(expire as i64)
                ),
            });
            return events;
        }
        let left = expire_ms - now;
        if left <= 7 * DAY_MS {
            let days = (left + DAY_MS - 1) / DAY_MS;
            events.push(AlertEvent {
                key: format!("sub-expiring-{hash}-{expire}"),
                level: "warn".into(),
                title: "订阅即将到期".into(),
                message: format!(
                    "订阅 {} 将于 {} 天后到期（{}）。",
                    label,
                    days,
                    format_utc_date(expire as i64)
                ),
            });
        }
    }

    if let Some(total) = info.total.filter(|value| *value > 0) {
        let upload = info.upload.unwrap_or(0);
        let download = info.download.unwrap_or(0);
        let used = upload.saturating_add(download);
        let percent = ((used as u128) * 100 / (total as u128)) as u64;
        if percent >= 80 {
            let bucket = if percent >= 100 { 10 } else { percent / 10 };
            let period = info
                .expire
                .filter(|value| *value > 0)
                .map(|value| value.to_string())
                .unwrap_or_else(|| (now / DAY_MS).to_string());
            let key = format!("sub-traffic-{hash}-{total}-{period}-{bucket}");
            if percent >= 100 {
                events.push(AlertEvent {
                    key,
                    level: "error".into(),
                    title: "订阅流量已用尽".into(),
                    message: format!(
                        "订阅 {} 已使用 {} / {}（{}%），流量已用尽。",
                        label,
                        format_bytes(used),
                        format_bytes(total),
                        percent
                    ),
                });
            } else {
                events.push(AlertEvent {
                    key,
                    level: "warn".into(),
                    title: "订阅流量即将用尽".into(),
                    message: format!(
                        "订阅 {} 已使用 {} / {}（{}%），请留意剩余流量。",
                        label,
                        format_bytes(used),
                        format_bytes(total),
                        percent
                    ),
                });
            }
        }
    }
    events
}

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
    pub fn validate(&self) -> Result<(), String> {
        if self.webhook_url.len() > ALERT_WEBHOOK_URL_MAX_LEN {
            return Err(format!(
                "Webhook 地址不能超过 {ALERT_WEBHOOK_URL_MAX_LEN} 个字符"
            ));
        }
        if self.webhook_url.is_empty() {
            return Ok(());
        }
        let valid = url::Url::parse(&self.webhook_url)
            .ok()
            .is_some_and(|parsed| {
                matches!(parsed.scheme(), "http" | "https") && parsed.host_str().is_some()
            });
        if !valid {
            return Err("Webhook 地址必须是有效的 http:// 或 https:// 地址".into());
        }
        Ok(())
    }

    pub fn is_enabled(&self) -> bool {
        !self.webhook_url.is_empty()
    }
}

pub struct AlertManager {
    settings: RwLock<AlertSettings>,
    http: Client,
    last_sent: Mutex<HashMap<String, i64>>,
}

impl AlertManager {
    pub fn new(http: Client, settings: AlertSettings) -> Arc<Self> {
        Arc::new(Self {
            settings: RwLock::new(settings.normalized()),
            http,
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

    pub fn is_enabled(&self) -> bool {
        self.settings
            .read()
            .map(|guard| guard.is_enabled())
            .unwrap_or(false)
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

        let res = self
            .http
            .post(&settings.webhook_url)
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
            Client::new(),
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
        assert!(parsed.validate().is_ok());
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
        assert!(settings.validate().is_ok());

        settings.webhook_url = String::new();
        assert!(settings.validate().is_ok(), "留空表示关闭通知");

        settings.webhook_url = "http://127.0.0.1:9000/hook".into();
        assert!(settings.validate().is_ok());

        settings.webhook_url = "ftp://example.com/hook".into();
        assert_eq!(
            settings.validate().unwrap_err(),
            "Webhook 地址必须是有效的 http:// 或 https:// 地址"
        );

        settings.webhook_url = format!("https://example.com/{}", "a".repeat(ALERT_WEBHOOK_URL_MAX_LEN));
        assert_eq!(
            settings.validate().unwrap_err(),
            "Webhook 地址不能超过 2048 个字符"
        );
    }

    fn sample_userinfo(
        upload: Option<u64>,
        download: Option<u64>,
        total: Option<u64>,
        expire: Option<u64>,
    ) -> SubscriptionUserInfo {
        SubscriptionUserInfo {
            upload,
            download,
            total,
            expire,
            raw: String::new(),
        }
    }

    #[test]
    fn subscription_health_alerts_cover_expiry_and_traffic_thresholds() {
        let now = 1_800_000_000_000i64;
        let now_secs = now / 1000;
        let sub_ids = vec!["tok_secret_alpha".to_string()];
        let domains = vec!["sub.example.com".to_string()];

        let expiring = subscription_health_alerts(
            &sub_ids,
            &domains,
            Some(&sample_userinfo(
                Some(1),
                Some(1),
                Some(100),
                Some((now_secs + 3 * 86_400) as u64),
            )),
            now,
        );
        assert_eq!(expiring.len(), 1);
        assert_eq!(expiring[0].level, "warn");
        assert_eq!(expiring[0].title, "订阅即将到期");
        assert!(expiring[0].message.contains("3 天后到期"), "{}", expiring[0].message);
        assert!(expiring[0].key.starts_with("sub-expiring-"));
        assert!(!expiring[0].key.contains("tok_secret_alpha"));
        assert!(!expiring[0].message.contains("tok_secret_alpha"));

        let expired = subscription_health_alerts(
            &sub_ids,
            &domains,
            Some(&sample_userinfo(
                Some(90),
                Some(20),
                Some(100),
                Some((now_secs - 60) as u64),
            )),
            now,
        );
        assert_eq!(expired.len(), 1, "过期订阅不应重复叠加流量告警");
        assert_eq!(expired[0].level, "error");
        assert_eq!(expired[0].title, "订阅已过期");

        let high_traffic = subscription_health_alerts(
            &sub_ids,
            &domains,
            Some(&sample_userinfo(
                Some(0),
                Some(850_000_000_000),
                Some(1_000_000_000_000),
                Some((now_secs + 30 * 86_400) as u64),
            )),
            now,
        );
        assert_eq!(high_traffic.len(), 1);
        assert_eq!(high_traffic[0].level, "warn");
        assert_eq!(high_traffic[0].title, "订阅流量即将用尽");
        assert!(high_traffic[0].message.contains("85%"), "{}", high_traffic[0].message);
        assert!(high_traffic[0].message.contains("791.62 GB"));
        assert!(!high_traffic[0].key.contains("tok_secret_alpha"));
        let again = subscription_health_alerts(
            &sub_ids,
            &domains,
            Some(&sample_userinfo(
                Some(0),
                Some(860_000_000_000),
                Some(1_000_000_000_000),
                Some((now_secs + 30 * 86_400) as u64),
            )),
            now,
        );
        assert_eq!(again[0].key, high_traffic[0].key, "同一档位内去重键保持稳定");

        let used_up = subscription_health_alerts(
            &sub_ids,
            &domains,
            Some(&sample_userinfo(
                Some(1_000_000_000_000),
                Some(0),
                Some(1_000_000_000_000),
                Some((now_secs + 30 * 86_400) as u64),
            )),
            now,
        );
        assert_eq!(used_up.len(), 1);
        assert_eq!(used_up[0].level, "error");
        assert_eq!(used_up[0].title, "订阅流量已用尽");

        let normal = subscription_health_alerts(
            &sub_ids,
            &domains,
            Some(&sample_userinfo(
                Some(100),
                Some(400),
                Some(1000),
                Some((now_secs + 30 * 86_400) as u64),
            )),
            now,
        );
        assert!(normal.is_empty());
        assert!(subscription_health_alerts(&sub_ids, &domains, None, now).is_empty());
    }
}
