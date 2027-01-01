use crate::server::http::dto::{
    CopyResponse, KeepStreamingPayload, KeepStreamingResponse, SetKeepStreamingResponse,
    ThemeReloadResponse, ToggleResponse, VersionResponse,
};
use crate::server::theme::ThemePalette;
use crate::state::{AppState, StatusResponse};
use axum::{
    extract::State,
    http::{header, HeaderValue, StatusCode},
    response::{IntoResponse, Json},
};

#[utoipa::path(
    get,
    path = "/health",
    tag = "Health",
    summary = "Health Check",
    description = "Returns OK if the SoundThis server is running and responsive.",
    responses(
        (status = 200, description = "Server is healthy", body = String, content_type = "text/plain")
    )
)]
pub async fn handle_health() -> &'static str {
    "OK"
}

#[utoipa::path(
    get,
    path = "/healthz",
    tag = "Health",
    summary = "Liveness Probe",
    description = "Lightweight liveness probe returning OK when the HTTP process is alive.",
    responses(
        (status = 200, description = "Process is alive", body = String, content_type = "text/plain")
    )
)]
pub async fn handle_healthz() -> &'static str {
    "OK"
}

#[utoipa::path(
    get,
    path = "/readyz",
    tag = "Health",
    summary = "Readiness Probe",
    description = "Dependency-aware readiness probe returning 200 READY when audio capture is healthy or 503 NOT_READY when audio capture is unavailable.",
    responses(
        (status = 200, description = "Server is ready to stream audio", body = String, content_type = "text/plain"),
        (status = 503, description = "Audio capture source is currently unavailable", body = String, content_type = "text/plain")
    )
)]
pub async fn handle_readyz(State(state): State<AppState>) -> impl IntoResponse {
    if state.is_audio_ready() {
        (StatusCode::OK, "READY")
    } else {
        (StatusCode::SERVICE_UNAVAILABLE, "NOT_READY")
    }
}

#[utoipa::path(
    get,
    path = "/version",
    tag = "Health",
    summary = "Build & Version Metadata",
    description = "Returns semantic version, short Git commit SHA, UTC build timestamp, and GitHub release URL.",
    responses(
        (status = 200, description = "Build version metadata", body = VersionResponse)
    )
)]
pub async fn handle_version() -> impl IntoResponse {
    Json(VersionResponse::current())
}

#[utoipa::path(
    get,
    path = "/api/v1/status",
    tag = "Status",
    summary = "Server & Streaming Status",
    description = "Returns comprehensive server status, audio streaming state, network configuration, and list of connected listeners.",
    responses(
        (status = 200, description = "Current server and listener status", body = StatusResponse)
    )
)]
pub async fn handle_api_status(State(state): State<AppState>) -> impl IntoResponse {
    Json(state.to_status_response().await)
}

#[utoipa::path(
    post,
    path = "/api/v1/toggle",
    tag = "Streaming",
    summary = "Toggle Audio Streaming",
    description = "Toggles global desktop audio capture and broadcast between enabled and disabled (muted).",
    responses(
        (status = 200, description = "Streaming state toggled successfully", body = ToggleResponse)
    )
)]
pub async fn handle_api_toggle(State(state): State<AppState>) -> impl IntoResponse {
    let now_enabled = state.toggle_enabled();
    Json(ToggleResponse {
        ok: true,
        enabled: now_enabled,
    })
}

#[utoipa::path(
    post,
    path = "/api/v1/enable",
    tag = "Streaming",
    summary = "Enable Audio Streaming",
    description = "Enables desktop audio capture and broadcast to all connected WebSocket listeners.",
    responses(
        (status = 200, description = "Streaming enabled successfully", body = ToggleResponse)
    )
)]
pub async fn handle_api_enable(State(state): State<AppState>) -> impl IntoResponse {
    state.set_enabled(true);
    Json(ToggleResponse {
        ok: true,
        enabled: true,
    })
}

#[utoipa::path(
    post,
    path = "/api/v1/disable",
    tag = "Streaming",
    summary = "Disable Audio Streaming",
    description = "Disables (mutes) desktop audio broadcast without disconnecting active clients.",
    responses(
        (status = 200, description = "Streaming disabled successfully", body = ToggleResponse)
    )
)]
pub async fn handle_api_disable(State(state): State<AppState>) -> impl IntoResponse {
    state.set_enabled(false);
    Json(ToggleResponse {
        ok: true,
        enabled: false,
    })
}

#[utoipa::path(
    get,
    path = "/api/v1/theme",
    tag = "Theme",
    summary = "Get Theme Palette",
    description = "Returns the current Omarchy system theme color palette (Tokyo Night default or loaded from colors.toml).",
    responses(
        (status = 200, description = "Current theme colors", body = ThemePalette)
    )
)]
pub async fn handle_api_theme() -> impl IntoResponse {
    let palette = ThemePalette::load_current();
    Json(palette)
}

#[utoipa::path(
    post,
    path = "/api/v1/theme/reload",
    tag = "Theme",
    summary = "Reload Theme Palette",
    description = "Reloads theme colors from disk and broadcasts update via WebSocket to all connected web clients in real time.",
    responses(
        (status = 200, description = "Theme reloaded and broadcasted", body = ThemeReloadResponse)
    )
)]
pub async fn handle_api_theme_reload(State(state): State<AppState>) -> impl IntoResponse {
    let palette = ThemePalette::load_current();
    state.broadcast_theme(palette.clone());
    Json(ThemeReloadResponse {
        ok: true,
        theme: palette,
    })
}

#[utoipa::path(
    get,
    path = "/api/v1/qr.svg",
    tag = "Theme",
    summary = "Get QR Code SVG",
    description = "Generates a dynamic QR code SVG for connecting mobile devices, styled with the current theme foreground and background colors.",
    responses(
        (status = 200, description = "SVG QR code image", content_type = "image/svg+xml"),
        (status = 500, description = "Internal error generating QR SVG", body = String)
    )
)]
pub async fn handle_api_qr_svg(State(state): State<AppState>) -> impl IntoResponse {
    let palette = ThemePalette::load_current();
    let url = state.get_url();
    match palette.generate_qr_svg(&url) {
        Ok(svg) => (
            [(
                header::CONTENT_TYPE,
                HeaderValue::from_static("image/svg+xml"),
            )],
            svg,
        )
            .into_response(),
        Err(e) => {
            crate::observability::log_exception_message("QrError", &e, "Failed to generate QR SVG");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Error generating QR: {e}"),
            )
                .into_response()
        }
    }
}

#[utoipa::path(
    post,
    path = "/api/v1/copy",
    tag = "Desktop",
    summary = "Copy Server URL to Clipboard",
    description = "Copies the LAN web player URL to the system clipboard using wl-copy (Wayland) or xclip (X11).",
    responses(
        (status = 200, description = "URL copied to clipboard", body = CopyResponse)
    )
)]
pub async fn handle_api_copy(State(state): State<AppState>) -> impl IntoResponse {
    let url = state.get_url();
    let copied = crate::ui::copy_to_clipboard(&url);
    Json(CopyResponse {
        ok: true,
        copied,
        url,
    })
}

#[utoipa::path(
    get,
    path = "/api/v1/config/keep_streaming",
    tag = "Desktop",
    summary = "Get Keep Streaming Setting",
    description = "Retrieves the persistent desktop GUI setting whether audio streaming should continue when the desktop window is closed.",
    responses(
        (status = 200, description = "Keep streaming setting value", body = KeepStreamingResponse)
    )
)]
pub async fn handle_api_get_keep_streaming() -> impl IntoResponse {
    let cfg = crate::ui::read_gui_config();
    Json(KeepStreamingResponse {
        keep: cfg.keep_streaming,
    })
}

#[utoipa::path(
    post,
    path = "/api/v1/config/keep_streaming",
    tag = "Desktop",
    summary = "Set Keep Streaming Setting",
    description = "Updates the persistent desktop GUI setting for background streaming when the window is closed.",
    request_body = KeepStreamingPayload,
    responses(
        (status = 200, description = "Setting saved successfully", body = SetKeepStreamingResponse)
    )
)]
pub async fn handle_api_set_keep_streaming(
    Json(payload): Json<KeepStreamingPayload>,
) -> impl IntoResponse {
    let mut cfg = crate::ui::read_gui_config();
    cfg.keep_streaming = payload.keep;
    let ok = crate::ui::save_gui_config(&cfg).is_ok();
    Json(SetKeepStreamingResponse {
        ok,
        keep: payload.keep,
    })
}
