use crate::observability::config::ResolvedConfig;
use crate::observability::logging;
use crate::observability::time::now_unix_nanos;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::mpsc::{self, error::TrySendError};

/// Maximum number of log records batched into one OTLP/HTTP request.
pub const MAX_BATCH_SIZE: usize = 100;
/// Minimum interval between exporter failure warnings (rate limiting).
pub const EXPORTER_WARN_INTERVAL: Duration = Duration::from_secs(30);

/// One log record ready for shipping over OTLP/HTTP JSON.
#[derive(Debug, Clone)]
pub struct LogEntry {
    pub timestamp_unix_nanos: u128,
    pub level: String,
    pub line: String,
    pub service: String,
    pub trace_id: Option<String>,
    pub span_id: Option<String>,
}

/// Map a lowercase log level to the OTLP severity number.
pub fn severity_number(level: &str) -> u8 {
    match level.to_ascii_lowercase().as_str() {
        "trace" => 1,
        "debug" => 5,
        "info" => 9,
        "warn" | "warning" => 13,
        "error" => 17,
        "fatal" | "critical" => 21,
        _ => 9,
    }
}

/// Map a lowercase log level to the OTLP severity text.
pub fn severity_text(level: &str) -> String {
    match level.to_ascii_lowercase().as_str() {
        "trace" => "TRACE",
        "debug" => "DEBUG",
        "info" => "INFO",
        "warn" | "warning" => "WARN",
        "error" => "ERROR",
        "fatal" | "critical" => "FATAL",
        _ => "INFO",
    }
    .to_string()
}

fn string_attr(key: &str, value: &str) -> Value {
    json!({
        "key": key,
        "value": { "stringValue": value }
    })
}

/// Builds the OTLP `resource.attributes` array for this process.
pub fn build_resource_attributes(config: &ResolvedConfig) -> Vec<Value> {
    vec![
        string_attr("service.name", &config.service),
        string_attr("service.version", &config.version),
        string_attr("service.instance.id", &config.instance_id),
        string_attr("deployment.environment.name", &config.env),
        string_attr("host.name", &config.host),
        string_attr("vcs.revision", &config.git_sha),
        string_attr("service.release_datetime", &config.release_datetime),
        string_attr("telemetry.sdk.name", "soundthis"),
        string_attr("telemetry.sdk.language", "rust"),
    ]
}

fn build_log_attributes(config: &ResolvedConfig, entry: &LogEntry) -> Vec<Value> {
    let process = if entry.service.is_empty() {
        config.service.as_str()
    } else {
        entry.service.as_str()
    };
    vec![
        string_attr("process", process),
        string_attr("service", &config.service),
        string_attr("env", &config.env),
        string_attr("host", &config.host),
        string_attr("instance", &config.instance_id),
        string_attr("version", &config.version),
        string_attr("git_sha", &config.git_sha),
        string_attr("release_datetime", &config.release_datetime),
    ]
}

/// Builds the OTLP/HTTP JSON logs payload for a batch of entries.
pub fn build_otlp_payload(config: &ResolvedConfig, entries: &[LogEntry]) -> Value {
    let observed = now_unix_nanos();
    let log_records: Vec<Value> = entries
        .iter()
        .map(|entry| {
            let mut record = json!({
                "timeUnixNano": entry.timestamp_unix_nanos.to_string(),
                "observedTimeUnixNano": observed.to_string(),
                "severityNumber": severity_number(&entry.level),
                "severityText": severity_text(&entry.level),
                "body": { "stringValue": entry.line },
                "attributes": build_log_attributes(config, entry),
            });
            if let Some(trace_id) = &entry.trace_id {
                if !trace_id.is_empty() {
                    record["traceId"] = Value::String(trace_id.clone());
                }
            }
            if let Some(span_id) = &entry.span_id {
                if !span_id.is_empty() {
                    record["spanId"] = Value::String(span_id.clone());
                }
            }
            record
        })
        .collect();

    json!({
        "resourceLogs": [{
            "resource": {
                "attributes": build_resource_attributes(config)
            },
            "scopeLogs": [{
                "scope": {
                    "name": "soundthis",
                    "version": config.version
                },
                "logRecords": log_records
            }]
        }]
    })
}

/// Serializes the OTLP/HTTP JSON logs payload to a string.
pub fn serialize_otlp_payload(config: &ResolvedConfig, entries: &[LogEntry]) -> String {
    serde_json::to_string(&build_otlp_payload(config, entries))
        .unwrap_or_else(|_| r#"{"resourceLogs":[]}"#.to_string())
}

/// Cloneable handle used by the logging layer to enqueue records without ever blocking.
#[derive(Clone)]
pub struct ExporterHandle {
    tx: mpsc::Sender<LogEntry>,
    dropped: Arc<AtomicU64>,
    failed: Arc<AtomicU64>,
    sent: Arc<AtomicU64>,
}

impl ExporterHandle {
    /// Attempts to enqueue an entry. Never blocks; on a full queue the entry is dropped and counted.
    pub fn try_enqueue(&self, entry: LogEntry) -> bool {
        match self.tx.try_send(entry) {
            Ok(()) => true,
            Err(TrySendError::Full(_)) => {
                self.dropped.fetch_add(1, Ordering::Relaxed);
                false
            }
            Err(TrySendError::Closed(_)) => false,
        }
    }

    pub fn dropped_count(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }

    pub fn failed_count(&self) -> u64 {
        self.failed.load(Ordering::Relaxed)
    }

    pub fn sent_count(&self) -> u64 {
        self.sent.load(Ordering::Relaxed)
    }
}

/// Rate-limiter helper: returns true at most once per `interval`.
pub fn should_warn(last_warn: &mut Option<Instant>, now: Instant, interval: Duration) -> bool {
    match last_warn {
        None => {
            *last_warn = Some(now);
            true
        }
        Some(prev) if now.duration_since(*prev) >= interval => {
            *last_warn = Some(now);
            true
        }
        _ => false,
    }
}

/// Spawns the bounded-queue OTLP/HTTP exporter task on the current Tokio runtime.
///
/// Returns `None` when there is no Tokio runtime available; logging still works to stderr.
pub fn spawn_exporter(config: Arc<ResolvedConfig>) -> Option<ExporterHandle> {
    if tokio::runtime::Handle::try_current().is_err() {
        return None;
    }

    let capacity = config.queue_capacity.max(1);
    let (tx, mut rx) = mpsc::channel::<LogEntry>(capacity);
    let dropped = Arc::new(AtomicU64::new(0));
    let failed = Arc::new(AtomicU64::new(0));
    let sent = Arc::new(AtomicU64::new(0));

    let dropped_task = Arc::clone(&dropped);
    let failed_task = Arc::clone(&failed);
    let sent_task = Arc::clone(&sent);
    let cfg = Arc::clone(&config);

    tokio::spawn(async move {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_millis(cfg.export_timeout_ms))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        let mut last_warn: Option<Instant> = None;
        let mut last_drop_warn: Option<Instant> = None;

        loop {
            let Some(first) = rx.recv().await else {
                break;
            };
            let mut batch = Vec::with_capacity(MAX_BATCH_SIZE);
            batch.push(first);
            while batch.len() < MAX_BATCH_SIZE {
                match rx.try_recv() {
                    Ok(entry) => batch.push(entry),
                    Err(_) => break,
                }
            }

            let payload = serialize_otlp_payload(&cfg, &batch);
            let mut request = client
                .post(&cfg.otlp_endpoint)
                .header("Content-Type", "application/json")
                .header("stream-name", &cfg.stream)
                .body(payload);

            if let (Some(user), Some(password)) = (&cfg.openobserve_user, &cfg.openobserve_password)
            {
                request = request.basic_auth(user, Some(password));
            }

            match request.send().await {
                Ok(response) if response.status().is_success() => {
                    sent_task.fetch_add(batch.len() as u64, Ordering::Relaxed);
                }
                Ok(response) => {
                    failed_task.fetch_add(batch.len() as u64, Ordering::Relaxed);
                    if should_warn(&mut last_warn, Instant::now(), EXPORTER_WARN_INTERVAL) {
                        logging::write_exporter_warning(
                            &cfg,
                            &format!(
                                "OTLP log export failed with HTTP status {}",
                                response.status().as_u16()
                            ),
                            "http_status",
                            response.status().as_u16() as i64,
                        );
                    }
                }
                Err(err) => {
                    failed_task.fetch_add(batch.len() as u64, Ordering::Relaxed);
                    if should_warn(&mut last_warn, Instant::now(), EXPORTER_WARN_INTERVAL) {
                        logging::write_exporter_warning(
                            &cfg,
                            &format!("OTLP log export request failed: {err}"),
                            "error_kind",
                            err.is_timeout() as i64,
                        );
                    }
                }
            }

            let dropped_now = dropped_task.load(Ordering::Relaxed);
            if dropped_now > 0
                && should_warn(&mut last_drop_warn, Instant::now(), EXPORTER_WARN_INTERVAL)
            {
                logging::write_exporter_warning(
                    &cfg,
                    &format!("OTLP log queue overflow: {dropped_now} log records dropped so far"),
                    "dropped_total",
                    dropped_now as i64,
                );
            }
        }
    });

    Some(ExporterHandle {
        tx,
        dropped,
        failed,
        sent,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::observability::config::ObservabilityConfig;
    use std::collections::HashMap;

    fn test_config() -> ResolvedConfig {
        let map: HashMap<String, String> = [
            ("OBSERVABILITY_SERVICE", "soundthis"),
            ("OBSERVABILITY_ENV", "homelab"),
            ("OBSERVABILITY_HOST", "asus"),
            ("OBSERVABILITY_VERSION", "0.7.0"),
            ("OBSERVABILITY_GIT_SHA", "abc1234"),
            ("OBSERVABILITY_RELEASE_DATETIME", "2027-01-01T00:00:00Z"),
        ]
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
        crate::observability::config::resolve_config_with(
            &ObservabilityConfig::default(),
            &move |key| map.get(key).cloned(),
            "asus",
        )
    }

    fn entry(level: &str, line: &str) -> LogEntry {
        LogEntry {
            timestamp_unix_nanos: 1_700_000_000_000_000_000,
            level: level.to_string(),
            line: line.to_string(),
            service: "soundthis".to_string(),
            trace_id: Some("0123456789abcdef0123456789abcdef".to_string()),
            span_id: Some("0123456789abcdef".to_string()),
        }
    }

    #[test]
    fn maps_severity_levels() {
        assert_eq!(severity_number("trace"), 1);
        assert_eq!(severity_number("debug"), 5);
        assert_eq!(severity_number("info"), 9);
        assert_eq!(severity_number("warn"), 13);
        assert_eq!(severity_number("error"), 17);
        assert_eq!(severity_number("fatal"), 21);
        assert_eq!(severity_text("warn"), "WARN");
        assert_eq!(severity_text("unknown"), "INFO");
    }

    #[test]
    fn serializes_otlp_payload_shape() {
        let cfg = test_config();
        let line = r#"{"level":"info","message":"hello","service":"soundthis"}"#;
        let payload = build_otlp_payload(&cfg, &[entry("info", line)]);
        let rl = &payload["resourceLogs"][0];
        let attrs = rl["resource"]["attributes"].as_array().unwrap();
        let find_attr = |key: &str| -> String {
            attrs
                .iter()
                .find(|a| a["key"] == key)
                .and_then(|a| a["value"]["stringValue"].as_str())
                .unwrap_or_default()
                .to_string()
        };
        assert_eq!(find_attr("service.name"), "soundthis");
        assert_eq!(find_attr("host.name"), "asus");
        assert_eq!(find_attr("deployment.environment.name"), "homelab");
        assert_eq!(find_attr("service.version"), "0.7.0");
        assert_eq!(find_attr("vcs.revision"), "abc1234");
        assert_eq!(
            find_attr("service.release_datetime"),
            "2027-01-01T00:00:00Z"
        );

        let record = &rl["scopeLogs"][0]["logRecords"][0];
        assert_eq!(record["timeUnixNano"], "1700000000000000000");
        assert_eq!(record["severityText"], "INFO");
        assert_eq!(record["severityNumber"], 9);
        assert_eq!(record["body"]["stringValue"], line);
        assert_eq!(record["traceId"], "0123456789abcdef0123456789abcdef");
        assert_eq!(record["spanId"], "0123456789abcdef");
        let log_attrs = record["attributes"].as_array().unwrap();
        let process = log_attrs
            .iter()
            .find(|a| a["key"] == "process")
            .and_then(|a| a["value"]["stringValue"].as_str());
        assert_eq!(process, Some("soundthis"));
    }

    #[test]
    fn serializes_payload_to_valid_json_string() {
        let cfg = test_config();
        let text = serialize_otlp_payload(&cfg, &[entry("warn", "{\"message\":\"w\"}")]);
        let parsed: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(
            parsed["resourceLogs"][0]["scopeLogs"][0]["logRecords"][0]["severityText"],
            "WARN"
        );
    }

    #[test]
    fn bounded_queue_drops_and_counts_on_overflow() {
        let (tx, _rx) = mpsc::channel::<LogEntry>(1);
        let handle = ExporterHandle {
            tx,
            dropped: Arc::new(AtomicU64::new(0)),
            failed: Arc::new(AtomicU64::new(0)),
            sent: Arc::new(AtomicU64::new(0)),
        };
        assert!(handle.try_enqueue(entry("info", "one")));
        assert!(!handle.try_enqueue(entry("info", "two")));
        assert_eq!(handle.dropped_count(), 1);
        assert_eq!(handle.failed_count(), 0);
    }

    #[test]
    fn rate_limits_warnings() {
        let start = Instant::now();
        let mut last = None;
        assert!(should_warn(&mut last, start, EXPORTER_WARN_INTERVAL));
        assert!(!should_warn(
            &mut last,
            start + Duration::from_secs(5),
            EXPORTER_WARN_INTERVAL
        ));
        assert!(should_warn(
            &mut last,
            start + Duration::from_secs(31),
            EXPORTER_WARN_INTERVAL
        ));
        assert!(!should_warn(
            &mut last,
            start + Duration::from_secs(40),
            EXPORTER_WARN_INTERVAL
        ));
    }

    #[tokio::test]
    async fn exporter_enqueues_to_background_task() {
        let mut cfg = test_config();
        // Point at an unroutable local port; task must not panic or block the caller.
        cfg.otlp_endpoint = "http://127.0.0.1:1/api/default/v1/logs".to_string();
        cfg.export_timeout_ms = 100;
        let handle = spawn_exporter(Arc::new(cfg)).expect("runtime available");
        assert!(handle.try_enqueue(entry("info", "hello")));
        // Give the background task a moment to pick it up; it must not crash the test.
        tokio::time::sleep(Duration::from_millis(250)).await;
        assert_eq!(handle.dropped_count(), 0);
    }
}
