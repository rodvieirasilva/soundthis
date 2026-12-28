use axum::{
    http::{header, HeaderValue, StatusCode, Uri},
    response::IntoResponse,
};

/// Redirects unversioned /api/* requests to /api/v1/* preserving method and query string.
pub async fn handle_redirect_to_v1(uri: Uri) -> impl IntoResponse {
    let path = uri.path();
    let subpath = path.strip_prefix("/api/").unwrap_or("");
    if subpath.starts_with("v1/") || subpath == "v1" {
        return (
            StatusCode::NOT_FOUND,
            [(header::CONTENT_TYPE, HeaderValue::from_static("text/plain"))],
            "Not Found",
        )
            .into_response();
    }
    let target = if let Some(query) = uri.query() {
        format!("/api/v1/{subpath}?{query}")
    } else {
        format!("/api/v1/{subpath}")
    };
    (StatusCode::PERMANENT_REDIRECT, [(header::LOCATION, target)]).into_response()
}

/// Redirects /v1/* requests without /api prefix to /api/v1/* preserving method and query string.
pub async fn handle_redirect_to_api_v1(uri: Uri) -> impl IntoResponse {
    let path = uri.path();
    let subpath = path.strip_prefix("/v1/").unwrap_or("");
    let target = if let Some(query) = uri.query() {
        format!("/api/v1/{subpath}?{query}")
    } else {
        format!("/api/v1/{subpath}")
    };
    (StatusCode::PERMANENT_REDIRECT, [(header::LOCATION, target)])
}
