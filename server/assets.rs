use std::borrow::Cow;
use std::collections::HashMap;
use std::io::Write;
use std::sync::{Mutex, OnceLock};

use bytes::Bytes;

use axum::body::Body;
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::Response;
use flate2::Compression;
use flate2::write::GzEncoder;
use rust_embed::Embed;

#[derive(Embed)]
#[folder = "$CARGO_MANIFEST_DIR/dist/web"]
struct WebAssets;

#[derive(Embed)]
#[folder = "$CARGO_MANIFEST_DIR/dist/public"]
struct PublicAssets;

static GZIP_CACHE: OnceLock<Mutex<HashMap<String, Bytes>>> = OnceLock::new();

fn embedded_bytes(file: rust_embed::EmbeddedFile) -> Bytes {
    match file.data {
        Cow::Borrowed(bytes) => Bytes::from_static(bytes),
        Cow::Owned(bytes) => Bytes::from(bytes),
    }
}

fn is_compressible(rel: &str) -> bool {
    matches!(
        rel.rsplit('.').next().unwrap_or(""),
        "html" | "js" | "css" | "svg" | "json" | "txt" | "xml"
    )
}

fn gzip_bytes(raw: &[u8]) -> Option<Vec<u8>> {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::new(6));
    encoder.write_all(raw).ok()?;
    encoder.finish().ok()
}

fn compressed_asset_keyed(key: &str, raw: &[u8]) -> Option<Bytes> {
    let cache = GZIP_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = cache.lock()
        && let Some(bytes) = guard.get(key)
    {
        return Some(bytes.clone());
    }
    let compressed = gzip_bytes(raw)?;
    if compressed.len() >= raw.len() {
        return None;
    }
    let bytes = Bytes::from(compressed);
    if let Ok(mut guard) = cache.lock() {
        guard.insert(key.to_string(), bytes.clone());
    }
    Some(bytes)
}

fn compressed_asset(rel: &str, raw: &[u8]) -> Option<Bytes> {
    compressed_asset_keyed(&format!("admin:{rel}"), raw)
}

fn compressed_public_asset(rel: &str, raw: &[u8]) -> Option<Bytes> {
    compressed_asset_keyed(&format!("public:{rel}"), raw)
}

pub fn serve_admin_asset(path: &str, accept_gzip: bool) -> Response {
    let rel = if path == "/admin" || path == "/admin/" {
        "index.html"
    } else {
        path.strip_prefix("/admin/").unwrap_or("index.html")
    };

    if let Some(file) = WebAssets::get(rel) {
        let mime = mime_guess::from_path(rel).first_or_octet_stream();
        let cache = if rel == "index.html" {
            "no-cache"
        } else {
            "public, max-age=31536000, immutable"
        };
        let raw = embedded_bytes(file);
        let compressible = is_compressible(rel);
        let gzip = accept_gzip && compressible;
        let (body, encoding) = if gzip {
            match compressed_asset(rel, &raw) {
                Some(compressed) => (compressed, true),
                None => (raw, false),
            }
        } else {
            (raw, false)
        };
        let mut builder = Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, mime.as_ref())
            .header(header::CACHE_CONTROL, cache);
        if compressible {
            builder = builder.header(header::VARY, HeaderValue::from_static("Accept-Encoding"));
        }
        if encoding {
            builder = builder.header(header::CONTENT_ENCODING, HeaderValue::from_static("gzip"));
        }
        return builder.body(Body::from(body)).unwrap();
    }

    // SPA fallback for client routes without extension
    if !rel.contains('.')
        && let Some(index) = WebAssets::get("index.html")
    {
        return Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "text/html; charset=utf-8")
            .header(header::CACHE_CONTROL, "no-cache")
            .body(Body::from(embedded_bytes(index)))
            .unwrap();
    }

    Response::builder()
        .status(StatusCode::NOT_FOUND)
        .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
        .body(Body::from("Asset not found"))
        .unwrap()
}

fn asset_response(
    file: rust_embed::EmbeddedFile,
    rel: &str,
    cache_control: &str,
    accept_gzip: bool,
    public: bool,
) -> Response {
    let mime = if rel.ends_with(".html") {
        "text/html; charset=utf-8".to_string()
    } else {
        mime_guess::from_path(rel).first_or_octet_stream().to_string()
    };
    let raw = embedded_bytes(file);
    let compressible = is_compressible(rel);
    let gzip = accept_gzip && compressible;
    let (body, encoding) = if gzip {
        let compressed = if public {
            compressed_public_asset(rel, &raw)
        } else {
            compressed_asset(rel, &raw)
        };
        match compressed {
            Some(compressed) => (compressed, true),
            None => (raw, false),
        }
    } else {
        (raw, false)
    };
    let mut builder = Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, mime)
        .header(header::CACHE_CONTROL, cache_control);
    if compressible {
        builder = builder.header(header::VARY, HeaderValue::from_static("Accept-Encoding"));
    }
    if encoding {
        builder = builder.header(header::CONTENT_ENCODING, HeaderValue::from_static("gzip"));
    }
    builder.body(Body::from(body)).unwrap()
}

/// Serve the embedded public converter SPA index at "/".
pub fn serve_public_index(accept_gzip: bool) -> Response {
    let Some(index) = PublicAssets::get("index.html") else {
        return Response::builder()
            .status(StatusCode::SERVICE_UNAVAILABLE)
            .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
            .body(Body::from("Public UI unavailable"))
            .unwrap();
    };
    asset_response(index, "index.html", "no-cache", accept_gzip, true)
}

/// Serve hashed public converter assets under "/ui/". Only embedded build
/// files are reachable; directory traversal and SPA fallbacks are not exposed.
pub fn serve_public_asset(path: &str, accept_gzip: bool) -> Response {
    let Some(rel) = path.strip_prefix("/ui/") else {
        return Response::builder()
            .status(StatusCode::NOT_FOUND)
            .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
            .body(Body::from("Asset not found"))
            .unwrap();
    };
    if rel.is_empty() || rel.contains("..") || rel.starts_with('/') || rel.contains('\\') {
        return Response::builder()
            .status(StatusCode::NOT_FOUND)
            .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
            .body(Body::from("Asset not found"))
            .unwrap();
    }
    match PublicAssets::get(rel) {
        Some(file) => asset_response(
            file,
            rel,
            "public, max-age=31536000, immutable",
            accept_gzip,
            true,
        ),
        None => Response::builder()
            .status(StatusCode::NOT_FOUND)
            .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
            .body(Body::from("Asset not found"))
            .unwrap(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    #[test]
    fn gzip_roundtrip_and_static_asset_headers() {
        let raw = b"proxies:\n  - name: demo\n".repeat(20);
        let compressed = gzip_bytes(&raw).expect("gzip");
        assert!(compressed.len() < raw.len());
        let mut decoder = flate2::read::GzDecoder::new(compressed.as_slice());
        let mut decoded = Vec::new();
        decoder.read_to_end(&mut decoded).unwrap();
        assert_eq!(decoded, raw);

        let res = serve_admin_asset("/admin/", true);
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(res.headers().get(header::CONTENT_ENCODING).unwrap(), "gzip");
        assert_eq!(res.headers().get(header::VARY).unwrap(), "Accept-Encoding");
        let plain = serve_admin_asset("/admin/", false);
        assert!(plain.headers().get(header::CONTENT_ENCODING).is_none());

        let public_index = serve_public_index(false);
        assert_eq!(public_index.status(), StatusCode::OK);
        assert_eq!(
            public_index.headers().get(header::CONTENT_TYPE).unwrap(),
            "text/html; charset=utf-8"
        );
        assert_eq!(
            public_index.headers().get(header::CACHE_CONTROL).unwrap(),
            "no-cache"
        );
        let missing = serve_public_asset("/ui/../admin/index.html", false);
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);
        assert_eq!(
            serve_public_asset("/ui/not-found.js", false).status(),
            StatusCode::NOT_FOUND
        );
    }
}
