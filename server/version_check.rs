use std::time::Duration;

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::{json, Value};

use crate::app::AppState;
use crate::db::now_ms;

const REPO_URL: &str = "https://github.com/geekMus/subgate";
const IMAGE_URL: &str = "https://github.com/geekMus/subgate/pkgs/container/subgate";
const IMAGE_NAME: &str = "ghcr.io/geekmus/subgate";
const GHCR_TOKEN_URL: &str =
    "https://ghcr.io/token?service=ghcr.io&scope=repository:geekmus/subgate:pull";
const GHCR_TAGS_URL: &str = "https://ghcr.io/v2/geekmus/subgate/tags/list?n=1000";

fn parse_version_tuple(raw: &str) -> Option<[u64; 4]> {
    let trimmed = raw.trim().trim_start_matches('v');
    let core = trimmed.split(['+', '-']).next().unwrap_or("");
    let parts: Vec<&str> = core.split('.').collect();
    if parts.len() != 3 && parts.len() != 4 {
        return None;
    }
    if parts.iter().any(|part| part.is_empty() || !part.chars().all(|ch| ch.is_ascii_digit())) {
        return None;
    }
    let mut values = [0u64; 4];
    for (index, part) in parts.iter().enumerate() {
        if index < 3 && part.len() != [4, 2, 2][index] {
            return None;
        }
        if index == 3 && (part.starts_with('0') || part.parse::<u64>().ok()? == 0) {
            return None;
        }
        values[index] = part.parse::<u64>().ok()?;
    }
    Some(values)
}

fn latest_release_tag(tags: &[String]) -> Option<String> {
    tags.iter()
        .filter(|tag| parse_version_tuple(tag).is_some())
        .max_by_key(|tag| parse_version_tuple(tag))
        .cloned()
}

fn build_payload(current: &str, latest: Option<String>, error: Option<String>) -> Value {
    let update_available = latest
        .as_deref()
        .and_then(parse_version_tuple)
        .zip(parse_version_tuple(current))
        .is_some_and(|(latest_tuple, current_tuple)| latest_tuple > current_tuple);
    json!({
        "ok": error.is_none(),
        "current": current,
        "latest": latest,
        "updateAvailable": update_available,
        "checkedAt": now_ms(),
        "repoUrl": REPO_URL,
        "image": IMAGE_NAME,
        "imageUrl": IMAGE_URL,
        "source": "ghcr",
        "error": error,
    })
}

async fn fetch_ghcr_tags(client: &reqwest::Client) -> Result<Vec<String>, String> {
    let token_response = client
        .get(GHCR_TOKEN_URL)
        .timeout(Duration::from_secs(5))
        .send()
        .await
        .map_err(|err| format!("无法连接更新服务：{}", err.without_url()))?;
    if !token_response.status().is_success() {
        return Err(format!("无法获取镜像仓库凭据：HTTP {}", token_response.status().as_u16()));
    }
    let token_json: Value = token_response
        .json()
        .await
        .map_err(|_| "镜像仓库凭据响应格式无效".to_string())?;
    let token = token_json
        .get("token")
        .and_then(Value::as_str)
        .or_else(|| token_json.get("access_token").and_then(Value::as_str))
        .filter(|value| !value.is_empty())
        .ok_or_else(|| "镜像仓库凭据为空".to_string())?;
    let tags_response = client
        .get(GHCR_TAGS_URL)
        .bearer_auth(token)
        .timeout(Duration::from_secs(5))
        .send()
        .await
        .map_err(|err| format!("无法读取版本标签：{}", err.without_url()))?;
    if !tags_response.status().is_success() {
        return Err(format!("无法读取版本标签：HTTP {}", tags_response.status().as_u16()));
    }
    let payload: Value = tags_response
        .json()
        .await
        .map_err(|_| "版本标签响应格式无效".to_string())?;
    Ok(payload
        .get("tags")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default())
}

pub async fn fetch_version_check(state: &AppState) -> Value {
    let current = env!("SUBGATE_VERSION").to_string();
    match fetch_ghcr_tags(&state.http).await {
        Ok(tags) => {
            let latest = latest_release_tag(&tags);
            if latest.is_none() {
                return build_payload(&current, None, Some("镜像仓库中未找到日期版本标签".into()));
            }
            build_payload(&current, latest, None)
        }
        Err(err) => build_payload(&current, None, Some(err)),
    }
}

pub async fn check_version_handler(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Some(r) = crate::admin::require_auth(&headers, &state) {
        return r;
    }
    let payload = fetch_version_check(&state).await;
    let status = if payload["ok"].as_bool().unwrap_or(false) {
        StatusCode::OK
    } else {
        StatusCode::OK
    };
    (status, Json(payload)).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_tuples_compare_dates_and_sequence_numbers() {
        assert_eq!(parse_version_tuple("2026.12.21"), Some([2026, 12, 21, 0]));
        assert_eq!(parse_version_tuple("v2026.12.21.5"), Some([2026, 12, 21, 5]));
        assert_eq!(parse_version_tuple("2026.12.21+dev"), Some([2026, 12, 21, 0]));
        assert_eq!(parse_version_tuple("2026.12.21.0"), None);
        assert_eq!(parse_version_tuple("main"), None);
        assert!(parse_version_tuple("2026.12.21.5") > parse_version_tuple("2026.12.21"));
        assert!(parse_version_tuple("2026.12.21") > parse_version_tuple("2026.12.20.30"));
    }

    #[test]
    fn latest_tag_ignores_non_release_labels() {
        let tags = vec![
            "main".into(),
            "latest".into(),
            "2026.12.20.30".into(),
            "2026.12.20".into(),
            "2026.12.21.1".into(),
            "2026.9.99".into(),
        ];
        assert_eq!(latest_release_tag(&tags), Some("2026.12.21.1".into()));
    }

    #[test]
    fn payload_marks_newer_release_as_update_available() {
        let newer = build_payload("2026.12.20.20", Some("2026.12.20.30".into()), None);
        assert_eq!(newer["updateAvailable"], true);
        assert_eq!(newer["ok"], true);
        let dev_ahead = build_payload("2026.12.21+dev", Some("2026.12.20.30".into()), None);
        assert_eq!(dev_ahead["updateAvailable"], false);
        assert_eq!(dev_ahead["repoUrl"], REPO_URL);
    }
}
