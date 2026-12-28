use crate::state::{APP_VERSION, BUILD_TIME_UTC, GIT_SHA, REPOSITORY_URL};

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, utoipa::ToSchema, PartialEq, Eq)]
pub struct ToggleResponse {
    #[schema(example = true)]
    pub ok: bool,
    #[schema(example = true)]
    pub enabled: bool,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, utoipa::ToSchema, PartialEq, Eq)]
pub struct ThemeReloadResponse {
    #[schema(example = true)]
    pub ok: bool,
    pub theme: crate::server::theme::ThemePalette,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, utoipa::ToSchema, PartialEq, Eq)]
pub struct CopyResponse {
    #[schema(example = true)]
    pub ok: bool,
    #[schema(example = true)]
    pub copied: bool,
    #[schema(example = "http://192.168.1.100:9697")]
    pub url: String,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, utoipa::ToSchema, PartialEq, Eq)]
pub struct KeepStreamingResponse {
    #[schema(example = false)]
    pub keep: bool,
}

#[derive(Debug, Clone, serde::Deserialize, serde::Serialize, utoipa::ToSchema, PartialEq, Eq)]
pub struct KeepStreamingPayload {
    #[schema(example = true)]
    pub keep: bool,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, utoipa::ToSchema, PartialEq, Eq)]
pub struct SetKeepStreamingResponse {
    #[schema(example = true)]
    pub ok: bool,
    #[schema(example = true)]
    pub keep: bool,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, utoipa::ToSchema, PartialEq, Eq)]
pub struct VersionResponse {
    #[schema(example = "0.6.0")]
    pub version: &'static str,
    #[schema(example = "93c1391")]
    pub git_sha: &'static str,
    #[schema(example = "2026-12-28T00:00:00Z")]
    pub build_time_utc: &'static str,
    #[schema(example = "https://github.com/rodvieirasilva/soundthis/releases/tag/v0.6.0")]
    pub release_url: String,
}

impl VersionResponse {
    pub fn current() -> Self {
        Self {
            version: APP_VERSION,
            git_sha: GIT_SHA,
            build_time_utc: BUILD_TIME_UTC,
            release_url: format!("{REPOSITORY_URL}/releases/tag/v{APP_VERSION}"),
        }
    }
}
