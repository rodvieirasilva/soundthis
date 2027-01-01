use axum::{
    extract::{ConnectInfo, MatchedPath, Request},
    http::{header, HeaderName, HeaderValue},
    middleware::Next,
    response::Response,
};
use std::io::Read;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use tracing::Instrument;

/// Parsed W3C `traceparent` header values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TraceParent {
    pub trace_id: String,
    pub parent_span_id: String,
    pub trace_flags: String,
}

fn is_hex(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Parses a W3C `traceparent` header (`version-trace_id-parent_id-flags`).
pub fn parse_traceparent(value: &str) -> Option<TraceParent> {
    let value = value.trim();
    let parts: Vec<&str> = value.split('-').collect();
    if parts.len() != 4 {
        return None;
    }
    let (version, trace_id, parent_span_id, flags) = (parts[0], parts[1], parts[2], parts[3]);
    if version.len() != 2
        || !is_hex(version)
        || version == "ff"
        || trace_id.len() != 32
        || !is_hex(trace_id)
        || trace_id.chars().all(|c| c == '0')
        || parent_span_id.len() != 16
        || !is_hex(parent_span_id)
        || parent_span_id.chars().all(|c| c == '0')
        || flags.len() != 2
        || !is_hex(flags)
    {
        return None;
    }
    Some(TraceParent {
        trace_id: trace_id.to_ascii_lowercase(),
        parent_span_id: parent_span_id.to_ascii_lowercase(),
        trace_flags: flags.to_ascii_lowercase(),
    })
}

/// Generates cryptographically random lowercase hex from `/dev/urandom`, with a
/// deterministic-safe fallback when the device is unavailable.
pub fn random_hex(byte_len: usize) -> String {
    let mut buf = vec![0u8; byte_len];
    if let Ok(mut file) = std::fs::File::open("/dev/urandom") {
        if file.read_exact(&mut buf).is_ok() {
            return bytes_to_hex(&buf);
        }
    }
    static COUNTER: AtomicU64 = AtomicU64::new(1);
    let mut state = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos() as u64
        ^ COUNTER.fetch_add(0x9E37_79B9_7F4A_7C15, Ordering::Relaxed);
    for byte in buf.iter_mut() {
        state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        *byte = (z & 0xff) as u8;
    }
    bytes_to_hex(&buf)
}

fn bytes_to_hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}

/// Keeps only safe characters for an identifier header (max 64 chars).
pub fn sanitize_id(raw: &str) -> String {
    raw.chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        .take(64)
        .collect()
}

/// Uses the matched route template when available, otherwise the raw request path.
pub fn normalize_endpoint(matched_route: Option<&str>, path: &str) -> String {
    if let Some(route) = matched_route {
        if !route.trim().is_empty() {
            return route.to_string();
        }
    }
    if path.is_empty() {
        "/".to_string()
    } else {
        path.to_string()
    }
}

fn remote_ip_from(req: &Request) -> String {
    if let Some(ConnectInfo(addr)) = req.extensions().get::<ConnectInfo<SocketAddr>>() {
        return addr.ip().to_string();
    }
    if let Some(forwarded) = req
        .headers()
        .get("x-forwarded-for")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(',').next())
    {
        let ip = forwarded.trim();
        if !ip.is_empty() {
            return ip.to_string();
        }
    }
    "unknown".to_string()
}

/// Axum middleware that logs one structured request record per HTTP request with
/// `request_id`, `trace_id`, `span_id`, `endpoint`, `http_method`, `http_status`
/// and `duration_ms`, and propagates `x-request-id` / `traceparent` response headers.
///
/// Health probes (`/healthz`, `/readyz`) are logged at DEBUG only.
pub async fn request_logging_middleware(req: Request, next: Next) -> Response {
    let start = Instant::now();

    let method = req.method().clone();
    let uri = req.uri().clone();
    let path = uri.path().to_string();
    let matched_route = req
        .extensions()
        .get::<MatchedPath>()
        .map(|matched| matched.as_str().to_string());
    let endpoint = normalize_endpoint(matched_route.as_deref(), &path);
    let remote_ip = remote_ip_from(&req);
    let http_host = req
        .headers()
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();

    let request_id = req
        .headers()
        .get("x-request-id")
        .and_then(|v| v.to_str().ok())
        .map(sanitize_id)
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| random_hex(16));

    let incoming_traceparent = req
        .headers()
        .get("traceparent")
        .and_then(|v| v.to_str().ok())
        .and_then(parse_traceparent);

    let trace_id = incoming_traceparent
        .as_ref()
        .map(|tp| tp.trace_id.clone())
        .unwrap_or_else(|| random_hex(16));
    let span_id = random_hex(8);
    let trace_flags = incoming_traceparent
        .as_ref()
        .map(|tp| tp.trace_flags.clone())
        .unwrap_or_else(|| "01".to_string());
    let traceparent = format!("00-{trace_id}-{span_id}-{trace_flags}");

    let span = tracing::info_span!(
        "http_request",
        request_id = %request_id,
        trace_id = %trace_id,
        span_id = %span_id,
        endpoint = %endpoint,
        http_method = %method.as_str()
    );

    let mut response = next.run(req).instrument(span).await;
    let duration_ms = (start.elapsed().as_micros() as f64) / 1000.0;
    let status = response.status().as_u16();
    let status_i64 = i64::from(status);

    if let Ok(value) = HeaderValue::from_str(&request_id) {
        response
            .headers_mut()
            .insert(HeaderName::from_static("x-request-id"), value);
    }
    if let Ok(value) = HeaderValue::from_str(&traceparent) {
        response
            .headers_mut()
            .insert(HeaderName::from_static("traceparent"), value);
    }

    if endpoint == "/healthz" || endpoint == "/readyz" {
        tracing::debug!(
            target: "soundthis::http",
            request_id = %request_id,
            trace_id = %trace_id,
            span_id = %span_id,
            endpoint = %endpoint,
            http_method = %method.as_str(),
            http_status = status_i64,
            duration_ms = duration_ms,
            route = %endpoint,
            uri = %uri,
            http_host = %http_host,
            remote_ip = %remote_ip,
            method = %method.as_str(),
            status = status_i64,
            "http request completed"
        );
    } else {
        tracing::info!(
            target: "soundthis::http",
            request_id = %request_id,
            trace_id = %trace_id,
            span_id = %span_id,
            endpoint = %endpoint,
            http_method = %method.as_str(),
            http_status = status_i64,
            duration_ms = duration_ms,
            route = %endpoint,
            uri = %uri,
            http_host = %http_host,
            remote_ip = %remote_ip,
            method = %method.as_str(),
            status = status_i64,
            "http request completed"
        );
    }

    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{body::Body, middleware, routing::get, Router};
    use tower::ServiceExt;

    #[test]
    fn parses_valid_traceparent() {
        let tp =
            parse_traceparent("00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01").unwrap();
        assert_eq!(tp.trace_id, "4bf92f3577b34da6a3ce929d0e0e4736");
        assert_eq!(tp.parent_span_id, "00f067aa0ba902b7");
        assert_eq!(tp.trace_flags, "01");
    }

    #[test]
    fn rejects_invalid_traceparent() {
        assert!(parse_traceparent("").is_none());
        assert!(parse_traceparent("00-abc-def-01").is_none());
        assert!(
            parse_traceparent("ff-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01").is_none()
        );
        assert!(
            parse_traceparent("00-00000000000000000000000000000000-00f067aa0ba902b7-01").is_none()
        );
        assert!(
            parse_traceparent("00-4bf92f3577b34da6a3ce929d0e0e4736-0000000000000000-01").is_none()
        );
        assert!(
            parse_traceparent("00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-zz").is_none()
        );
    }

    #[test]
    fn random_hex_has_expected_shape() {
        let a = random_hex(16);
        let b = random_hex(16);
        assert_eq!(a.len(), 32);
        assert!(a.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(a, b);
    }

    #[test]
    fn sanitizes_ids() {
        assert_eq!(sanitize_id("abc-123_XYZ.9\r\n"), "abc-123_XYZ.9");
        assert_eq!(sanitize_id("bad id with spaces"), "badidwithspaces");
        assert_eq!(sanitize_id(&"a".repeat(100)).len(), 64);
    }

    #[test]
    fn normalizes_endpoints() {
        assert_eq!(
            normalize_endpoint(Some("/api/v1/status"), "/api/v1/status"),
            "/api/v1/status"
        );
        assert_eq!(
            normalize_endpoint(Some("/favicon-{file}"), "/favicon-abc.png"),
            "/favicon-{file}"
        );
        assert_eq!(normalize_endpoint(None, "/unknown"), "/unknown");
        assert_eq!(normalize_endpoint(None, ""), "/");
    }

    #[tokio::test]
    async fn middleware_sets_correlation_headers_and_propagates_trace_id() {
        let app = Router::new()
            .route("/ping", get(|| async { "pong" }))
            .layer(middleware::from_fn(request_logging_middleware));

        let request = axum::http::Request::builder()
            .uri("/ping")
            .header(
                "traceparent",
                "00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01",
            )
            .header("x-request-id", "my-req-1")
            .body(Body::empty())
            .unwrap();
        let response = app.oneshot(request).await.unwrap();
        assert_eq!(response.status(), 200);
        assert_eq!(response.headers().get("x-request-id").unwrap(), "my-req-1");
        let tp = response
            .headers()
            .get("traceparent")
            .unwrap()
            .to_str()
            .unwrap();
        assert!(tp.starts_with("00-4bf92f3577b34da6a3ce929d0e0e4736-"));
        assert!(tp.ends_with("-01"));
    }

    #[tokio::test]
    async fn middleware_generates_ids_when_absent() {
        let app = Router::new()
            .route("/ping", get(|| async { "pong" }))
            .layer(middleware::from_fn(request_logging_middleware));

        let response = app
            .oneshot(
                axum::http::Request::builder()
                    .uri("/ping")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let request_id = response.headers().get("x-request-id").unwrap();
        assert_eq!(request_id.len(), 32);
        let tp = response
            .headers()
            .get("traceparent")
            .unwrap()
            .to_str()
            .unwrap();
        assert!(tp.starts_with("00-"));
        assert!(tp.ends_with("-01"));
    }
}
