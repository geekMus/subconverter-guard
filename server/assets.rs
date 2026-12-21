use std::collections::HashMap;
use std::io::Write;
use std::sync::{Mutex, OnceLock};

use axum::body::Body;
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::Response;
use flate2::Compression;
use flate2::write::GzEncoder;
use rust_embed::Embed;

#[derive(Embed)]
#[folder = "$CARGO_MANIFEST_DIR/dist/web"]
struct WebAssets;

static GZIP_CACHE: OnceLock<Mutex<HashMap<String, Vec<u8>>>> = OnceLock::new();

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

fn compressed_asset(rel: &str, raw: &[u8]) -> Option<Vec<u8>> {
    let cache = GZIP_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = cache.lock()
        && let Some(bytes) = guard.get(rel)
    {
        return Some(bytes.clone());
    }
    let compressed = gzip_bytes(raw)?;
    if compressed.len() >= raw.len() {
        return None;
    }
    if let Ok(mut guard) = cache.lock() {
        guard.insert(rel.to_string(), compressed.clone());
    }
    Some(compressed)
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
        let raw = file.data.into_owned();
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
            .body(Body::from(index.data.into_owned()))
            .unwrap();
    }

    Response::builder()
        .status(StatusCode::NOT_FOUND)
        .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
        .body(Body::from("Asset not found"))
        .unwrap()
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
    }
}
