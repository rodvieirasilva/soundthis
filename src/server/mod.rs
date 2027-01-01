pub mod http;
pub mod openapi;
pub mod theme;
pub mod ws;

use crate::audio::AudioBroadcaster;
use crate::config::ServerConfig;
use crate::error::SoundThisError;
use crate::state::{AppState, APP_VERSION, BUILD_TIME_UTC, GIT_SHA};
use axum::{
    extract::Request,
    http::{header, HeaderName, HeaderValue},
    middleware::{self, Next},
    response::Response,
    routing::{any, get, post},
    Router,
};
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;
use tower_http::cors::{Any, CorsLayer};
use tower_http::trace::TraceLayer;
use tracing::info;
use utoipa::OpenApi;
use utoipa_swagger_ui::SwaggerUi;

const CONTENT_SECURITY_POLICY: &str = "default-src 'self'; script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; connect-src 'self' ws: wss:; font-src 'self' data:; object-src 'none'; base-uri 'self'; frame-ancestors 'self'";

/// Builds the CSP with the configured RUM site allowed in `connect-src`.
pub fn build_content_security_policy(rum_site: &str) -> String {
    let site = rum_site.trim().trim_end_matches('/');
    if site.is_empty() {
        return CONTENT_SECURITY_POLICY.to_string();
    }
    format!(
        "default-src 'self'; script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; connect-src 'self' ws: wss: http://{site} https://{site}; font-src 'self' data:; object-src 'none'; base-uri 'self'; frame-ancestors 'self'"
    )
}

fn current_content_security_policy() -> String {
    let site = crate::observability::logging::installed_config()
        .map(|cfg| cfg.rum_site.clone())
        .unwrap_or_else(|| crate::observability::config::DEFAULT_RUM_SITE.to_string());
    build_content_security_policy(&site)
}

async fn security_headers_middleware(req: Request, next: Next) -> Response {
    let mut res = next.run(req).await;
    let headers = res.headers_mut();
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    headers.insert(
        HeaderName::from_static("x-frame-options"),
        HeaderValue::from_static("SAMEORIGIN"),
    );
    let csp = current_content_security_policy();
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_str(&csp)
            .unwrap_or_else(|_| HeaderValue::from_static(CONTENT_SECURITY_POLICY)),
    );
    res
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };

    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut sigterm) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            sigterm.recv().await;
        } else {
            std::future::pending::<()>().await;
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => info!("Received SIGINT; initiating graceful shutdown..."),
        _ = terminate => info!("Received SIGTERM; initiating graceful shutdown..."),
    }
}

pub fn build_app(
    state: AppState,
    broadcaster: Arc<AudioBroadcaster>,
    config: &ServerConfig,
) -> Router {
    let mut cors = CorsLayer::new().expose_headers([
        HeaderName::from_static("x-request-id"),
        HeaderName::from_static("traceparent"),
    ]);

    // 1. Configure Origins
    if config.cors.allow_origins.iter().any(|o| o == "*") {
        cors = cors.allow_origin(Any);
    } else {
        let origins: Vec<HeaderValue> = config
            .cors
            .allow_origins
            .iter()
            .filter_map(|o| o.parse().ok())
            .collect();
        cors = cors.allow_origin(origins);
    }

    // 2. Configure Methods
    let methods: Vec<axum::http::Method> = config
        .cors
        .allow_methods
        .iter()
        .filter_map(|m| m.parse().ok())
        .collect();
    if !methods.is_empty() {
        cors = cors.allow_methods(methods);
    } else {
        cors = cors.allow_methods(Any);
    }

    // 3. Configure Headers
    if config.cors.allow_headers.iter().any(|h| h == "*") {
        cors = cors.allow_headers(Any);
    } else {
        let headers: Vec<axum::http::HeaderName> = config
            .cors
            .allow_headers
            .iter()
            .filter_map(|h| h.parse().ok())
            .collect();
        cors = cors.allow_headers(headers);
    }

    let state_with_broadcaster = (state.clone(), broadcaster);

    Router::new()
        // Swagger UI and OpenAPI documentation
        .merge(
            SwaggerUi::new("/swagger-ui").url("/api-docs/openapi.json", openapi::ApiDoc::openapi()),
        )
        .route("/openapi.json", get(openapi::handle_openapi_json))
        .route("/swagger", get(openapi::handle_swagger_redirect))
        .route("/swagger/", get(openapi::handle_swagger_redirect))
        // Web UI, assets, health, and discovery
        .route("/", get(http::handle_index))
        .route("/favicon.svg", get(http::handle_favicon_svg))
        .route("/favicon.ico", get(http::handle_favicon_ico))
        .route("/favicon-{file}", get(http::handle_favicon_fallback))
        .route("/llms.txt", get(http::handle_llms_txt))
        .route("/health", get(http::handle_health))
        .route("/healthz", get(http::handle_healthz))
        .route("/readyz", get(http::handle_readyz))
        .route("/version", get(http::handle_version))
        // Versioned API v1 routes
        .route("/api/v1/status", get(http::handle_api_status))
        .route("/api/v1/theme", get(http::handle_api_theme))
        .route("/api/v1/theme/reload", post(http::handle_api_theme_reload))
        .route("/api/v1/qr.svg", get(http::handle_api_qr_svg))
        .route("/api/v1/copy", post(http::handle_api_copy))
        .route(
            "/api/v1/config/keep_streaming",
            get(http::handle_api_get_keep_streaming).post(http::handle_api_set_keep_streaming),
        )
        .route("/api/v1/toggle", post(http::handle_api_toggle))
        .route("/api/v1/enable", post(http::handle_api_enable))
        .route("/api/v1/disable", post(http::handle_api_disable))
        // Unversioned API redirects: /api/* -> /api/v1/*
        .route("/api/{*path}", any(http::handle_redirect_to_v1))
        // Convenience redirects: /v1/* -> /api/v1/*
        .route("/v1/{*path}", any(http::handle_redirect_to_api_v1))
        .with_state(state.clone())
        // WebSocket streaming route
        .route("/ws", get(ws::handle_ws))
        .with_state(state_with_broadcaster)
        .layer(middleware::from_fn(security_headers_middleware))
        .layer(middleware::from_fn(
            crate::observability::request_logging_middleware,
        ))
        .layer(cors)
        .layer(TraceLayer::new_for_http())
}

pub async fn run_server(
    state: AppState,
    broadcaster: Arc<AudioBroadcaster>,
    config: &ServerConfig,
) -> Result<(), SoundThisError> {
    let app = build_app(state.clone(), broadcaster, config);

    let bind_addr: SocketAddr = format!("{}:{}", config.host, config.port)
        .parse()
        .map_err(|e| SoundThisError::Network(format!("Invalid bind address: {e}")))?;

    let scheme = config.protocol.scheme();
    info!(
        "SoundThis v{APP_VERSION} ({GIT_SHA}, built {BUILD_TIME_UTC}) listening on {scheme}://{}:{} (LAN: {scheme}://{}:{})",
        config.host, config.port, state.lan_ip, config.port
    );

    if config.protocol.is_https() {
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        let (cert_pem, key_pem) = config.resolve_tls_pem(&state.lan_ip)?;
        let tls_config = axum_server::tls_rustls::RustlsConfig::from_pem(cert_pem, key_pem)
            .await
            .map_err(|e| SoundThisError::Network(format!("Invalid TLS configuration: {e}")))?;

        let handle = axum_server::Handle::new();
        let shutdown_handle = handle.clone();
        let shutdown_task = tokio::spawn(async move {
            shutdown_signal().await;
            shutdown_handle.graceful_shutdown(Some(Duration::from_secs(5)));
        });

        let result = axum_server::bind_rustls(bind_addr, tls_config)
            .handle(handle)
            .serve(app.into_make_service_with_connect_info::<SocketAddr>())
            .await
            .map_err(|e| SoundThisError::Network(format!("HTTPS server error: {e}")));
        shutdown_task.abort();
        result?;
    } else {
        let listener = tokio::net::TcpListener::bind(&bind_addr)
            .await
            .map_err(|e| SoundThisError::Network(format!("Failed to bind to {bind_addr}: {e}")))?;

        axum::serve(
            listener,
            app.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .with_graceful_shutdown(shutdown_signal())
        .await
        .map_err(|e| SoundThisError::Network(format!("HTTP server error: {e}")))?;
    }

    Ok(())
}
