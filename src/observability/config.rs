use serde::{Deserialize, Serialize};
use std::fmt;
use std::path::Path;

pub const DEFAULT_OTLP_ENDPOINT: &str = "http://observe.home.arpa/api/default/v1/logs";
pub const DEFAULT_STREAM: &str = "homelab_logs";
pub const DEFAULT_SERVICE: &str = "soundthis";
pub const DEFAULT_ENV: &str = "homelab";
pub const DEFAULT_RUM_SITE: &str = "observe.home.arpa";
pub const DEFAULT_LOG_LEVEL: &str = "info";
pub const DEFAULT_LOG_FORMAT: &str = "json";
pub const DEFAULT_QUEUE_CAPACITY: usize = 1024;
pub const DEFAULT_EXPORT_TIMEOUT_MS: u64 = 5000;

fn default_otlp_endpoint() -> String {
    DEFAULT_OTLP_ENDPOINT.to_string()
}
fn default_stream() -> String {
    DEFAULT_STREAM.to_string()
}
fn default_service() -> String {
    DEFAULT_SERVICE.to_string()
}
fn default_env() -> String {
    DEFAULT_ENV.to_string()
}
fn default_rum_site() -> String {
    DEFAULT_RUM_SITE.to_string()
}
fn default_log_level() -> String {
    DEFAULT_LOG_LEVEL.to_string()
}
fn default_log_format() -> String {
    DEFAULT_LOG_FORMAT.to_string()
}
fn default_queue_capacity() -> usize {
    DEFAULT_QUEUE_CAPACITY
}
fn default_export_timeout_ms() -> u64 {
    DEFAULT_EXPORT_TIMEOUT_MS
}

/// Project config file section `[observability]`.
///
/// Every value can also be overridden with the matching environment variable; see
/// `README.md` and `.env.example`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ObservabilityConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_otlp_endpoint")]
    pub otlp_endpoint: String,
    #[serde(default = "default_stream")]
    pub stream: String,
    #[serde(default = "default_rum_site")]
    pub rum_site: String,
    #[serde(default = "default_service")]
    pub service: String,
    #[serde(default = "default_env")]
    pub env: String,
    #[serde(default)]
    pub host: String,
    #[serde(default)]
    pub instance_id: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub git_sha: String,
    #[serde(default)]
    pub release_datetime: String,
    #[serde(default = "default_log_level")]
    pub log_level: String,
    #[serde(default = "default_log_format")]
    pub log_format: String,
    #[serde(default = "default_queue_capacity")]
    pub queue_capacity: usize,
    #[serde(default = "default_export_timeout_ms")]
    pub export_timeout_ms: u64,
}

impl Default for ObservabilityConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            otlp_endpoint: default_otlp_endpoint(),
            stream: default_stream(),
            rum_site: default_rum_site(),
            service: default_service(),
            env: default_env(),
            host: String::new(),
            instance_id: String::new(),
            version: String::new(),
            git_sha: String::new(),
            release_datetime: String::new(),
            log_level: default_log_level(),
            log_format: default_log_format(),
            queue_capacity: default_queue_capacity(),
            export_timeout_ms: default_export_timeout_ms(),
        }
    }
}

/// Runtime-resolved observability configuration (config file + env + build metadata).
#[derive(Clone, PartialEq, Eq)]
pub struct ResolvedConfig {
    pub enabled: bool,
    pub otlp_endpoint: String,
    pub stream: String,
    pub rum_site: String,
    pub service: String,
    pub env: String,
    pub host: String,
    pub instance_id: String,
    pub version: String,
    pub git_sha: String,
    pub release_datetime: String,
    pub log_level: String,
    pub log_format: String,
    pub queue_capacity: usize,
    pub export_timeout_ms: u64,
    pub openobserve_user: Option<String>,
    pub openobserve_password: Option<String>,
}

impl fmt::Debug for ResolvedConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ResolvedConfig")
            .field("enabled", &self.enabled)
            .field("otlp_endpoint", &self.otlp_endpoint)
            .field("stream", &self.stream)
            .field("rum_site", &self.rum_site)
            .field("service", &self.service)
            .field("env", &self.env)
            .field("host", &self.host)
            .field("instance_id", &self.instance_id)
            .field("version", &self.version)
            .field("git_sha", &self.git_sha)
            .field("release_datetime", &self.release_datetime)
            .field("log_level", &self.log_level)
            .field("log_format", &self.log_format)
            .field("queue_capacity", &self.queue_capacity)
            .field("export_timeout_ms", &self.export_timeout_ms)
            .field("openobserve_user", &self.openobserve_user)
            .field(
                "openobserve_password",
                &self.openobserve_password.as_ref().map(|_| "[REDACTED]"),
            )
            .finish()
    }
}

/// Resolves the configuration from the `[observability]` section and process environment.
pub fn resolve_config(settings: &ObservabilityConfig) -> ResolvedConfig {
    resolve_config_with(settings, &|key| std::env::var(key).ok(), &os_hostname())
}

/// Pure resolution function so the precedence rules can be unit-tested without touching the process env.
pub fn resolve_config_with(
    settings: &ObservabilityConfig,
    env: &dyn Fn(&str) -> Option<String>,
    os_host: &str,
) -> ResolvedConfig {
    let non_empty = |key: &str| -> Option<String> {
        env(key)
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
    };

    let enabled = non_empty("OBSERVABILITY_ENABLED")
        .and_then(|v| parse_bool(&v))
        .unwrap_or(settings.enabled);

    let otlp_endpoint =
        non_empty("OBSERVABILITY_OTLP_ENDPOINT").unwrap_or_else(|| settings.otlp_endpoint.clone());
    let otlp_endpoint = if otlp_endpoint.trim().is_empty() {
        default_otlp_endpoint()
    } else {
        otlp_endpoint.trim().to_string()
    };

    let stream = non_empty("OBSERVABILITY_STREAM").unwrap_or_else(|| settings.stream.clone());
    let stream = if stream.trim().is_empty() {
        default_stream()
    } else {
        stream.trim().to_string()
    };

    let rum_site = non_empty("OBSERVABILITY_RUM_SITE")
        .or_else(|| {
            (!settings.rum_site.trim().is_empty()).then(|| settings.rum_site.trim().to_string())
        })
        .unwrap_or_else(default_rum_site);
    let rum_site = rum_site.trim().trim_end_matches('/').to_string();

    let service = non_empty("OBSERVABILITY_SERVICE")
        .or_else(|| {
            (!settings.service.trim().is_empty()).then(|| settings.service.trim().to_string())
        })
        .unwrap_or_else(default_service);

    let env_name = non_empty("OBSERVABILITY_ENV")
        .or_else(|| (!settings.env.trim().is_empty()).then(|| settings.env.trim().to_string()))
        .unwrap_or_else(default_env);

    let host = non_empty("OBSERVABILITY_HOST")
        .or_else(|| (!settings.host.trim().is_empty()).then(|| settings.host.trim().to_string()))
        .unwrap_or_else(|| {
            if os_host.trim().is_empty() {
                "unknown".to_string()
            } else {
                os_host.trim().to_string()
            }
        });

    let instance_id = non_empty("OBSERVABILITY_INSTANCE_ID")
        .or_else(|| {
            (!settings.instance_id.trim().is_empty())
                .then(|| settings.instance_id.trim().to_string())
        })
        .unwrap_or_else(|| format!("{service}@{host}"));

    let version = non_empty("OBSERVABILITY_VERSION")
        .or_else(|| {
            (!settings.version.trim().is_empty()).then(|| settings.version.trim().to_string())
        })
        .unwrap_or_else(|| crate::state::APP_VERSION.to_string());

    let git_sha = non_empty("OBSERVABILITY_GIT_SHA")
        .or_else(|| {
            (!settings.git_sha.trim().is_empty()).then(|| settings.git_sha.trim().to_string())
        })
        .unwrap_or_else(|| crate::state::GIT_SHA.to_string());

    let release_datetime = non_empty("OBSERVABILITY_RELEASE_DATETIME")
        .or_else(|| {
            (!settings.release_datetime.trim().is_empty())
                .then(|| settings.release_datetime.trim().to_string())
        })
        .unwrap_or_else(|| crate::state::BUILD_TIME_UTC.to_string());

    let log_level = non_empty("OBSERVABILITY_LOG_LEVEL")
        .or_else(|| non_empty("LOG_LEVEL"))
        .or_else(|| non_empty("RUST_LOG"))
        .or_else(|| {
            (!settings.log_level.trim().is_empty()).then(|| settings.log_level.trim().to_string())
        })
        .unwrap_or_else(default_log_level);

    let log_format = non_empty("OBSERVABILITY_LOG_FORMAT")
        .or_else(|| non_empty("LOG_FORMAT"))
        .or_else(|| {
            (!settings.log_format.trim().is_empty()).then(|| settings.log_format.trim().to_string())
        })
        .unwrap_or_else(default_log_format)
        .to_ascii_lowercase();
    let log_format = if log_format == "text" {
        "text".to_string()
    } else {
        "json".to_string()
    };

    let queue_capacity = non_empty("OBSERVABILITY_QUEUE_CAPACITY")
        .and_then(|v| v.parse::<usize>().ok())
        .filter(|v| *v > 0)
        .unwrap_or(settings.queue_capacity.max(1));

    let export_timeout_ms = non_empty("OBSERVABILITY_EXPORT_TIMEOUT_MS")
        .and_then(|v| v.parse::<u64>().ok())
        .filter(|v| *v > 0)
        .unwrap_or(settings.export_timeout_ms.max(1));

    let openobserve_user = non_empty("OPENOBSERVE_USER");
    let openobserve_password = non_empty("OPENOBSERVE_PASSWORD");

    ResolvedConfig {
        enabled,
        otlp_endpoint,
        stream,
        rum_site,
        service,
        env: env_name,
        host,
        instance_id,
        version,
        git_sha,
        release_datetime,
        log_level,
        log_format,
        queue_capacity,
        export_timeout_ms,
        openobserve_user,
        openobserve_password,
    }
}

pub fn parse_bool(value: &str) -> Option<bool> {
    match value.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Some(true),
        "0" | "false" | "no" | "off" => Some(false),
        _ => None,
    }
}

/// Reads the machine hostname from `/etc/hostname`, falling back to `$HOSTNAME`.
pub fn os_hostname() -> String {
    if let Ok(content) = std::fs::read_to_string("/etc/hostname") {
        let trimmed = content.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    if let Ok(host) = std::env::var("HOSTNAME") {
        let trimmed = host.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    "unknown".to_string()
}

/// Parses a simple `.env` file into `(key, value)` pairs (ignores comments/blank lines,
/// supports `export ` prefix and single/double quoting).
pub fn parse_dotenv(content: &str) -> Vec<(String, String)> {
    let mut entries = Vec::new();
    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line = line.strip_prefix("export ").unwrap_or(line).trim();
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        if key.is_empty() || !key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            continue;
        }
        let mut value = value.trim().to_string();
        if value.len() >= 2
            && ((value.starts_with('"') && value.ends_with('"'))
                || (value.starts_with('\'') && value.ends_with('\'')))
        {
            value = value[1..value.len() - 1].to_string();
        }
        entries.push((key.to_string(), value));
    }
    entries
}

/// Loads `.env` (current directory) and `~/.config/soundthis/.env` into the process
/// environment without overriding variables that are already set.
///
/// Skipped when running under `cargo test` / CI so local deployment secrets never leak into tests.
pub fn load_dotenv() {
    if std::env::var_os("CARGO_MANIFEST_DIR").is_some() || std::env::var_os("CI").is_some() {
        return;
    }
    let candidates = [
        std::path::PathBuf::from(".env"),
        crate::config::xdg_config_home().join("soundthis/.env"),
    ];
    for path in candidates {
        load_dotenv_from(&path);
    }
}

/// Loads a single `.env` file into the process environment, returning the number of variables set.
pub fn load_dotenv_from(path: &Path) -> usize {
    let Ok(content) = std::fs::read_to_string(path) else {
        return 0;
    };
    let mut set = 0usize;
    for (key, value) in parse_dotenv(&content) {
        if std::env::var_os(&key).is_none() {
            std::env::set_var(&key, value);
            set += 1;
        }
    }
    set
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn env_map(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let map: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        move |key: &str| map.get(key).cloned()
    }

    #[test]
    fn defaults_are_documented_and_export_disabled() {
        let cfg = resolve_config_with(&ObservabilityConfig::default(), &|_| None, "asus");
        assert!(!cfg.enabled);
        assert_eq!(
            cfg.otlp_endpoint,
            "http://observe.home.arpa/api/default/v1/logs"
        );
        assert_eq!(cfg.stream, "homelab_logs");
        assert_eq!(cfg.rum_site, "observe.home.arpa");
        assert_eq!(cfg.service, "soundthis");
        assert_eq!(cfg.env, "homelab");
        assert_eq!(cfg.host, "asus");
        assert_eq!(cfg.instance_id, "soundthis@asus");
        assert_eq!(cfg.version, crate::state::APP_VERSION);
        assert_eq!(cfg.git_sha, crate::state::GIT_SHA);
        assert_eq!(cfg.release_datetime, crate::state::BUILD_TIME_UTC);
        assert_eq!(cfg.log_level, "info");
        assert_eq!(cfg.log_format, "json");
        assert_eq!(cfg.queue_capacity, 1024);
        assert_eq!(cfg.export_timeout_ms, 5000);
        assert!(cfg.openobserve_user.is_none());
        assert!(cfg.openobserve_password.is_none());
    }

    #[test]
    fn env_overrides_all_settings() {
        let env = env_map(&[
            ("OBSERVABILITY_ENABLED", "true"),
            (
                "OBSERVABILITY_OTLP_ENDPOINT",
                "http://collector:4318/v1/logs",
            ),
            ("OBSERVABILITY_STREAM", "custom_logs"),
            ("OBSERVABILITY_RUM_SITE", "observe.example.test:5080/"),
            ("OBSERVABILITY_SERVICE", "soundthis-custom"),
            ("OBSERVABILITY_ENV", "dev"),
            ("OBSERVABILITY_HOST", "asus"),
            ("OBSERVABILITY_INSTANCE_ID", "inst-1"),
            ("OBSERVABILITY_VERSION", "1.2.3"),
            ("OBSERVABILITY_GIT_SHA", "abc1234"),
            ("OBSERVABILITY_RELEASE_DATETIME", "2027-01-01T00:00:00Z"),
            ("OBSERVABILITY_LOG_LEVEL", "debug"),
            ("OBSERVABILITY_LOG_FORMAT", "text"),
            ("OBSERVABILITY_QUEUE_CAPACITY", "32"),
            ("OBSERVABILITY_EXPORT_TIMEOUT_MS", "1500"),
            ("OPENOBSERVE_USER", "u"),
            ("OPENOBSERVE_PASSWORD", "p"),
        ]);
        let cfg = resolve_config_with(&ObservabilityConfig::default(), &env, "other-host");
        assert!(cfg.enabled);
        assert_eq!(cfg.otlp_endpoint, "http://collector:4318/v1/logs");
        assert_eq!(cfg.stream, "custom_logs");
        assert_eq!(cfg.rum_site, "observe.example.test:5080");
        assert_eq!(cfg.service, "soundthis-custom");
        assert_eq!(cfg.env, "dev");
        assert_eq!(cfg.host, "asus");
        assert_eq!(cfg.instance_id, "inst-1");
        assert_eq!(cfg.version, "1.2.3");
        assert_eq!(cfg.git_sha, "abc1234");
        assert_eq!(cfg.release_datetime, "2027-01-01T00:00:00Z");
        assert_eq!(cfg.log_level, "debug");
        assert_eq!(cfg.log_format, "text");
        assert_eq!(cfg.queue_capacity, 32);
        assert_eq!(cfg.export_timeout_ms, 1500);
        assert_eq!(cfg.openobserve_user.as_deref(), Some("u"));
        assert_eq!(cfg.openobserve_password.as_deref(), Some("p"));
    }

    #[test]
    fn log_level_precedence_and_invalid_values() {
        // OBSERVABILITY_LOG_LEVEL > LOG_LEVEL > RUST_LOG
        let env = env_map(&[
            ("OBSERVABILITY_LOG_LEVEL", "trace"),
            ("LOG_LEVEL", "debug"),
            ("RUST_LOG", "warn"),
        ]);
        let cfg = resolve_config_with(&ObservabilityConfig::default(), &env, "asus");
        assert_eq!(cfg.log_level, "trace");

        let env = env_map(&[("LOG_LEVEL", "debug"), ("RUST_LOG", "warn")]);
        let cfg = resolve_config_with(&ObservabilityConfig::default(), &env, "asus");
        assert_eq!(cfg.log_level, "debug");

        let env = env_map(&[("RUST_LOG", "warn")]);
        let cfg = resolve_config_with(&ObservabilityConfig::default(), &env, "asus");
        assert_eq!(cfg.log_level, "warn");

        // Invalid boolean / numbers keep defaults; invalid log format falls back to json
        let env = env_map(&[
            ("OBSERVABILITY_ENABLED", "maybe"),
            ("OBSERVABILITY_QUEUE_CAPACITY", "0"),
            ("OBSERVABILITY_LOG_FORMAT", "xml"),
        ]);
        let cfg = resolve_config_with(&ObservabilityConfig::default(), &env, "asus");
        assert!(!cfg.enabled);
        assert_eq!(cfg.queue_capacity, 1024);
        assert_eq!(cfg.log_format, "json");
    }

    #[test]
    fn config_file_values_are_used_when_env_is_absent() {
        let settings = ObservabilityConfig {
            enabled: true,
            service: "soundthis-file".into(),
            env: "stg".into(),
            host: "file-host".into(),
            ..Default::default()
        };
        let cfg = resolve_config_with(&settings, &|_| None, "os-host");
        assert!(cfg.enabled);
        assert_eq!(cfg.service, "soundthis-file");
        assert_eq!(cfg.env, "stg");
        assert_eq!(cfg.host, "file-host");
        assert_eq!(cfg.instance_id, "soundthis-file@file-host");
    }

    #[test]
    fn parses_bools() {
        assert_eq!(parse_bool("true"), Some(true));
        assert_eq!(parse_bool(" YES "), Some(true));
        assert_eq!(parse_bool("on"), Some(true));
        assert_eq!(parse_bool("1"), Some(true));
        assert_eq!(parse_bool("false"), Some(false));
        assert_eq!(parse_bool("0"), Some(false));
        assert_eq!(parse_bool("off"), Some(false));
        assert_eq!(parse_bool("nope"), None);
    }

    #[test]
    fn parses_dotenv_content() {
        let entries = parse_dotenv(
            "# comment\n\nOBSERVABILITY_ENABLED=true\nexport OBSERVABILITY_SERVICE=\"soundthis\"\nQUOTED='a b'\nINVALID LINE\nBAD-KEY=1\nEMPTY=\n",
        );
        assert_eq!(
            entries,
            vec![
                ("OBSERVABILITY_ENABLED".to_string(), "true".to_string()),
                ("OBSERVABILITY_SERVICE".to_string(), "soundthis".to_string()),
                ("QUOTED".to_string(), "a b".to_string()),
                ("EMPTY".to_string(), String::new()),
            ]
        );
    }

    #[test]
    fn debug_never_prints_password() {
        let env = env_map(&[("OPENOBSERVE_PASSWORD", "super-secret-password")]);
        let cfg = resolve_config_with(&ObservabilityConfig::default(), &env, "asus");
        let rendered = format!("{cfg:?}");
        assert!(!rendered.contains("super-secret-password"));
        assert!(rendered.contains("[REDACTED]"));
    }
}
