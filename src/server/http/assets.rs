use axum::{
    http::{header, HeaderValue, StatusCode},
    response::IntoResponse,
};

const INDEX_HTML: &str = include_str!("../../../web/dist/index.html");
const FAVICON_SVG: &str = include_str!("../../../web/src/assets/icons/logo.svg");
const FAVICON_ICO: &[u8] = include_bytes!("../../../assets/favicon.ico");
const LLMS_TXT: &str = include_str!("../../../docs/llms.txt");

pub fn validate_assets() -> Result<(), crate::error::SoundThisError> {
    if INDEX_HTML.trim().is_empty() {
        return Err(crate::error::SoundThisError::Network(
            "Embedded index.html is empty".into(),
        ));
    }
    if !INDEX_HTML.contains("<!DOCTYPE html>") {
        return Err(crate::error::SoundThisError::Network(
            "Embedded index.html missing DOCTYPE".into(),
        ));
    }
    if FAVICON_SVG.trim().is_empty() {
        return Err(crate::error::SoundThisError::Network(
            "Embedded favicon.svg is empty".into(),
        ));
    }
    if FAVICON_ICO.is_empty() {
        return Err(crate::error::SoundThisError::Network(
            "Embedded favicon.ico is empty".into(),
        ));
    }
    if LLMS_TXT.trim().is_empty() {
        return Err(crate::error::SoundThisError::Network(
            "Embedded llms.txt is empty".into(),
        ));
    }
    Ok(())
}

#[utoipa::path(
    get,
    path = "/",
    tag = "Web UI",
    summary = "Web Audio Player UI",
    description = "Serves the single-file bundled HTML/JS/CSS web audio player.",
    responses(
        (status = 200, description = "HTML web application", content_type = "text/html")
    )
)]
pub async fn handle_index() -> impl IntoResponse {
    (
        [(
            header::CONTENT_TYPE,
            HeaderValue::from_static("text/html; charset=utf-8"),
        )],
        INDEX_HTML,
    )
}

#[utoipa::path(
    get,
    path = "/favicon.svg",
    tag = "Web UI",
    summary = "Web Player Logo / Favicon SVG",
    description = "Serves the embedded SVG logo used as the web favicon and UI header icon.",
    responses(
        (status = 200, description = "SVG image", content_type = "image/svg+xml")
    )
)]
pub async fn handle_favicon_svg() -> impl IntoResponse {
    (
        [(
            header::CONTENT_TYPE,
            HeaderValue::from_static("image/svg+xml"),
        )],
        FAVICON_SVG,
    )
}

#[utoipa::path(
    get,
    path = "/favicon.ico",
    tag = "Web UI",
    summary = "Root Favicon ICO",
    description = "Serves the embedded root ICO favicon.",
    responses(
        (status = 200, description = "ICO image", content_type = "image/x-icon")
    )
)]
pub async fn handle_favicon_ico() -> impl IntoResponse {
    (
        [(
            header::CONTENT_TYPE,
            HeaderValue::from_static("image/x-icon"),
        )],
        FAVICON_ICO,
    )
}

pub async fn handle_favicon_fallback(
    axum::extract::Path(file): axum::extract::Path<String>,
) -> impl IntoResponse {
    if file.ends_with(".svg") {
        (
            [
                (
                    header::CONTENT_TYPE,
                    HeaderValue::from_static("image/svg+xml"),
                ),
                (
                    header::CACHE_CONTROL,
                    HeaderValue::from_static("public, max-age=86400"),
                ),
            ],
            FAVICON_SVG,
        )
            .into_response()
    } else if file.ends_with(".ico") {
        (
            [
                (
                    header::CONTENT_TYPE,
                    HeaderValue::from_static("image/x-icon"),
                ),
                (
                    header::CACHE_CONTROL,
                    HeaderValue::from_static("public, max-age=86400"),
                ),
            ],
            FAVICON_ICO,
        )
            .into_response()
    } else {
        (StatusCode::NOT_FOUND, "Not Found").into_response()
    }
}

#[utoipa::path(
    get,
    path = "/llms.txt",
    tag = "Health",
    summary = "LLM & Agent API Discovery Index",
    description = "Concise Markdown index of SoundThis endpoints and OpenAPI specification links for AI agents.",
    responses(
        (status = 200, description = "Markdown discovery index", content_type = "text/plain")
    )
)]
pub async fn handle_llms_txt() -> impl IntoResponse {
    (
        [(
            header::CONTENT_TYPE,
            HeaderValue::from_static("text/plain; charset=utf-8"),
        )],
        LLMS_TXT,
    )
}
