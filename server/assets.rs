use axum::body::Body;
use axum::http::{header, StatusCode};
use axum::response::Response;
use rust_embed::Embed;

#[derive(Embed)]
#[folder = "$CARGO_MANIFEST_DIR/dist/web"]
struct WebAssets;

pub fn serve_admin_asset(path: &str) -> Response {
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
        return Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, mime.as_ref())
            .header(header::CACHE_CONTROL, cache)
            .body(Body::from(file.data.into_owned()))
            .unwrap();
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
