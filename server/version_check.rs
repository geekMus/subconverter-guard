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
const GITHUB_RELEASES_API: &str = "https://api.github.com/repos/geekMus/subgate/releases";
const RELEASE_NOTES_MAX_CHARS: usize = 1200;
const RELEASE_TIMEOUT_SECS: u64 = 4;
const USER_AGENT: &str = concat!("Subgate/", env!("SUBGATE_VERSION"));

#[derive(Debug, Clone, Default)]
struct ReleaseSummary {
    title: Option<String>,
    notes: Option<String>,
    url: Option<String>,
    published_at: Option<String>,
}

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

fn normalize_release_notes(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let count = trimmed.chars().count();
    if count <= RELEASE_NOTES_MAX_CHARS {
        return Some(trimmed.to_string());
    }
    let truncated: String = trimmed.chars().take(RELEASE_NOTES_MAX_CHARS).collect();
    Some(format!("{}…", truncated.trim_end()))
}

fn parse_release_summary(payload: &Value) -> Option<ReleaseSummary> {
    let title = payload
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string);
    let notes = payload
        .get("body")
        .and_then(Value::as_str)
        .and_then(normalize_release_notes);
    let url = payload
        .get("html_url")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| value.starts_with("https://"))
        .map(str::to_string);
    let published_at = payload
        .get("published_at")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string);
    if title.is_none() && notes.is_none() && url.is_none() {
        return None;
    }
    Some(ReleaseSummary {
        title,
        notes,
        url,
        published_at,
    })
}

async fn fetch_release_json(
    client: &reqwest::Client,
    url: &str,
    github_token: Option<&str>,
) -> Option<Value> {
    let mut req = client
        .get(url)
        .header("Accept", "application/vnd.github+json")
        .header("User-Agent", USER_AGENT)
        .timeout(Duration::from_secs(RELEASE_TIMEOUT_SECS));
    if let Some(token) = github_token.filter(|value| !value.is_empty()) {
        req = req.bearer_auth(token);
    }
    let res = req.send().await.ok()?;
    if !res.status().is_success() {
        return None;
    }
    res.json::<Value>().await.ok()
}

/// 最佳努力读取 Release Notes 摘要：失败静默返回 None，绝不影响 GHCR 版本检查结果。
async fn fetch_release_summary(
    client: &reqwest::Client,
    tag: Option<&str>,
    github_token: Option<&str>,
) -> Option<ReleaseSummary> {
    if let Some(tag) = tag.map(str::trim).filter(|value| !value.is_empty()) {
        let bare = tag.trim_start_matches('v');
        let candidates = [
            format!("{GITHUB_RELEASES_API}/tags/{bare}"),
            format!("{GITHUB_RELEASES_API}/tags/v{bare}"),
        ];
        for url in candidates {
            if let Some(payload) = fetch_release_json(client, &url, github_token).await
                && let Some(summary) = parse_release_summary(&payload)
            {
                return Some(summary);
            }
        }
    }
    let latest_url = format!("{GITHUB_RELEASES_API}/latest");
    fetch_release_json(client, &latest_url, github_token)
        .await
        .and_then(|payload| parse_release_summary(&payload))
}

fn build_payload_with_release(
    current: &str,
    latest: Option<String>,
    error: Option<String>,
    release: Option<ReleaseSummary>,
) -> Value {
    let update_available = latest
        .as_deref()
        .and_then(parse_version_tuple)
        .zip(parse_version_tuple(current))
        .is_some_and(|(latest_tuple, current_tuple)| latest_tuple > current_tuple);
    let release = release.unwrap_or_default();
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
        "commit": env!("SUBGATE_BUILD_COMMIT"),
        "branch": env!("SUBGATE_BUILD_BRANCH"),
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "releaseTitle": release.title,
        "releaseNotes": release.notes,
        "releaseUrl": release.url,
        "publishedAt": release.published_at,
    })
}

#[cfg(test)]
fn build_payload(current: &str, latest: Option<String>, error: Option<String>) -> Value {
    build_payload_with_release(current, latest, error, None)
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
    let http = state.http.current();
    let github_token = state.star.active_github_token();
    match fetch_ghcr_tags(&http).await {
        Ok(tags) => {
            let latest = latest_release_tag(&tags);
            if latest.is_none() {
                return build_payload_with_release(
                    &current,
                    None,
                    Some("镜像仓库中未找到日期版本标签".into()),
                    None,
                );
            }
            let release =
                fetch_release_summary(&http, latest.as_deref(), github_token.as_deref()).await;
            build_payload_with_release(&current, latest, None, release)
        }
        Err(err) => build_payload_with_release(&current, None, Some(err), None),
    }
}

pub async fn check_version_handler(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Some(r) = crate::admin::require_auth(&headers, &state) {
        return r;
    }
    let payload = fetch_version_check(&state).await;
    (StatusCode::OK, Json(payload)).into_response()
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
        assert_eq!(dev_ahead["commit"], env!("SUBGATE_BUILD_COMMIT"));
        assert_eq!(dev_ahead["branch"], env!("SUBGATE_BUILD_BRANCH"));
        assert_eq!(dev_ahead["os"], std::env::consts::OS);
        assert_eq!(dev_ahead["arch"], std::env::consts::ARCH);
    }

    #[test]
    fn release_notes_normalize_and_truncate() {
        assert_eq!(normalize_release_notes("   \n  "), None);
        assert_eq!(
            normalize_release_notes("  - fix: one  ").as_deref(),
            Some("- fix: one")
        );
        let long = "a".repeat(RELEASE_NOTES_MAX_CHARS + 50);
        let truncated = normalize_release_notes(&long).unwrap();
        assert!(truncated.ends_with('…'));
        assert_eq!(truncated.chars().count(), RELEASE_NOTES_MAX_CHARS + 1);
    }

    #[test]
    fn release_summary_parses_fields_safely() {
        let payload = json!({
            "name": "2026.12.26",
            "body": "### Highlights\n- Improved Star verification",
            "html_url": "https://github.com/geekMus/subgate/releases/tag/2026.12.26",
            "published_at": "2026-12-26T00:00:00Z"
        });
        let summary = parse_release_summary(&payload).unwrap();
        assert_eq!(summary.title.as_deref(), Some("2026.12.26"));
        assert!(summary.notes.unwrap().contains("Improved Star verification"));
        assert_eq!(
            summary.url.as_deref(),
            Some("https://github.com/geekMus/subgate/releases/tag/2026.12.26")
        );
        assert!(parse_release_summary(&json!({ "html_url": "javascript:alert(1)" })).is_none());
    }
}
