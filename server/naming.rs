//! 订阅/配置文件默认命名：品牌与日期时间只在这一处生成。
//!
//! 默认模板为 `{brand}-{date}-{time}`（例如 `Subgate-2026.12.26-21.30.45`），
//! 日期时间按 `Asia/Shanghai` 在每次请求时实时计算，不做持久化。

use chrono::{DateTime, FixedOffset, Utc};

pub const DEFAULT_TEMPLATE: &str = "{brand}-{date}-{time}";
pub const MAX_TEMPLATE_CHARS: usize = 200;
pub const FALLBACK_BRAND: &str = "Subgate";
pub const FALLBACK_STEM: &str = "subscription";

const BRAND_PLACEHOLDER: &str = "{brand}";
const DATE_PLACEHOLDER: &str = "{date}";
const TIME_PLACEHOLDER: &str = "{time}";
const DATE_FORMAT: &str = "%Y.%m.%d";
const TIME_FORMAT: &str = "%H.%M.%S";

pub fn now_shanghai() -> DateTime<FixedOffset> {
    let offset = FixedOffset::east_opt(8 * 3600).expect("UTC+8 offset is valid");
    Utc::now().with_timezone(&offset)
}

/// 去掉控制字符并裁剪长度；空值回落到默认模板。
pub fn sanitize_template(raw: &str) -> String {
    let cleaned: String = raw.chars().filter(|ch| !ch.is_control()).collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        return DEFAULT_TEMPLATE.to_string();
    }
    trimmed.chars().take(MAX_TEMPLATE_CHARS).collect()
}

/// 校验后端保存的模板：只允许 `{brand}` / `{date}` / `{time}`。
pub fn validate_template(raw: &str) -> Result<String, String> {
    let cleaned: String = raw.chars().filter(|ch| !ch.is_control()).collect();
    let trimmed = cleaned.trim();
    if trimmed.chars().count() > MAX_TEMPLATE_CHARS {
        return Err(format!(
            "默认订阅命名不能超过 {MAX_TEMPLATE_CHARS} 个字符"
        ));
    }
    if trimmed.contains('/') || trimmed.contains('\\') {
        return Err("默认订阅命名不能包含路径分隔符".into());
    }
    let rest = trimmed
        .replace(BRAND_PLACEHOLDER, "")
        .replace(DATE_PLACEHOLDER, "")
        .replace(TIME_PLACEHOLDER, "");
    if rest.contains('{') || rest.contains('}') {
        return Err("默认订阅命名仅支持 {brand}、{date} 与 {time} 占位符".into());
    }
    Ok(sanitize_template(trimmed))
}

/// 按模板渲染默认名称：品牌留空时用 Subgate，模板留空时用默认模板。
pub fn render(template: &str, brand: &str, now: DateTime<FixedOffset>) -> String {
    let brand = brand.trim();
    let brand = if brand.is_empty() {
        FALLBACK_BRAND
    } else {
        brand
    };
    let template = if template.trim().is_empty() {
        DEFAULT_TEMPLATE
    } else {
        template
    };
    template
        .replace(BRAND_PLACEHOLDER, brand)
        .replace(DATE_PLACEHOLDER, &now.format(DATE_FORMAT).to_string())
        .replace(TIME_PLACEHOLDER, &now.format(TIME_FORMAT).to_string())
        .trim()
        .to_string()
}

/// 截取可用于 HTTP 头/文件名的 ASCII 片段；无可用字符时返回 None。
pub fn file_stem(name: &str) -> Option<String> {
    let ascii: String = name
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' || ch == '.' {
                ch
            } else {
                '-'
            }
        })
        .collect();
    let trimmed = ascii.trim_matches(|ch| ch == '-' || ch == '.');
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

/// 文件名优先级：自定义名 → 默认名 → `subscription`，再补扩展名。
pub fn profile_filename(name: &str, fallback: &str, ext: &str) -> String {
    let stem = file_stem(name)
        .or_else(|| file_stem(fallback))
        .unwrap_or_else(|| FALLBACK_STEM.to_string());
    format!("{stem}.{}", ext.trim_start_matches('.'))
}

/// `content-disposition` 取值：ASCII 名直接用 `filename`，含中文时附加 RFC 5987 的 `filename*`。
pub fn content_disposition(name: &str) -> String {
    let ascii = file_stem(name).unwrap_or_else(|| FALLBACK_STEM.to_string());
    if name.is_ascii() {
        return format!("attachment; filename=\"{ascii}\"");
    }
    let encoded = percent_encoding::utf8_percent_encode(name, percent_encoding::NON_ALPHANUMERIC).to_string();
    format!("attachment; filename=\"{ascii}\"; filename*=UTF-8''{encoded}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn fixed_now() -> DateTime<FixedOffset> {
        let offset = FixedOffset::east_opt(8 * 3600).unwrap();
        offset.with_ymd_and_hms(2026, 12, 26, 21, 30, 45).unwrap()
    }

    #[test]
    fn renders_brand_date_and_time_with_live_values() {
        assert_eq!(
            render(DEFAULT_TEMPLATE, "Subgate", fixed_now()),
            "Subgate-2026.12.26-21.30.45"
        );
        assert_eq!(
            render("{date}", "", fixed_now()),
            "2026.12.26"
        );
        assert_eq!(render("  ", "  ", fixed_now()), "Subgate-2026.12.26-21.30.45");
        let rendered = render(DEFAULT_TEMPLATE, "Subgate", now_shanghai());
        assert!(rendered.starts_with("Subgate-"));
        assert!(rendered.matches('.').count() >= 4);
    }

    #[test]
    fn template_sanitize_and_validate() {
        assert_eq!(sanitize_template(" \n "), DEFAULT_TEMPLATE);
        assert_eq!(sanitize_template(" {brand}"), "{brand}");
        assert!(validate_template("{brand}-{date}-{time}").is_ok());
        assert_eq!(validate_template(" ").unwrap(), DEFAULT_TEMPLATE);
        assert!(validate_template("{brand}/{date}").is_err());
        assert!(validate_template("{brand}-{unknown}").is_err());
        assert!(validate_template(&"a".repeat(MAX_TEMPLATE_CHARS + 10)).is_err());
    }

    #[test]
    fn file_names_prefer_custom_then_default() {
        assert_eq!(profile_filename("My-Sub", "Subgate-2026.12.26-21.30.45", "yaml"), "My-Sub.yaml");
        assert_eq!(profile_filename("国内聚合", "Subgate-2026.12.26-21.30.45", "json"), "Subgate-2026.12.26-21.30.45.json");
        assert_eq!(profile_filename("", "", "txt"), "subscription.txt");
        assert_eq!(file_stem("  "), None);
    }

    #[test]
    fn content_disposition_keeps_ascii_and_encodes_unicode() {
        assert_eq!(content_disposition("My-Sub.yaml"), "attachment; filename=\"My-Sub.yaml\"");
        let value = content_disposition("我的面板-2026.12.26-21.30.45.yaml");
        assert!(value.contains("filename=\"2026.12.26-21.30.45.yaml\""));
        assert!(value.contains("filename*=UTF-8''"));
    }
}
