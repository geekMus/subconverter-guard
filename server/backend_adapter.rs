use axum::http::{HeaderName, HeaderValue};
use url::form_urlencoded;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BackendAdapterKind {
    #[default]
    Subconverter,
}

impl BackendAdapterKind {
    pub const DEFAULT: Self = Self::Subconverter;

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "" | "subconverter" | "subconverter-compatible" => Some(Self::Subconverter),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Subconverter => "subconverter",
        }
    }

    pub fn adapter(self) -> &'static dyn BackendAdapter {
        static SUBCONVERTER: SubconverterAdapter = SubconverterAdapter;
        match self {
            Self::Subconverter => &SUBCONVERTER,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdapterRequest {
    pub url: String,
    pub headers: Vec<(HeaderName, HeaderValue)>,
}

pub trait BackendAdapter: Send + Sync {
    fn build_proxy_request(
        &self,
        base_url: &str,
        path: &str,
        query_raw: &str,
        token: &str,
    ) -> Result<AdapterRequest, String>;

    fn build_probe_request(&self, base_url: &str) -> Result<AdapterRequest, String>;

    fn parse_probe_response(&self, status: u16, body: &str) -> Result<String, String>;

    fn is_empty_nodes_response(&self, status: u16, body: &[u8]) -> bool;

    fn empty_nodes_retry_limit(&self) -> usize;

    fn empty_nodes_message(&self) -> &'static str;
}

pub struct SubconverterAdapter;

impl BackendAdapter for SubconverterAdapter {
    fn build_proxy_request(
        &self,
        base_url: &str,
        path: &str,
        query_raw: &str,
        token: &str,
    ) -> Result<AdapterRequest, String> {
        let base = base_url.trim_end_matches('/');
        let trimmed = query_raw.trim();
        let mut url = String::with_capacity(
            base.len() + path.len() + trimmed.len() + token.len() + 16,
        );
        url.push_str(base);
        url.push_str(path);
        if token.is_empty() {
            if !trimmed.is_empty() {
                url.push('?');
                url.push_str(trimmed);
            }
            return Ok(AdapterRequest {
                url,
                headers: Vec::new(),
            });
        }
        let mut serializer = form_urlencoded::Serializer::new(String::with_capacity(trimmed.len()));
        for (key, value) in form_urlencoded::parse(trimmed.as_bytes()) {
            if key.eq_ignore_ascii_case("token") {
                continue;
            }
            serializer.append_pair(&key, &value);
        }
        let stripped = serializer.finish();
        url.push('?');
        if !stripped.is_empty() {
            url.push_str(&stripped);
            url.push('&');
        }
        url.push_str("token=");
        for part in form_urlencoded::byte_serialize(token.as_bytes()) {
            url.push_str(part);
        }
        Ok(AdapterRequest {
            url,
            headers: Vec::new(),
        })
    }

    fn build_probe_request(&self, base_url: &str) -> Result<AdapterRequest, String> {
        let base = base_url.trim_end_matches('/');
        if base.is_empty() {
            return Err("backend URL is empty".into());
        }
        Ok(AdapterRequest {
            url: format!("{base}/version"),
            headers: Vec::new(),
        })
    }

    fn parse_probe_response(&self, status: u16, body: &str) -> Result<String, String> {
        let trimmed = body.trim();
        if !(200..300).contains(&status) {
            return Err(format!(
                "HTTP {status}: {}",
                trimmed.chars().take(120).collect::<String>()
            ));
        }
        Ok(if trimmed.is_empty() {
            "unknown".into()
        } else {
            trimmed.to_string()
        })
    }

    fn is_empty_nodes_response(&self, status: u16, body: &[u8]) -> bool {
        status == 400 && String::from_utf8_lossy(body).trim() == self.empty_nodes_message()
    }

    fn empty_nodes_retry_limit(&self) -> usize {
        3
    }

    fn empty_nodes_message(&self) -> &'static str {
        "No nodes were found!"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn proxy_url(base: &str, path: &str, query: &str, token: &str) -> String {
        BackendAdapterKind::Subconverter
            .adapter()
            .build_proxy_request(base, path, query, token)
            .unwrap()
            .url
    }

    #[test]
    fn kind_parsing_defaults_and_rejects_unknown_adapters() {
        assert_eq!(BackendAdapterKind::parse(""), Some(BackendAdapterKind::Subconverter));
        assert_eq!(BackendAdapterKind::parse("SubConverter"), Some(BackendAdapterKind::Subconverter));
        assert_eq!(BackendAdapterKind::parse("subconverter-compatible"), Some(BackendAdapterKind::Subconverter));
        assert_eq!(BackendAdapterKind::parse("clash"), None);
        assert_eq!(BackendAdapterKind::default(), BackendAdapterKind::Subconverter);
        assert_eq!(BackendAdapterKind::Subconverter.as_str(), "subconverter");
    }

    #[test]
    fn upstream_url_injects_backend_token_and_replaces_client_token() {
        assert_eq!(
            proxy_url("http://up.example/", "/sub", "target=clash&url=x", "secret"),
            "http://up.example/sub?target=clash&url=x&token=secret"
        );
        assert_eq!(
            proxy_url("http://up.example", "/sub", "", "secret"),
            "http://up.example/sub?token=secret"
        );
        let replaced = proxy_url(
            "http://up.example",
            "/sub",
            "target=clash&token=client-supplied-token",
            "backend token",
        );
        assert!(!replaced.contains("client-supplied-token"));
        assert!(replaced.ends_with("&token=backend+token"));
        assert_eq!(
            proxy_url("http://up.example", "/sub", "target=clash&token=client", ""),
            "http://up.example/sub?target=clash&token=client"
        );
    }

    #[test]
    fn probe_request_and_response_follow_adapter_contract() {
        let adapter = BackendAdapterKind::Subconverter.adapter();
        let probe = adapter.build_probe_request("http://up.example/").unwrap();
        assert_eq!(probe.url, "http://up.example/version");
        assert!(probe.headers.is_empty());
        assert_eq!(adapter.parse_probe_response(200, " subgate v2026.12.24\n").unwrap(), "subgate v2026.12.24");
        assert_eq!(adapter.parse_probe_response(200, "   ").unwrap(), "unknown");
        assert_eq!(adapter.parse_probe_response(503, "busy").unwrap_err(), "HTTP 503: busy");
    }

    #[test]
    fn identifies_transient_empty_nodes_response() {
        let adapter = BackendAdapterKind::Subconverter.adapter();
        assert!(adapter.is_empty_nodes_response(400, b"No nodes were found!"));
        assert!(adapter.is_empty_nodes_response(400, b" No nodes were found!\n"));
        assert!(!adapter.is_empty_nodes_response(200, b"No nodes were found!"));
        assert!(!adapter.is_empty_nodes_response(400, b"Invalid target!"));
        assert_eq!(adapter.empty_nodes_retry_limit(), 3);
        assert_eq!(adapter.empty_nodes_message(), "No nodes were found!");
    }
}
