use url::Url;

use crate::db::GuardDatabase;
use crate::models::ShortLinkRecord;

pub const SHORT_LINK_DAY_MS: i64 = 86_400_000;
pub const SHORT_LINK_MAX_TTL_DAYS: i64 = 3650;
const SHORT_LINK_TARGET_MAX_LEN: usize = 8_192;
const SHORT_LINK_NOTE_MAX_CHARS: usize = 80;
const SHORT_LINK_CODE_LEN: usize = 8;
// Unambiguous lowercase alphabet (no 0/o, 1/l/i).
const CODE_ALPHABET: &[u8] = b"23456789abcdefghjkmnpqrstuvwxyz";

const ALLOWED_SHORT_LINK_PARAMS: &[&str] = &[
    "target",
    "url",
    "config",
    "exclude",
    "include",
    "filename",
    "rename",
    "interval",
    "dev_id",
    "append_type",
    "tls13",
    "sort",
    "emoji",
    "list",
    "udp",
    "xudp",
    "tfo",
    "expand",
    "new_name",
    "scv",
    "fdn",
    "surge.doh",
    "clash.doh",
    "singbox.ipv6",
    "ver",
    "insert",
];

fn generate_random_code() -> String {
    use rand::Rng;
    let mut rng = rand::rng();
    loop {
        let mut bytes = [0u8; 16];
        rng.fill_bytes(&mut bytes);
        let mut out = String::with_capacity(SHORT_LINK_CODE_LEN);
        for byte in bytes {
            // 31 * 8 = 248: reject the star-biased tail so every character is uniform.
            if byte >= 248 {
                continue;
            }
            out.push(CODE_ALPHABET[(byte % CODE_ALPHABET.len() as u8) as usize] as char);
            if out.len() == SHORT_LINK_CODE_LEN {
                return out;
            }
        }
    }
}

pub fn normalize_ttl_days(raw: Option<i64>, default_days: i64) -> Result<i64, String> {
    let fallback = default_days.clamp(1, SHORT_LINK_MAX_TTL_DAYS);
    match raw {
        None => Ok(fallback),
        Some(days) if (1..=SHORT_LINK_MAX_TTL_DAYS).contains(&days) => Ok(days),
        Some(_) => Err(format!(
            "有效期需在 1-{SHORT_LINK_MAX_TTL_DAYS} 天之间"
        )),
    }
}

pub fn short_link_expiry(now: i64, ttl_days: i64) -> i64 {
    now.saturating_add(ttl_days.clamp(1, SHORT_LINK_MAX_TTL_DAYS).saturating_mul(SHORT_LINK_DAY_MS))
}

pub fn sanitize_short_link_note(raw: Option<&str>) -> String {
    let cleaned: String = raw
        .unwrap_or("")
        .chars()
        .filter(|ch| !ch.is_control())
        .collect();
    cleaned
        .trim()
        .chars()
        .take(SHORT_LINK_NOTE_MAX_CHARS)
        .collect::<String>()
        .trim()
        .to_string()
}

pub fn validate_short_link_code(raw: &str) -> Result<String, String> {
    let code = raw.trim().to_ascii_lowercase();
    if !(3..=32).contains(&code.len()) {
        return Err("自定义短码长度需为 3-32 个字符".into());
    }
    if !code
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    {
        return Err("自定义短码只能包含小写字母、数字和短横线".into());
    }
    if code.starts_with('-') || code.ends_with('-') {
        return Err("自定义短码不能以短横线开头或结尾".into());
    }
    Ok(code)
}

/// Normalize a public /d/<code> path segment to the stored lowercase form.
pub fn normalize_lookup_code(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if !(1..=64).contains(&trimmed.len()) {
        return None;
    }
    if !trimmed
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    {
        return None;
    }
    Some(trimmed.to_ascii_lowercase())
}

pub fn generate_short_link_code() -> String {
    generate_random_code()
}

/// Validate and canonicalize a short link target. Only same-site conversion
/// paths (/sub?...) are accepted; absolute URLs are reduced to their path/query
/// so short links can never become open redirects or target admin endpoints.
pub fn normalize_short_link_target(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("转换链接不能为空".into());
    }
    if trimmed.len() > SHORT_LINK_TARGET_MAX_LEN {
        return Err(format!(
            "转换链接过长（最多 {SHORT_LINK_TARGET_MAX_LEN} 个字符）"
        ));
    }
    if trimmed
        .chars()
        .any(|ch| ch.is_control() || ch.is_whitespace())
        || trimmed.contains('#')
    {
        return Err("转换链接包含不允许的空白或片段".into());
    }

    let (path, query) = if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        let parsed = Url::parse(trimmed).map_err(|_| "转换链接格式不正确".to_string())?;
        if parsed.fragment().is_some() {
            return Err("转换链接不能包含 # 片段".into());
        }
        if parsed.path() != "/sub" {
            return Err("仅支持保存本站 /sub 转换链接".into());
        }
        (
            parsed.path().to_string(),
            parsed.query().unwrap_or("").to_string(),
        )
    } else if trimmed.starts_with('/') && !trimmed.starts_with("//") {
        let Some((path, query)) = trimmed.split_once('?') else {
            return Err("转换链接里没有查询参数".into());
        };
        (path.to_string(), query.to_string())
    } else {
        return Err("请输入 /sub?... 格式的转换链接".into());
    };

    if path != "/sub" {
        return Err("仅支持保存本站 /sub 转换链接".into());
    }
    if query.is_empty() {
        return Err("转换链接里没有查询参数".into());
    }

    let mut has_target = false;
    let mut has_url = false;
    for (key, value) in url::form_urlencoded::parse(query.as_bytes()) {
        let lower_key = key.to_ascii_lowercase();
        if !ALLOWED_SHORT_LINK_PARAMS.contains(&lower_key.as_str()) {
            return Err(format!("转换链接包含不支持的参数：{key}"));
        }
        if key.chars().any(|ch| ch.is_control())
            || value.chars().any(|ch| ch.is_control())
        {
            return Err("转换链接参数包含非法控制字符".into());
        }
        match lower_key.as_str() {
            "target" => {
                if value.trim().is_empty() {
                    return Err("转换链接缺少 target 参数".into());
                }
                if !value.trim().bytes().all(|b| {
                    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'+')
                }) {
                    return Err("目标格式 target 格式不正确".into());
                }
                has_target = true;
            }
            "url" => {
                if !value.split('|').any(|part| !part.trim().is_empty()) {
                    return Err("转换链接缺少 url 参数".into());
                }
                has_url = true;
            }
            _ => {}
        }
    }
    if !has_target || !has_url {
        return Err("转换链接必须包含 target 和 url 参数".into());
    }

    let normalized = format!("/sub?{query}");
    if normalized.len() > SHORT_LINK_TARGET_MAX_LEN {
        return Err("转换链接过长".into());
    }
    Ok(normalized)
}

/// Split a normalized target path into (path, query). Callers always pass the
/// output of normalize_short_link_target (or a previously stored value).
pub fn split_target_path(target_path: &str) -> (&str, &str) {
    target_path
        .split_once('?')
        .unwrap_or((target_path, ""))
}

/// Optional public base URL used by the admin console when copying full short
/// links. Empty means relative paths are copied instead.
pub fn normalize_public_base_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    if trimmed.len() > 512 {
        return Err("公开访问地址过长（最多 512 个字符）".into());
    }
    if !(trimmed.starts_with("http://") || trimmed.starts_with("https://")) {
        return Err("公开访问地址必须以 http:// 或 https:// 开头".into());
    }
    let parsed = Url::parse(trimmed).map_err(|_| "公开访问地址格式不正确".to_string())?;
    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return Err("公开访问地址仅支持 http/https".into());
    }
    if parsed.host_str().is_none() {
        return Err("公开访问地址缺少主机名".into());
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("公开访问地址不能包含账号或密码".into());
    }
    if parsed.query().is_some() || parsed.fragment().is_some() {
        return Err("公开访问地址不能包含查询参数或片段".into());
    }
    if parsed.path() != "/" && !parsed.path().is_empty() {
        return Err("公开访问地址仅填写协议、域名和端口，不要带路径".into());
    }
    Ok(parsed.as_str().trim_end_matches('/').to_string())
}

#[derive(Debug)]
pub enum CreateShortLinkError {
    Invalid(String),
    Conflict(String),
    Database(String),
}

/// Shared creation path for both admin and public handlers. The target is
/// validated here so no handler can persist a non-/sub destination.
pub fn create_short_link_record(
    db: &GuardDatabase,
    target_path: &str,
    custom_code: Option<&str>,
    note: Option<&str>,
    ttl_days: Option<i64>,
    default_ttl_days: i64,
    now: i64,
) -> Result<ShortLinkRecord, CreateShortLinkError> {
    let target = normalize_short_link_target(target_path).map_err(CreateShortLinkError::Invalid)?;
    let ttl = normalize_ttl_days(ttl_days, default_ttl_days).map_err(CreateShortLinkError::Invalid)?;
    let note = sanitize_short_link_note(note);
    let code = match custom_code.map(str::trim).filter(|value| !value.is_empty()) {
        Some(raw) => {
            let code = validate_short_link_code(raw).map_err(CreateShortLinkError::Invalid)?;
            if db
                .get_short_link_by_code(&code)
                .map_err(|e| CreateShortLinkError::Database(e.to_string()))?
                .is_some()
            {
                return Err(CreateShortLinkError::Conflict("这个短码已经被占用，请换一个".into()));
            }
            code
        }
        None => {
            let mut picked = None;
            for _ in 0..8 {
                let candidate = generate_short_link_code();
                if db
                    .get_short_link_by_code(&candidate)
                    .map_err(|e| CreateShortLinkError::Database(e.to_string()))?
                    .is_none()
                {
                    picked = Some(candidate);
                    break;
                }
            }
            picked.ok_or_else(|| {
                CreateShortLinkError::Conflict("短码生成冲突，请重试".into())
            })?
        }
    };
    let expires_at = short_link_expiry(now, ttl);
    db.insert_short_link(&code, &target, &note, ttl, expires_at, now)
        .map_err(|e| CreateShortLinkError::Database(e.to_string()))
}

/// Public short link generation: return the existing active short link for
/// the same normalized /sub target when present, otherwise create one with a
/// fresh random code and the configured default TTL.
pub fn create_or_reuse_public_short_link(
    db: &GuardDatabase,
    target_path: &str,
    default_ttl_days: i64,
    now: i64,
) -> Result<(ShortLinkRecord, bool), CreateShortLinkError> {
    let target = normalize_short_link_target(target_path).map_err(CreateShortLinkError::Invalid)?;
    let ttl = normalize_ttl_days(None, default_ttl_days).map_err(CreateShortLinkError::Invalid)?;
    let expires_at = short_link_expiry(now, ttl);
    for _ in 0..8 {
        let code = generate_short_link_code();
        if let Some(found) = db
            .reuse_or_insert_public_short_link(&code, &target, ttl, expires_at, now)
            .map_err(|e| CreateShortLinkError::Database(e.to_string()))?
        {
            return Ok(found);
        }
    }
    Err(CreateShortLinkError::Conflict(
        "短码生成冲突，请重试".into(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn target_validation_accepts_relative_and_absolute_sub_links() {
        let path = normalize_short_link_target(
            "/sub?target=clash&url=https%3A%2F%2Fexample.com%2Fsub%3Ftoken%3Dabc&emoji=true",
        )
        .unwrap();
        assert_eq!(
            path,
            "/sub?target=clash&url=https%3A%2F%2Fexample.com%2Fsub%3Ftoken%3Dabc&emoji=true"
        );
        let normalized = normalize_short_link_target(
            "https://sub.example.com/sub?target=clash&url=https%3A%2F%2Fexample.com%2Fsub&config=https%3A%2F%2Fexample.com%2Frule.ini",
        )
        .unwrap();
        assert!(normalized.starts_with("/sub?target=clash&url="));
        assert!(!normalized.contains("sub.example.com"));
    }

    #[test]
    fn target_validation_rejects_open_redirect_and_admin_paths() {
        for bad in [
            "/admin",
            "https://evil.example/admin?x=1",
            "//evil.example/sub?target=clash&url=x",
            "/sub2clashr?target=clash&url=x",
            "/sub?target=clash",
            "/sub?url=https%3A%2F%2Fexample.com",
            "/sub?target=clash&url=x&next=https%3A%2F%2Fevil.example",
            "/sub?target=clash&url=x#frag",
            "/sub?target=clash&url=x%0Ainjected",
            "/sub?target=../admin&url=x",
        ] {
            assert!(
                normalize_short_link_target(bad).is_err(),
                "should reject {bad}"
            );
        }
    }

    #[test]
    fn codes_and_notes_are_normalized() {
        let code = generate_short_link_code();
        assert_eq!(code.len(), SHORT_LINK_CODE_LEN);
        assert!(code.bytes().all(|b| CODE_ALPHABET.contains(&b)));
        assert_eq!(validate_short_link_code("  My-Link  ").unwrap(), "my-link");
        assert!(validate_short_link_code("ab").is_err());
        assert!(validate_short_link_code("-bad").is_err());
        assert!(validate_short_link_code("has_underscore").is_err());
        assert_eq!(normalize_lookup_code("ABC-123").unwrap(), "abc-123");
        assert!(normalize_lookup_code("abc/def").is_none());
    }

    #[test]
    fn ttl_and_public_base_url_are_validated() {
        assert_eq!(normalize_ttl_days(None, 90).unwrap(), 90);
        assert_eq!(normalize_ttl_days(Some(1), 90).unwrap(), 1);
        assert!(normalize_ttl_days(Some(0), 90).is_err());
        assert!(normalize_ttl_days(Some(3651), 90).is_err());
        assert_eq!(
            normalize_public_base_url("https://Sub.Example.com/").unwrap(),
            "https://sub.example.com"
        );
        assert_eq!(
            normalize_public_base_url("http://127.0.0.1:27100").unwrap(),
            "http://127.0.0.1:27100"
        );
        assert!(normalize_public_base_url("https://example.com/app").is_err());
        assert!(normalize_public_base_url("ftp://example.com").is_err());
    }
}
