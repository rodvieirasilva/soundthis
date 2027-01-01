use crate::observability::config::{
    load_dotenv, resolve_config, ObservabilityConfig, ResolvedConfig,
};
use crate::observability::exporter::{severity_number, severity_text, ExporterHandle, LogEntry};
use crate::observability::redaction::{
    is_sensitive_key, redact_json, sanitize_and_redact, sanitize_text, MAX_FIELD_CHARS,
    MAX_STACKTRACE_CHARS, REDACTED,
};
use crate::observability::time::{format_rfc3339_millis_from_nanos, now_unix_nanos};
use serde_json::{Map, Value};
use std::io::Write;
use std::sync::{Arc, Once, OnceLock};
use tracing::field::{Field, Visit};
use tracing::span::Attributes;
use tracing::Subscriber;
use tracing_subscriber::layer::{Context, Layer, SubscriberExt};
use tracing_subscriber::registry::{LookupSpan, SpanRef};
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::EnvFilter;

static INIT: Once = Once::new();
static INSTALLED_CONFIG: OnceLock<ResolvedConfig> = OnceLock::new();

#[derive(Clone, Default)]
struct SpanFields(Map<String, Value>);

struct FieldVisitor {
    fields: Map<String, Value>,
}

impl FieldVisitor {
    fn new() -> Self {
        Self { fields: Map::new() }
    }
}

impl Visit for FieldVisitor {
    fn record_f64(&mut self, field: &Field, value: f64) {
        self.fields
            .insert(field.name().to_string(), Value::from(value));
    }

    fn record_i64(&mut self, field: &Field, value: i64) {
        self.fields
            .insert(field.name().to_string(), Value::from(value));
    }

    fn record_u64(&mut self, field: &Field, value: u64) {
        self.fields
            .insert(field.name().to_string(), Value::from(value));
    }

    fn record_i128(&mut self, field: &Field, value: i128) {
        self.fields
            .insert(field.name().to_string(), Value::from(value as i64));
    }

    fn record_u128(&mut self, field: &Field, value: u128) {
        self.fields
            .insert(field.name().to_string(), Value::from(value as u64));
    }

    fn record_bool(&mut self, field: &Field, value: bool) {
        self.fields
            .insert(field.name().to_string(), Value::from(value));
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        self.fields
            .insert(field.name().to_string(), Value::String(value.to_string()));
    }

    fn record_error(&mut self, field: &Field, value: &(dyn std::error::Error + 'static)) {
        self.fields
            .insert(field.name().to_string(), Value::String(value.to_string()));
    }

    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        self.fields.insert(
            field.name().to_string(),
            Value::String(format!("{value:?}")),
        );
    }
}

fn collect_span_fields<S>(span: &SpanRef<'_, S>) -> Option<Map<String, Value>>
where
    S: for<'a> LookupSpan<'a>,
{
    span.extensions()
        .get::<SpanFields>()
        .map(|fields| fields.0.clone())
}

/// Builds the canonical flat JSON log record from resource config + event fields.
pub fn build_log_record(
    config: &ResolvedConfig,
    level: &str,
    target: &str,
    mut fields: Map<String, Value>,
    now_nanos: u128,
) -> Map<String, Value> {
    let level_lower = level.to_ascii_lowercase();
    let mut record = Map::new();
    record.insert(
        "timestamp".to_string(),
        Value::String(format_rfc3339_millis_from_nanos(now_nanos)),
    );
    record.insert(
        "observed_timestamp".to_string(),
        Value::String(format_rfc3339_millis_from_nanos(now_unix_nanos())),
    );
    record.insert("level".to_string(), Value::String(level_lower.clone()));
    record.insert(
        "severity_text".to_string(),
        Value::String(severity_text(&level_lower)),
    );
    record.insert(
        "severity_number".to_string(),
        Value::from(severity_number(&level_lower)),
    );
    record.insert("service".to_string(), Value::String(config.service.clone()));
    record.insert("env".to_string(), Value::String(config.env.clone()));
    record.insert("host".to_string(), Value::String(config.host.clone()));
    record.insert(
        "instance".to_string(),
        Value::String(config.instance_id.clone()),
    );
    record.insert("version".to_string(), Value::String(config.version.clone()));
    record.insert("git_sha".to_string(), Value::String(config.git_sha.clone()));
    record.insert(
        "release_datetime".to_string(),
        Value::String(config.release_datetime.clone()),
    );
    record.insert("logger".to_string(), Value::String(target.to_string()));

    let secrets: Vec<&str> = config
        .openobserve_password
        .as_deref()
        .into_iter()
        .filter(|s| s.len() >= 4)
        .collect();

    let raw_message = fields.remove("message");
    let message = match raw_message {
        Some(Value::String(s)) => s,
        Some(other) => other.to_string(),
        None => String::new(),
    };

    for (key, value) in fields {
        if is_sensitive_key(&key) {
            record.insert(key, Value::String(REDACTED.to_string()));
            continue;
        }
        let canonical_key = match key.as_str() {
            "exception_type" => "exception.type",
            "exception_message" => "exception.message",
            "exception_stacktrace" => "exception.stacktrace",
            other => other,
        };
        let max_chars = if canonical_key.starts_with("exception.") {
            MAX_STACKTRACE_CHARS
        } else {
            MAX_FIELD_CHARS
        };
        record.insert(
            canonical_key.to_string(),
            redact_json(value, &secrets, max_chars),
        );
    }

    let clean_message = sanitize_and_redact(&message, &secrets, MAX_FIELD_CHARS);
    record.insert("message".to_string(), Value::String(clean_message));

    if matches!(level_lower.as_str(), "error" | "fatal" | "critical") {
        if !record.contains_key("exception.type") {
            record.insert(
                "exception.type".to_string(),
                Value::String("Error".to_string()),
            );
        }
        if !record.contains_key("exception.message") {
            let msg = record
                .get("message")
                .cloned()
                .unwrap_or_else(|| Value::String(String::new()));
            record.insert("exception.message".to_string(), msg);
        }
        if !record.contains_key("exception.stacktrace") {
            let stack = std::backtrace::Backtrace::force_capture().to_string();
            record.insert(
                "exception.stacktrace".to_string(),
                Value::String(sanitize_text(&stack, MAX_STACKTRACE_CHARS)),
            );
        }
        if !record.contains_key("event_name") {
            record.insert(
                "event_name".to_string(),
                Value::String("exception".to_string()),
            );
        }
        if !record.contains_key("error") {
            if let Some(msg) = record.get("exception.message").cloned() {
                record.insert("error".to_string(), msg);
            }
        }
    }

    record
}

/// Writes a JSON log line directly to stderr without going through the exporter.
/// Used by the exporter itself to avoid a feedback loop on failure.
pub fn write_json_line_to_stderr(line: &str) {
    let mut stderr = std::io::stderr().lock();
    let _ = stderr.write_all(line.as_bytes());
    let _ = stderr.write_all(b"\n");
}

/// Writes a structured warning line directly to stderr (never forwarded to OTLP).
pub fn write_exporter_warning(
    config: &ResolvedConfig,
    message: &str,
    extra_key: &str,
    extra_value: i64,
) {
    let mut fields = Map::new();
    fields.insert("message".to_string(), Value::String(message.to_string()));
    fields.insert(extra_key.to_string(), Value::from(extra_value));
    let record = build_log_record(
        config,
        "warn",
        "soundthis::observability::exporter",
        fields,
        now_unix_nanos(),
    );
    if let Ok(line) = serde_json::to_string(&record) {
        write_json_line_to_stderr(&line);
    }
}

/// Returns the resolved observability configuration installed for this process, if any.
pub fn installed_config() -> Option<&'static ResolvedConfig> {
    INSTALLED_CONFIG.get()
}

struct JsonLogLayer {
    config: Arc<ResolvedConfig>,
    exporter: Option<ExporterHandle>,
}

impl<S> Layer<S> for JsonLogLayer
where
    S: Subscriber + for<'a> LookupSpan<'a>,
{
    fn on_new_span(&self, attrs: &Attributes<'_>, id: &tracing::span::Id, ctx: Context<'_, S>) {
        let mut visitor = FieldVisitor::new();
        attrs.record(&mut visitor);
        if let Some(span) = ctx.span(id) {
            span.extensions_mut().insert(SpanFields(visitor.fields));
        }
    }

    fn on_event(&self, event: &tracing::Event<'_>, ctx: Context<'_, S>) {
        let mut fields = Map::new();
        if let Some(scope) = ctx.event_scope(event) {
            for span in scope.from_root() {
                if let Some(span_fields) = collect_span_fields(&span) {
                    for (key, value) in span_fields {
                        fields.insert(key, value);
                    }
                }
            }
        }
        let mut visitor = FieldVisitor::new();
        event.record(&mut visitor);
        for (key, value) in visitor.fields {
            fields.insert(key, value);
        }

        let level = event.metadata().level().as_str().to_ascii_lowercase();
        let target = event.metadata().target();
        let timestamp_unix_nanos = now_unix_nanos();
        let record = build_log_record(&self.config, &level, target, fields, timestamp_unix_nanos);
        let line = match serde_json::to_string(&record) {
            Ok(line) => line,
            Err(err) => format!(
                "{{\"level\":\"error\",\"message\":\"failed to serialize log record\",\"error\":\"{}\"}}",
                err.to_string().replace('"', "'")
            ),
        };
        write_json_line_to_stderr(&line);

        if let Some(exporter) = &self.exporter {
            let trace_id = record
                .get("trace_id")
                .and_then(Value::as_str)
                .map(str::to_string);
            let span_id = record
                .get("span_id")
                .and_then(Value::as_str)
                .map(str::to_string);
            exporter.try_enqueue(LogEntry {
                timestamp_unix_nanos,
                level,
                line,
                service: self.config.service.clone(),
                trace_id,
                span_id,
            });
        }
    }
}

/// Initializes structured logging with defaults + process environment.
pub fn init_logging() {
    init_logging_with_config(&ObservabilityConfig::default());
}

/// Initializes structured logging using the `[observability]` config section plus env overrides.
///
/// Safe to call multiple times: only the first call installs the subscriber.
pub fn init_logging_with_config(settings: &ObservabilityConfig) {
    INIT.call_once(|| {
        load_dotenv();
        let config = resolve_config(settings);
        let exporter = if config.enabled {
            match crate::observability::exporter::spawn_exporter(Arc::new(config.clone())) {
                Some(handle) => Some(handle),
                None => {
                    let record = build_log_record(
                        &config,
                        "warn",
                        "soundthis::observability",
                        Map::from_iter([(
                            "message".to_string(),
                            Value::String(
                                "OBSERVABILITY_ENABLED=true but no Tokio runtime is available; OTLP log export disabled"
                                    .to_string(),
                            ),
                        )]),
                        now_unix_nanos(),
                    );
                    if let Ok(line) = serde_json::to_string(&record) {
                        write_json_line_to_stderr(&line);
                    }
                    None
                }
            }
        } else {
            None
        };

        let filter = EnvFilter::try_new(&config.log_level)
            .unwrap_or_else(|_| EnvFilter::new("info"));

        if config.log_format == "text" {
            let _ = tracing_subscriber::fmt()
                .with_env_filter(filter)
                .with_writer(std::io::stderr)
                .try_init();
        } else {
            let layer = JsonLogLayer {
                config: Arc::new(config.clone()),
                exporter,
            };
            let _ = tracing_subscriber::registry()
                .with(filter)
                .with(layer)
                .try_init();
        }

        let _ = INSTALLED_CONFIG.set(config.clone());
        tracing::info!(
            otlp_export_enabled = config.enabled,
            otlp_endpoint = %config.otlp_endpoint,
            stream = %config.stream,
            log_format = %config.log_format,
            log_level = %config.log_level,
            "observability logging initialized"
        );
    });
}

/// Logs an error as ONE structured record with `exception.type`,
/// `exception.message` and `exception.stacktrace`.
pub fn log_exception<E: std::error::Error + 'static>(err: &E, message: &str) {
    let (exception_type, exception_message, exception_stacktrace) = format_exception(err);
    tracing::error!(
        exception_type = %exception_type,
        exception_message = %exception_message,
        exception_stacktrace = %exception_stacktrace,
        "{}",
        message
    );
}

/// Logs an error message without a Rust `Error` value (e.g. a `Result<_, String>`).
pub fn log_exception_message(exception_type: &str, message: &str, context: &str) {
    tracing::error!(
        exception_type = %exception_type,
        exception_message = %message,
        exception_stacktrace = %message,
        "{}",
        context
    );
}

/// Formats an error (including its source chain and a backtrace) for exception fields.
pub fn format_exception<E: std::error::Error + 'static>(err: &E) -> (String, String, String) {
    let exception_type = std::any::type_name::<E>().to_string();
    let exception_message = err.to_string();
    let mut stack = format!("{exception_type}: {exception_message}\n");
    let mut source = err.source();
    while let Some(cause) = source {
        stack.push_str(&format!("caused by: {cause}\n"));
        source = cause.source();
    }
    stack.push_str(&std::backtrace::Backtrace::force_capture().to_string());
    (exception_type, exception_message, stack)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::observability::config::resolve_config_with;
    use std::collections::HashMap;

    fn test_config() -> ResolvedConfig {
        let map: HashMap<String, String> = [
            ("OBSERVABILITY_ENABLED", "true"),
            ("OBSERVABILITY_SERVICE", "soundthis"),
            ("OBSERVABILITY_ENV", "homelab"),
            ("OBSERVABILITY_HOST", "asus"),
            ("OBSERVABILITY_VERSION", "0.7.0"),
            ("OBSERVABILITY_GIT_SHA", "abc1234"),
            ("OBSERVABILITY_RELEASE_DATETIME", "2027-01-01T00:00:00Z"),
            ("OPENOBSERVE_PASSWORD", "super-secret-pass"),
        ]
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
        resolve_config_with(
            &ObservabilityConfig::default(),
            &move |key| map.get(key).cloned(),
            "asus",
        )
    }

    fn field<'a>(record: &'a Map<String, Value>, key: &str) -> &'a str {
        record
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or_else(|| panic!("missing field {key}"))
    }

    #[test]
    fn record_contains_resource_and_request_fields() {
        let cfg = test_config();
        let mut fields = Map::new();
        fields.insert("message".into(), Value::String("GET /api".into()));
        fields.insert("request_id".into(), Value::String("req-1".into()));
        fields.insert("trace_id".into(), Value::String("trace-1".into()));
        fields.insert("span_id".into(), Value::String("span-1".into()));
        fields.insert("endpoint".into(), Value::String("/api/v1/status".into()));
        fields.insert("http_method".into(), Value::String("GET".into()));
        fields.insert("http_status".into(), Value::from(200));
        fields.insert("duration_ms".into(), Value::from(1.25));

        let record = build_log_record(
            &cfg,
            "info",
            "soundthis::http",
            fields,
            1_700_000_000_000_000_000,
        );

        assert_eq!(field(&record, "timestamp"), "2023-11-14T22:13:20.000Z");
        assert_eq!(field(&record, "level"), "info");
        assert_eq!(field(&record, "severity_text"), "INFO");
        assert_eq!(record.get("severity_number"), Some(&Value::from(9)));
        assert_eq!(field(&record, "service"), "soundthis");
        assert_eq!(field(&record, "env"), "homelab");
        assert_eq!(field(&record, "host"), "asus");
        assert_eq!(field(&record, "instance"), "soundthis@asus");
        assert_eq!(field(&record, "version"), "0.7.0");
        assert_eq!(field(&record, "git_sha"), "abc1234");
        assert_eq!(field(&record, "release_datetime"), "2027-01-01T00:00:00Z");
        assert_eq!(field(&record, "logger"), "soundthis::http");
        assert_eq!(field(&record, "message"), "GET /api");
        assert_eq!(field(&record, "request_id"), "req-1");
        assert_eq!(field(&record, "trace_id"), "trace-1");
        assert_eq!(field(&record, "span_id"), "span-1");
        assert_eq!(field(&record, "endpoint"), "/api/v1/status");
        assert_eq!(field(&record, "http_method"), "GET");
        assert_eq!(record.get("http_status"), Some(&Value::from(200)));
        assert_eq!(record.get("duration_ms"), Some(&Value::from(1.25)));
    }

    #[test]
    fn error_record_gets_exception_fields() {
        let cfg = test_config();
        let mut fields = Map::new();
        fields.insert(
            "message".into(),
            Value::String("boom with super-secret-pass".into()),
        );
        fields.insert(
            "exception_type".into(),
            Value::String("std::io::Error".into()),
        );
        fields.insert(
            "exception_message".into(),
            Value::String("failed token=abc123".into()),
        );
        let record = build_log_record(&cfg, "error", "soundthis::test", fields, 1);
        assert_eq!(field(&record, "exception.type"), "std::io::Error");
        let exc_message = field(&record, "exception.message");
        assert!(!exc_message.contains("abc123"));
        assert!(exc_message.contains(REDACTED));
        assert!(
            field(&record, "exception.stacktrace").contains("[REDACTED]")
                || !field(&record, "exception.stacktrace").is_empty()
        );
        assert_eq!(field(&record, "event_name"), "exception");
        assert_eq!(field(&record, "error"), exc_message);
        assert!(!field(&record, "message").contains("super-secret-pass"));
    }

    #[test]
    fn error_record_synthesizes_missing_exception_fields() {
        let cfg = test_config();
        let mut fields = Map::new();
        fields.insert("message".into(), Value::String("server crashed".into()));
        let record = build_log_record(&cfg, "error", "soundthis::test", fields, 1);
        assert_eq!(field(&record, "exception.type"), "Error");
        assert_eq!(field(&record, "exception.message"), "server crashed");
        assert!(!record
            .get("exception.stacktrace")
            .unwrap()
            .as_str()
            .unwrap()
            .is_empty());
    }

    #[test]
    fn redacts_sensitive_fields_and_values() {
        let cfg = test_config();
        let mut fields = Map::new();
        fields.insert(
            "message".into(),
            Value::String("auth failed for super-secret-pass".into()),
        );
        fields.insert("password".into(), Value::String("hunter2".into()));
        fields.insert(
            "nested".into(),
            serde_json::json!({"authorization": "Bearer topsecret"}),
        );
        let record = build_log_record(&cfg, "info", "soundthis::test", fields, 1);
        let text = serde_json::to_string(&record).unwrap();
        assert!(!text.contains("hunter2"));
        assert!(!text.contains("topsecret"));
        assert!(!text.contains("super-secret-pass"));
        assert_eq!(field(&record, "password"), REDACTED);
    }

    #[test]
    fn formats_exception_chain() {
        #[derive(Debug)]
        struct Inner;
        impl std::fmt::Display for Inner {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                write!(f, "inner cause")
            }
        }
        impl std::error::Error for Inner {}

        #[derive(Debug)]
        struct Outer(Inner);
        impl std::fmt::Display for Outer {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                write!(f, "outer cause")
            }
        }
        impl std::error::Error for Outer {
            fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
                Some(&self.0)
            }
        }

        let (etype, emsg, stack) = format_exception(&Outer(Inner));
        assert!(etype.ends_with("Outer"));
        assert_eq!(emsg, "outer cause");
        assert!(stack.contains("outer cause"));
        assert!(stack.contains("inner cause"));
    }
}
