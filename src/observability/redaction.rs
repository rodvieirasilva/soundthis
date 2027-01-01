use serde_json::Value;

pub const REDACTED: &str = "[REDACTED]";
pub const MAX_FIELD_CHARS: usize = 8192;
pub const MAX_STACKTRACE_CHARS: usize = 16384;

const SENSITIVE_KEY_FRAGMENTS: &[&str] = &[
    "password",
    "passwd",
    "secret",
    "token",
    "authorization",
    "cookie",
    "api_key",
    "apikey",
    "access_key",
    "private_key",
    "credential",
    "session_string",
];

/// Returns true when a field name looks like it carries a credential.
pub fn is_sensitive_key(key: &str) -> bool {
    let lower = key.to_ascii_lowercase();
    SENSITIVE_KEY_FRAGMENTS
        .iter()
        .any(|fragment| lower.contains(fragment))
}

/// Redacts credentials from a free-form string and returns a single-line, length-capped value.
pub fn sanitize_and_redact(input: &str, secrets: &[&str], max_chars: usize) -> String {
    let mut value = input.to_string();
    for secret in secrets {
        if secret.len() >= 4 {
            value = value.replace(secret, REDACTED);
        }
    }
    value = redact_authorization(&value);
    value = redact_url_userinfo(&value);
    value = redact_key_value_secrets(&value);
    sanitize_text(&value, max_chars)
}

/// Redacts `Bearer <token>` / `Basic <token>` style values.
pub fn redact_authorization(input: &str) -> String {
    let bearer = redact_scheme_token(input, "bearer ");
    redact_scheme_token(&bearer, "basic ")
}

/// Replaces the token following `scheme` (case-insensitive) up to whitespace or a delimiter.
fn redact_scheme_token(input: &str, scheme_lower: &str) -> String {
    let lower = input.to_ascii_lowercase();
    let mut out = input.to_string();
    let mut search_from = 0usize;
    while let Some(rel) = lower[search_from..].find(scheme_lower) {
        let start = search_from + rel;
        let value_start = start + scheme_lower.len();
        let bytes = out.as_bytes();
        let mut value_end = value_start;
        while value_end < bytes.len() {
            let b = bytes[value_end];
            if b.is_ascii_whitespace() || matches!(b, b',' | b';' | b'"' | b'\'' | b'&') {
                break;
            }
            value_end += 1;
        }
        if value_end > value_start {
            out.replace_range(value_start..value_end, REDACTED);
        }
        search_from = value_start + REDACTED.len();
    }
    out
}

/// Redacts userinfo in URLs: `scheme://user:pass@host` -> `scheme://[REDACTED]@host`.
pub fn redact_url_userinfo(input: &str) -> String {
    let mut result = input.to_string();
    let mut search_from = 0usize;
    while let Some(rel) = result[search_from..].find("://") {
        let authority_start = search_from + rel + 3;
        let rest = &result[authority_start..];
        let authority_end = rest
            .find(['/', '?', '#', ' ', '\t', '"', '\''])
            .unwrap_or(rest.len());
        let authority = &result[authority_start..authority_start + authority_end];
        if let Some(at) = authority.rfind('@') {
            result.replace_range(authority_start..authority_start + at, REDACTED);
            search_from = authority_start + REDACTED.len() + 1;
        } else {
            search_from = authority_start + authority_end;
        }
    }
    result
}

/// Redacts values in `key=value` pairs (query strings, logfmt) when the key looks sensitive.
pub fn redact_key_value_secrets(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'=' {
            // Walk backwards in `out` to find the key that precedes '='.
            let eq_out_pos = out.len();
            let key_start = out
                .rfind(|c: char| {
                    c.is_whitespace() || matches!(c, '&' | '?' | ';' | ',' | '"' | '\'' | '(')
                })
                .map(|p| p + 1)
                .unwrap_or(0);
            let key = &out[key_start..eq_out_pos];
            let is_key = !key.is_empty()
                && key
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '[' | ']'))
                && is_sensitive_key(key);
            let mut value_end = i + 1;
            while value_end < bytes.len() {
                let b = bytes[value_end];
                if b.is_ascii_whitespace() || matches!(b, b'&' | b';' | b',' | b'"' | b'\'') {
                    break;
                }
                value_end += 1;
            }
            if is_key {
                out.push('=');
                out.push_str(REDACTED);
            } else {
                out.push_str(&input[i..=i]);
            }
            // Copy the value verbatim either way; if redacted we skip the original value.
            if is_key {
                i = value_end;
            } else {
                i += 1;
            }
            continue;
        }
        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// Removes control characters / CR / LF and caps the value length in characters.
pub fn sanitize_text(input: &str, max_chars: usize) -> String {
    let mut out = String::with_capacity(input.len().min(max_chars));
    let mut count = 0usize;
    for ch in input.chars() {
        let replacement: Option<&str> = match ch {
            '\r' => None,
            '\n' => Some("\\n"),
            '\t' => Some(" "),
            c if c.is_control() => None,
            _ => None,
        };
        if count >= max_chars {
            break;
        }
        match replacement {
            Some(s) => {
                for rc in s.chars() {
                    if count >= max_chars {
                        break;
                    }
                    out.push(rc);
                    count += 1;
                }
            }
            None => {
                if !ch.is_control() {
                    out.push(ch);
                    count += 1;
                }
            }
        }
    }
    out
}

/// Recursively redacts and sanitizes a JSON value.
pub fn redact_json(value: Value, secrets: &[&str], max_chars: usize) -> Value {
    match value {
        Value::String(s) => Value::String(sanitize_and_redact(&s, secrets, max_chars)),
        Value::Array(items) => Value::Array(
            items
                .into_iter()
                .map(|item| redact_json(item, secrets, max_chars))
                .collect(),
        ),
        Value::Object(map) => {
            let mut out = serde_json::Map::new();
            for (key, val) in map {
                if is_sensitive_key(&key) {
                    out.insert(key, Value::String(REDACTED.to_string()));
                } else {
                    out.insert(key, redact_json(val, secrets, max_chars));
                }
            }
            Value::Object(out)
        }
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn detects_sensitive_keys() {
        assert!(is_sensitive_key("password"));
        assert!(is_sensitive_key("OPENOBSERVE_PASSWORD"));
        assert!(is_sensitive_key("Authorization"));
        assert!(is_sensitive_key("set-cookie"));
        assert!(is_sensitive_key("api_key"));
        assert!(is_sensitive_key("access_token"));
        assert!(!is_sensitive_key("http_status"));
        assert!(!is_sensitive_key("request_id"));
    }

    #[test]
    fn redacts_bearer_and_basic_authorization() {
        let bearer = "Authorization: Bearer super.secret.token value";
        let out = redact_authorization(bearer);
        assert!(!out.contains("super.secret.token"));
        assert!(out.contains(REDACTED));
        assert!(out.ends_with(" value"));

        let basic = "authorization=Basic dXNlcjpwYXNz";
        let out = redact_authorization(basic);
        assert!(!out.contains("dXNlcjpwYXNz"));
        assert!(out.contains(REDACTED));
    }

    #[test]
    fn redacts_url_userinfo_and_sensitive_query_params() {
        let url = "http://admin:hunter2@example.com/path?token=abc123&page=2&password=letmein";
        let out = sanitize_and_redact(url, &[], MAX_FIELD_CHARS);
        assert!(!out.contains("admin"));
        assert!(!out.contains("hunter2"));
        assert!(!out.contains("abc123"));
        assert!(!out.contains("letmein"));
        assert!(out.contains("page=2"));
        assert!(out.contains(REDACTED));
    }

    #[test]
    fn redacts_key_value_pairs() {
        let out = redact_key_value_secrets("password=hunter2 foo=bar api_key=xyz");
        assert!(!out.contains("hunter2"));
        assert!(!out.contains("xyz"));
        assert!(out.contains("foo=bar"));
        assert!(out.contains(REDACTED));
    }

    #[test]
    fn redacts_nested_json_objects() {
        let input = json!({
            "password": "hunter2",
            "nested": {
                "authorization": "Bearer abc.def",
                "client_token": "tok-123",
                "safe": "hello"
            },
            "url": "https://user:pass@host/path?access_token=zzz",
        });
        let out = redact_json(input, &["tok-123"], MAX_FIELD_CHARS);
        let text = serde_json::to_string(&out).unwrap();
        assert!(!text.contains("hunter2"));
        assert!(!text.contains("abc.def"));
        assert!(!text.contains("tok-123"));
        assert!(!text.contains("zzz"));
        assert!(!text.contains("user:pass"));
        assert!(text.contains("hello"));
    }

    #[test]
    fn redacts_explicit_secret_literals_in_messages() {
        let out = sanitize_and_redact(
            "failed to auth with s3cr3t-value",
            &["s3cr3t-value"],
            MAX_FIELD_CHARS,
        );
        assert!(!out.contains("s3cr3t-value"));
        assert!(out.contains(REDACTED));
    }

    #[test]
    fn sanitizes_newlines_control_chars_and_length() {
        let out = sanitize_text("line1\r\nline2\u{0007}\tend", 200);
        assert!(!out.contains('\n'));
        assert!(!out.contains('\r'));
        assert!(!out.contains('\u{0007}'));
        assert!(out.contains("line1\\nline2"));
        assert!(out.contains("end"));

        let capped = sanitize_text(&"a".repeat(100), 10);
        assert_eq!(capped, "aaaaaaaaaa");
    }
}
