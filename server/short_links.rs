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

/// 内部标记头：网关转发到后端或网关代拉订阅时附加，后端抓取订阅若指回本站
/// 会把该请求头带回公网入口，入口据此拒绝嵌套调用。
pub const SUBGATE_HOP_HEADER: &str = "x-subgate-hop";

fn normalize_host(raw: &str) -> String {
    raw.trim().trim_matches(['[', ']']).to_ascii_lowercase()
}

fn authority_with_port(host: &str, port: Option<u16>) -> Option<String> {
    let host = normalize_host(host);
    if host.is_empty() {
        return None;
    }
    match port {
        Some(80) | Some(443) | None => Some(host),
        Some(p) => Some(format!("{host}:{p}")),
    }
}

fn authority_from_url(raw: &str) -> Option<String> {
    let parsed = Url::parse(raw.trim()).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return None;
    }
    let host = parsed.host_str()?;
    match parsed.port() {
        Some(port) => authority_with_port(host, Some(port)),
        None => Some(normalize_host(host)),
    }
}

fn authority_from_host_header(raw: &str) -> Option<String> {
    let value = raw.split(',').next()?.trim().to_ascii_lowercase();
    if value.is_empty() {
        return None;
    }
    let (host, port) = if let Some(rest) = value.strip_prefix('[') {
        let (host, tail) = rest.split_once(']')?;
        let port = tail.strip_prefix(':').and_then(|p| p.parse::<u16>().ok());
        (host.to_string(), port)
    } else if let Some((host, port_raw)) = value.rsplit_once(':')
        && !host.is_empty()
        && !port_raw.is_empty()
        && port_raw.chars().all(|c| c.is_ascii_digit())
    {
        (host.to_string(), port_raw.parse::<u16>().ok())
    } else {
        (value, None)
    };
    let host = normalize_host(&host);
    if host.is_empty() {
        None
    } else if matches!(port, Some(80) | Some(443) | None) {
        Some(host)
    } else {
        Some(format!("{host}:{}", port.unwrap()))
    }
}

/// 收集当前站点可能被用作“订阅源”的自身授权地址（host 或 host:port）。
pub fn own_gateway_authorities(
    headers: &axum::http::HeaderMap,
    settings: &crate::models::RuntimeSettings,
    bind_host: Option<&str>,
    bind_port: Option<u16>,
) -> Vec<String> {
    let mut out = Vec::new();
    let mut push = |value: Option<String>| {
        if let Some(value) = value
            && !out.contains(&value)
        {
            out.push(value);
        }
    };
    if let Some(host) = headers.get("host").and_then(|v| v.to_str().ok()) {
        push(authority_from_host_header(host));
    }
    if settings.trust_proxy
        && let Some(forwarded) = headers.get("x-forwarded-host").and_then(|v| v.to_str().ok())
    {
        push(authority_from_host_header(forwarded));
    }
    push(authority_from_url(&settings.short_link_public_base_url));
    push(authority_from_url(&settings.node_mask_public_base_url));
    if let Some(port) = bind_port {
        push(authority_with_port("127.0.0.1", Some(port)));
        push(authority_with_port("localhost", Some(port)));
        push(authority_with_port("::1", Some(port)));
        if let Some(host) = bind_host.map(str::trim).filter(|h| {
            !h.is_empty() && !matches!(*h, "0.0.0.0" | "::" | "[::]")
        }) {
            push(authority_with_port(host, Some(port)));
        }
    }
    out
}

fn is_self_referential_path(path: &str) -> bool {
    let trimmed = path.trim();
    let starts = |prefix: &str| {
        trimmed
            .as_bytes()
            .get(..prefix.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(prefix.as_bytes()))
    };
    trimmed.eq_ignore_ascii_case("/sub")
        || starts("/d/")
        || starts("/__sg/f/")
        || trimmed.eq_ignore_ascii_case("/sub2clashr")
        || trimmed.eq_ignore_ascii_case("/surge2clash")
        || trimmed.eq_ignore_ascii_case("/convert")
}

fn decode_source_query_cow(value: &str) -> std::borrow::Cow<'_, str> {
    if value.contains("://") || value.starts_with("data:") {
        return std::borrow::Cow::Borrowed(value);
    }
    let decoded = percent_encoding::percent_decode_str(value).decode_utf8_lossy();
    if decoded.contains("://") || decoded.starts_with("data:") {
        decoded
    } else {
        std::borrow::Cow::Borrowed(value)
    }
}

/// 判断查询参数中的 url / config 是否指向本站转换入口（短链、/sub、脱敏回调等）。
/// 返回 Some(错误提示) 表示应当拒绝。
fn find_self_referential_with(
    query_raw: &str,
    mut build_authorities: impl FnMut() -> Vec<String>,
) -> Option<&'static str> {
    const MESSAGE: &str = "订阅地址不能填写本站转换链接或短链，请直接填写原始订阅地址";
    let mut cached_authorities: Option<Vec<String>> = None;
    for (key, value) in url::form_urlencoded::parse(query_raw.as_bytes()) {
        let is_url_key = key.eq_ignore_ascii_case("url");
        if !is_url_key && !key.eq_ignore_ascii_case("config") {
            continue;
        }
        let decoded = decode_source_query_cow(&value);
        for part in decoded.split('|') {
            let part = part.trim();
            if part.is_empty() {
                continue;
            }
            let source = if is_url_key {
                if let Some(rest) = part.strip_prefix("tag:") {
                    if let Some((_, link)) = rest.split_once(',') {
                        link.trim()
                    } else {
                        part
                    }
                } else {
                    part
                }
            } else {
                part
            };
            if source.is_empty() || source.starts_with("data:") {
                continue;
            }
            if source.starts_with("/d/")
                || source == "/sub"
                || source.starts_with("/sub?")
                || source.starts_with("/__sg/f/")
            {
                return Some(MESSAGE);
            }
            let Ok(parsed) = Url::parse(source) else {
                continue;
            };
            if !matches!(parsed.scheme(), "http" | "https") {
                continue;
            }
            if !is_self_referential_path(parsed.path()) {
                continue;
            }
            let Some(host) = parsed.host_str() else {
                continue;
            };
            let authority = authority_with_port(host, parsed.port());
            if let Some(authority) = authority {
                if cached_authorities.is_none() {
                    cached_authorities = Some(build_authorities());
                }
                if cached_authorities
                    .as_ref()
                    .is_some_and(|own| own.iter().any(|item| item == &authority))
                {
                    return Some(MESSAGE);
                }
            }
        }
    }
    None
}

pub fn find_self_referential_source(
    query_raw: &str,
    own_authorities: &[String],
) -> Option<&'static str> {
    let mut cached: Option<&[String]> = Some(own_authorities);
    find_self_referential_with(query_raw, || {
        cached.take().unwrap_or_default().to_vec()
    })
}

/// 请求热路径版本：仅当查询参数中确实出现指向本站路径的绝对地址时才构建自身授权列表。
pub fn find_self_referential_source_request(
    query_raw: &str,
    headers: &axum::http::HeaderMap,
    settings: &crate::models::RuntimeSettings,
    bind_host: Option<&str>,
    bind_port: Option<u16>,
) -> Option<&'static str> {
    find_self_referential_with(query_raw, || {
        own_gateway_authorities(headers, settings, bind_host, bind_port)
    })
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

    #[test]
    fn self_referential_subscription_sources_are_rejected() {
        let own = vec!["sub.example.com".to_string(), "127.0.0.1:27100".to_string()];
        for bad in [
            "target=clash&url=https%3A%2F%2Fsub.example.com%2Fd%2Fabc12345",
            "target=clash&url=http%3A%2F%2F127.0.0.1%3A27100%2Fsub%3Ftarget%3Dclash%26url%3Dx",
            "target=clash&url=https%3A%2F%2Fsub.example.com%2F__sg%2Ff%2Ftoken",
            "target=clash&url=https%3A%2F%2Fprovider.example.com%2Fapi%7Ctag%3AHK%2Chttps%3A%2F%2Fsub.example.com%2Fd%2Fabc",
            "target=clash&url=%2Fd%2Fabc12345",
            "target=clash&url=https%3A%2F%2Fprovider.example.com%2Fsub&config=https%3A%2F%2Fsub.example.com%2Fsub%3Fx%3D1",
        ] {
            assert!(
                find_self_referential_source(bad, &own).is_some(),
                "should reject {bad}"
            );
        }
        for ok in [
            "target=clash&url=https%3A%2F%2Fprovider.example.com%2Fsub%3Ftoken%3Dabc",
            "target=clash&url=https%3A%2F%2Fprovider.example.com%2Fd%2Fabc",
            "target=clash&url=https%3A%2F%2Fsub.example.com%2Fapi%2Fv1%2Fsubscribe%3Ftoken%3Dabc",
            "target=clash&url=https%3A%2F%2Fsub.example.com%3A8443%2Fd%2Fabc",
            "target=clash&url=data%3Atext%2Fplain%3Bbase64%2CAAAA",
        ] {
            assert!(
                find_self_referential_source(ok, &own).is_none(),
                "should allow {ok}"
            );
        }
        let mut headers = axum::http::HeaderMap::new();
        headers.insert("host", axum::http::HeaderValue::from_static("Sub.Example.com"));
        let settings = crate::models::RuntimeSettings::default();
        let authorities = own_gateway_authorities(&headers, &settings, Some("0.0.0.0"), Some(27100));
        assert!(authorities.contains(&"sub.example.com".to_string()));
        assert!(authorities.contains(&"127.0.0.1:27100".to_string()));
    }
}
