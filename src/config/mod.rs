pub mod fs_util;
mod tls;

pub use fs_util::{atomic_write, dirs_home, xdg_config_home, xdg_data_home, xdg_state_home};

use crate::error::SoundThisError;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use tracing::{info, warn};

pub const DEFAULT_PORT: u16 = 9697;
pub const DEFAULT_HOST: &str = "0.0.0.0";
pub const SAMPLE_RATE: u32 = 48000;
pub const CHANNELS: u16 = 2;
// 960 frames * 4 bytes per sample (16-bit stereo) = 3840 bytes (~20ms of audio)
pub const CHUNK_SIZE: usize = 3840;
pub const BROADCAST_CAPACITY: usize = 64;
pub const CONFIG_TEMPLATE: &str = include_str!("../../config/config.toml.template");

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Protocol {
    #[default]
    Http,
    Https,
}

impl Protocol {
    pub fn is_https(&self) -> bool {
        matches!(self, Self::Https)
    }

    pub fn scheme(&self) -> &'static str {
        match self {
            Self::Http => "http",
            Self::Https => "https",
        }
    }

    pub fn ws_scheme(&self) -> &'static str {
        match self {
            Self::Http => "ws",
            Self::Https => "wss",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TlsConfig {
    pub cert_path: Option<PathBuf>,
    pub key_path: Option<PathBuf>,
    #[serde(default = "default_true")]
    pub auto_generate: bool,
}

impl Default for TlsConfig {
    fn default() -> Self {
        Self {
            cert_path: None,
            key_path: None,
            auto_generate: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CorsConfig {
    #[serde(default = "default_origins")]
    pub allow_origins: Vec<String>,
    #[serde(default = "default_methods")]
    pub allow_methods: Vec<String>,
    #[serde(default = "default_headers")]
    pub allow_headers: Vec<String>,
}

impl Default for CorsConfig {
    fn default() -> Self {
        Self {
            allow_origins: default_origins(),
            allow_methods: default_methods(),
            allow_headers: default_headers(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AudioConfig {
    #[serde(default = "default_sample_rate")]
    pub sample_rate: u32,
    #[serde(default = "default_channels")]
    pub channels: u16,
    #[serde(default = "default_chunk_size")]
    pub chunk_size: usize,
    #[serde(default = "default_latency_ms")]
    pub latency_ms: u32,
}

impl Default for AudioConfig {
    fn default() -> Self {
        Self {
            sample_rate: default_sample_rate(),
            channels: default_channels(),
            chunk_size: default_chunk_size(),
            latency_ms: default_latency_ms(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DesktopConfig {
    #[serde(default = "default_true")]
    pub keep_streaming: bool,
}

impl Default for DesktopConfig {
    fn default() -> Self {
        Self {
            keep_streaming: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServerConfig {
    #[serde(default = "default_port")]
    pub port: u16,

    #[serde(default = "default_host")]
    pub host: String,

    #[serde(default)]
    pub protocol: Protocol,

    #[serde(default)]
    pub tls: TlsConfig,

    #[serde(default)]
    pub cors: CorsConfig,

    #[serde(default)]
    pub audio: AudioConfig,

    #[serde(default)]
    pub desktop: DesktopConfig,

    #[serde(default)]
    pub observability: crate::observability::ObservabilityConfig,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            port: default_port(),
            host: default_host(),
            protocol: Protocol::default(),
            tls: TlsConfig::default(),
            cors: CorsConfig::default(),
            audio: AudioConfig::default(),
            desktop: DesktopConfig::default(),
            observability: crate::observability::ObservabilityConfig::default(),
        }
    }
}

fn default_port() -> u16 {
    DEFAULT_PORT
}

fn default_host() -> String {
    DEFAULT_HOST.to_string()
}

fn default_true() -> bool {
    true
}

fn default_origins() -> Vec<String> {
    vec!["*".to_string()]
}

fn default_methods() -> Vec<String> {
    vec!["GET".to_string(), "POST".to_string(), "OPTIONS".to_string()]
}

fn default_headers() -> Vec<String> {
    vec!["*".to_string()]
}

fn default_sample_rate() -> u32 {
    SAMPLE_RATE
}

fn default_channels() -> u16 {
    CHANNELS
}

fn default_chunk_size() -> usize {
    CHUNK_SIZE
}

fn default_latency_ms() -> u32 {
    20
}

impl ServerConfig {
    pub fn config_dir() -> PathBuf {
        xdg_config_home().join("soundthis")
    }

    pub fn default_config_path() -> PathBuf {
        Self::config_dir().join("config.toml")
    }

    pub fn certs_dir() -> PathBuf {
        Self::config_dir().join("certs")
    }

    /// Applies environment variable overrides (`SOUNDTHIS_PORT`, `SOUNDTHIS_HOST`,
    /// `SOUNDTHIS_PROTOCOL`) on top of loaded configuration. CLI flags still take precedence
    /// when applied afterwards.
    pub fn apply_env_overrides(&mut self) {
        if let Ok(port_str) = std::env::var("SOUNDTHIS_PORT") {
            let trimmed = port_str.trim();
            if !trimmed.is_empty() {
                match trimmed.parse::<u16>() {
                    Ok(p) if p > 0 => self.port = p,
                    _ => warn!("Ignoring invalid SOUNDTHIS_PORT value: {trimmed}"),
                }
            }
        }

        if let Ok(host) = std::env::var("SOUNDTHIS_HOST") {
            let trimmed = host.trim();
            if !trimmed.is_empty() {
                self.host = trimmed.to_string();
            }
        }

        if let Ok(proto) = std::env::var("SOUNDTHIS_PROTOCOL") {
            match proto.trim().to_lowercase().as_str() {
                "http" => self.protocol = Protocol::Http,
                "https" => self.protocol = Protocol::Https,
                "" => {}
                other => warn!("Ignoring invalid SOUNDTHIS_PROTOCOL value: {other}"),
            }
        }
    }

    pub fn load_or_create(explicit_path: Option<&Path>) -> Result<Self, SoundThisError> {
        let path = match explicit_path {
            Some(p) => p.to_path_buf(),
            None => Self::default_config_path(),
        };

        if !path.exists() {
            if explicit_path.is_none() {
                Self::validate_template()?;
                let default_content = Self::default_toml_template();
                if let Err(e) = atomic_write(&path, default_content.as_bytes()) {
                    warn!(
                        "Could not write default config to {}: {}",
                        path.display(),
                        e
                    );
                } else {
                    info!("Created default configuration file at {}", path.display());
                }
            }
            return Ok(Self::default());
        }

        let content = fs::read_to_string(&path).map_err(SoundThisError::Io)?;

        toml::from_str(&content).map_err(|e| {
            SoundThisError::Installer(format!(
                "Failed to parse TOML configuration from {}: {e}",
                path.display()
            ))
        })
    }

    pub fn validate_template() -> Result<(), SoundThisError> {
        let parsed: Self = toml::from_str(CONFIG_TEMPLATE).map_err(|e| {
            SoundThisError::Installer(format!("Default config template is invalid TOML: {e}"))
        })?;

        if parsed.port == 0 {
            return Err(SoundThisError::Installer(
                "Config template must specify a non-zero port".into(),
            ));
        }

        if !CONFIG_TEMPLATE.contains("[tls]")
            || !CONFIG_TEMPLATE.contains("[cors]")
            || !CONFIG_TEMPLATE.contains("[audio]")
            || !CONFIG_TEMPLATE.contains("[desktop]")
            || !CONFIG_TEMPLATE.contains("[observability]")
        {
            return Err(SoundThisError::Installer(
                "Config template missing standard configuration sections".into(),
            ));
        }

        Ok(())
    }

    pub fn default_toml_template() -> &'static str {
        CONFIG_TEMPLATE
    }

    pub fn read_keep_streaming() -> bool {
        Self::load_or_create(None)
            .map(|c| c.desktop.keep_streaming)
            .unwrap_or(true)
    }

    pub fn set_keep_streaming(keep: bool) -> Result<(), SoundThisError> {
        let path = Self::default_config_path();
        let existing = if path.exists() {
            fs::read_to_string(&path).unwrap_or_default()
        } else {
            Self::default_toml_template().to_string()
        };

        let updated = update_keep_streaming_in_toml(&existing, keep);
        atomic_write(&path, updated.as_bytes()).map_err(SoundThisError::Io)
    }
}

pub fn update_keep_streaming_in_toml(content: &str, keep: bool) -> String {
    let mut in_desktop_section = false;
    let mut replaced = false;
    let mut lines = Vec::new();

    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_desktop_section = trimmed == "[desktop]";
        }
        if in_desktop_section && trimmed.starts_with("keep_streaming") {
            lines.push(format!("keep_streaming = {keep}"));
            replaced = true;
        } else {
            lines.push(line.to_string());
        }
    }

    if !replaced {
        if !content.contains("[desktop]") {
            lines.push(String::new());
            lines.push("[desktop]".to_string());
        }
        lines.push(format!("keep_streaming = {keep}"));
    }

    lines.join("\n") + "\n"
}
