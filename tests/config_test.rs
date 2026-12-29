use soundthis::config::{atomic_write, Protocol, ServerConfig};
use std::sync::Mutex;

static ENV_LOCK: Mutex<()> = Mutex::new(());

#[test]
fn test_config_defaults_and_parsing() {
    let default_cfg = ServerConfig::default();
    assert_eq!(default_cfg.port, 9697);
    assert_eq!(default_cfg.host, "0.0.0.0");
    assert_eq!(default_cfg.protocol, Protocol::Http);
    assert!(!default_cfg.protocol.is_https());
    assert_eq!(default_cfg.protocol.scheme(), "http");
    assert_eq!(default_cfg.protocol.ws_scheme(), "ws");
    assert!(default_cfg.tls.auto_generate);
    assert_eq!(default_cfg.cors.allow_origins, vec!["*"]);
    assert_eq!(default_cfg.audio.sample_rate, 48000);
    assert_eq!(default_cfg.audio.channels, 2);
    assert!(default_cfg.desktop.keep_streaming);

    // Custom TOML parsing
    let custom_toml = r#"
        port = 8888
        host = "127.0.0.1"
        protocol = "https"

        [tls]
        auto_generate = false

        [cors]
        allow_origins = ["https://myapp.com"]
        allow_methods = ["GET", "POST"]
        allow_headers = ["Authorization", "Content-Type"]

        [audio]
        sample_rate = 44100
        channels = 1
        chunk_size = 1024
        latency_ms = 10
    "#;

    let parsed: ServerConfig = toml::from_str(custom_toml).unwrap();
    assert_eq!(parsed.port, 8888);
    assert_eq!(parsed.host, "127.0.0.1");
    assert_eq!(parsed.protocol, Protocol::Https);
    assert!(parsed.protocol.is_https());
    assert_eq!(parsed.protocol.scheme(), "https");
    assert_eq!(parsed.protocol.ws_scheme(), "wss");
    assert!(!parsed.tls.auto_generate);
    assert_eq!(parsed.cors.allow_origins, vec!["https://myapp.com"]);
    assert_eq!(parsed.audio.sample_rate, 44100);
    assert_eq!(parsed.audio.channels, 1);

    // Default template validity
    let template = ServerConfig::default_toml_template();
    let from_template: Result<ServerConfig, _> = toml::from_str(template);
    assert!(from_template.is_ok());

    let updated = soundthis::config::update_keep_streaming_in_toml(template, false);
    assert!(updated.contains("keep_streaming = false"));
    let updated_back = soundthis::config::update_keep_streaming_in_toml(&updated, true);
    assert!(updated_back.contains("keep_streaming = true"));
}

#[test]
fn test_desktop_keep_streaming_toml_lifecycle() {
    let temp_dir =
        std::env::temp_dir().join(format!("soundthis_cfg_lifecycle_{}", std::process::id()));
    let _ = std::fs::create_dir_all(&temp_dir);
    let config_file = temp_dir.join("config.toml");

    let initial_toml = r#"
port = 9697
host = "0.0.0.0"
protocol = "http"

[tls]
auto_generate = true

[cors]
allow_origins = ["*"]
allow_methods = ["GET", "POST", "OPTIONS"]
allow_headers = ["*"]

[audio]
sample_rate = 48000
channels = 2
chunk_size = 3840
latency_ms = 20

[desktop]
keep_streaming = true
"#;
    std::fs::write(&config_file, initial_toml).unwrap();

    let cfg: ServerConfig =
        toml::from_str(&std::fs::read_to_string(&config_file).unwrap()).unwrap();
    assert!(cfg.desktop.keep_streaming);

    // Toggle to false
    let updated = soundthis::config::update_keep_streaming_in_toml(initial_toml, false);
    assert!(updated.contains("keep_streaming = false"));
    let re_parsed: ServerConfig = toml::from_str(&updated).unwrap();
    assert!(!re_parsed.desktop.keep_streaming);
    assert_eq!(re_parsed.port, 9697);
    assert_eq!(re_parsed.audio.sample_rate, 48000);

    // Toggle back to true
    let updated_back = soundthis::config::update_keep_streaming_in_toml(&updated, true);
    assert!(updated_back.contains("keep_streaming = true"));
    let re_parsed2: ServerConfig = toml::from_str(&updated_back).unwrap();
    assert!(re_parsed2.desktop.keep_streaming);

    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[test]
fn test_tls_self_signed_cert_generation() {
    let temp_dir =
        std::env::temp_dir().join(format!("soundthis_test_certs_{}", std::process::id()));
    let _ = std::fs::create_dir_all(&temp_dir);

    let config = ServerConfig {
        protocol: Protocol::Https,
        tls: soundthis::config::TlsConfig {
            auto_generate: true,
            cert_path: Some(temp_dir.join("test_cert.pem")),
            key_path: Some(temp_dir.join("test_key.pem")),
        },
        ..Default::default()
    };

    // Should generate valid certs
    let cert_result = config.resolve_tls_pem("192.168.1.42");
    assert!(cert_result.is_ok());
    let (cert_pem, key_pem) = cert_result.unwrap();

    let cert_str = String::from_utf8(cert_pem).unwrap();
    let key_str = String::from_utf8(key_pem).unwrap();

    assert!(cert_str.contains("BEGIN CERTIFICATE"));
    assert!(key_str.contains("BEGIN PRIVATE KEY"));

    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[test]
fn test_config_load_or_create_file() {
    let _guard = ENV_LOCK.lock().unwrap();
    let temp_dir =
        std::env::temp_dir().join(format!("soundthis_cfg_load_create_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&temp_dir);
    let _ = std::fs::create_dir_all(&temp_dir);
    let cfg_path = temp_dir.join("config.toml");

    // Isolate XDG_CONFIG_HOME so default_config_path never touches real $HOME
    let orig_xdg = std::env::var_os("XDG_CONFIG_HOME");
    std::env::set_var("XDG_CONFIG_HOME", &temp_dir);

    // File doesn't exist -> returns default
    let cfg = ServerConfig::load_or_create(Some(&cfg_path)).unwrap();
    assert_eq!(cfg.port, 9697);

    // Default path when explicit_path is None creates file inside isolated XDG_CONFIG_HOME
    let default_cfg = ServerConfig::load_or_create(None);
    assert!(default_cfg.is_ok());
    assert!(temp_dir.join("soundthis/config.toml").exists());

    // Write corrupted TOML
    std::fs::write(&cfg_path, "invalid [[ toml syntax").unwrap();
    let err = ServerConfig::load_or_create(Some(&cfg_path));
    assert!(err.is_err());

    match orig_xdg {
        Some(v) => std::env::set_var("XDG_CONFIG_HOME", v),
        None => std::env::remove_var("XDG_CONFIG_HOME"),
    }
    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[test]
fn test_config_tls_existing_files_and_missing_no_auto() {
    let temp_dir =
        std::env::temp_dir().join(format!("soundthis_tls_branch_test_{}", std::process::id()));
    let _ = std::fs::create_dir_all(&temp_dir);

    let cert_file = temp_dir.join("cert.pem");
    let key_file = temp_dir.join("key.pem");
    std::fs::write(&cert_file, b"FAKE CERTIFICATE PEM DATA").unwrap();
    std::fs::write(&key_file, b"FAKE PRIVATE KEY PEM DATA").unwrap();

    let mut cfg = ServerConfig::default();
    cfg.tls.cert_path = Some(cert_file.clone());
    cfg.tls.key_path = Some(key_file.clone());
    cfg.tls.auto_generate = false;

    // Should read pre-existing cert and key
    let (cert, key) = cfg.resolve_tls_pem("127.0.0.1").unwrap();
    assert_eq!(cert, b"FAKE CERTIFICATE PEM DATA");
    assert_eq!(key, b"FAKE PRIVATE KEY PEM DATA");

    // When files do not exist and auto_generate is false
    let missing_cert = temp_dir.join("nonexistent_cert.pem");
    let missing_key = temp_dir.join("nonexistent_key.pem");
    cfg.tls.cert_path = Some(missing_cert);
    cfg.tls.key_path = Some(missing_key);

    let err = cfg.resolve_tls_pem("127.0.0.1");
    assert!(err.is_err());

    // Config directories (with XDG_CONFIG_HOME unset, falls back to ~/.config/soundthis)
    {
        let _guard = ENV_LOCK.lock().unwrap();
        let orig_xdg = std::env::var_os("XDG_CONFIG_HOME");
        std::env::remove_var("XDG_CONFIG_HOME");
        assert!(ServerConfig::config_dir()
            .to_string_lossy()
            .contains(".config/soundthis"));
        assert!(ServerConfig::default_config_path()
            .to_string_lossy()
            .contains("config.toml"));
        assert!(ServerConfig::certs_dir()
            .to_string_lossy()
            .contains("certs"));

        // With XDG_CONFIG_HOME set, honors it directly
        std::env::set_var("XDG_CONFIG_HOME", &temp_dir);
        assert_eq!(ServerConfig::config_dir(), temp_dir.join("soundthis"));

        match orig_xdg {
            Some(v) => std::env::set_var("XDG_CONFIG_HOME", v),
            None => std::env::remove_var("XDG_CONFIG_HOME"),
        }
    }

    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[test]
fn test_template_and_asset_validations() {
    // Verify external config template validation
    assert!(ServerConfig::validate_template().is_ok());

    // Verify external installer templates validation
    assert!(soundthis::installer::Installer::validate_templates().is_ok());

    // Verify external asset validation
    assert!(soundthis::server::http::validate_assets().is_ok());
}

#[test]
fn test_update_keep_streaming_missing_section() {
    let toml_without_desktop = "port = 9697\n";
    let updated = soundthis::config::update_keep_streaming_in_toml(toml_without_desktop, true);
    assert!(updated.contains("[desktop]"));
    assert!(updated.contains("keep_streaming = true"));

    let toml_with_empty_desktop = "port = 9697\n[desktop]\n";
    let updated2 = soundthis::config::update_keep_streaming_in_toml(toml_with_empty_desktop, false);
    assert!(updated2.contains("keep_streaming = false"));
}

#[test]
fn test_config_tls_default_certs_dir() {
    let _guard = ENV_LOCK.lock().unwrap();
    let temp_dir =
        std::env::temp_dir().join(format!("soundthis_tls_default_dir_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&temp_dir);
    let _ = std::fs::create_dir_all(&temp_dir);
    let orig_xdg = std::env::var_os("XDG_CONFIG_HOME");
    std::env::set_var("XDG_CONFIG_HOME", &temp_dir);

    let cfg = ServerConfig {
        protocol: Protocol::Https,
        tls: soundthis::config::TlsConfig {
            auto_generate: false,
            cert_path: None,
            key_path: None,
        },
        ..Default::default()
    };
    // Should fail cleanly since default certs don't exist and auto_generate is false
    assert!(cfg.resolve_tls_pem("127.0.0.1").is_err());

    match orig_xdg {
        Some(v) => std::env::set_var("XDG_CONFIG_HOME", v),
        None => std::env::remove_var("XDG_CONFIG_HOME"),
    }
    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[test]
fn test_atomic_write_concurrent_safety() {
    let temp_dir =
        std::env::temp_dir().join(format!("soundthis_atomic_write_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&temp_dir);
    let target = temp_dir.join("config.toml");

    let handles: Vec<_> = (0..8)
        .map(|i| {
            let p = target.clone();
            std::thread::spawn(move || {
                let keep = i % 2 == 0;
                let content = format!("port = 9697\n\n[desktop]\nkeep_streaming = {keep}\n");
                atomic_write(&p, content.as_bytes()).unwrap();
            })
        })
        .collect();

    for h in handles {
        h.join().unwrap();
    }

    let final_content = std::fs::read_to_string(&target).unwrap();
    let parsed: ServerConfig = toml::from_str(&final_content).unwrap();
    assert_eq!(parsed.port, 9697);

    // Error paths: writing to unwritable path or renaming onto an existing directory
    assert!(atomic_write(std::path::Path::new("/proc/soundthis_no_write/file"), b"x").is_err());
    let dir_target = temp_dir.join("dir_target");
    std::fs::create_dir_all(&dir_target).unwrap();
    assert!(atomic_write(&dir_target, b"x").is_err());

    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[test]
fn test_xdg_helpers_data_and_state() {
    let _guard = ENV_LOCK.lock().unwrap();
    let orig_data = std::env::var_os("XDG_DATA_HOME");
    let orig_state = std::env::var_os("XDG_STATE_HOME");

    std::env::remove_var("XDG_DATA_HOME");
    std::env::remove_var("XDG_STATE_HOME");
    assert!(soundthis::config::xdg_data_home()
        .to_string_lossy()
        .ends_with(".local/share"));
    assert!(soundthis::config::xdg_state_home()
        .to_string_lossy()
        .ends_with(".local/state"));

    let custom = std::env::temp_dir().join("soundthis_xdg_custom");
    std::env::set_var("XDG_DATA_HOME", &custom);
    std::env::set_var("XDG_STATE_HOME", &custom);
    assert_eq!(soundthis::config::xdg_data_home(), custom);
    assert_eq!(soundthis::config::xdg_state_home(), custom);

    match orig_data {
        Some(v) => std::env::set_var("XDG_DATA_HOME", v),
        None => std::env::remove_var("XDG_DATA_HOME"),
    }
    match orig_state {
        Some(v) => std::env::set_var("XDG_STATE_HOME", v),
        None => std::env::remove_var("XDG_STATE_HOME"),
    }
}

#[test]
fn test_env_overrides() {
    let _guard = ENV_LOCK.lock().unwrap();
    let orig_port = std::env::var_os("SOUNDTHIS_PORT");
    let orig_host = std::env::var_os("SOUNDTHIS_HOST");
    let orig_proto = std::env::var_os("SOUNDTHIS_PROTOCOL");

    std::env::set_var("SOUNDTHIS_PORT", "8765");
    std::env::set_var("SOUNDTHIS_HOST", "127.0.0.1");
    std::env::set_var("SOUNDTHIS_PROTOCOL", "HTTPS");

    let mut cfg = ServerConfig::default();
    cfg.apply_env_overrides();
    assert_eq!(cfg.port, 8765);
    assert_eq!(cfg.host, "127.0.0.1");
    assert_eq!(cfg.protocol, Protocol::Https);

    // Invalid values are ignored safely
    std::env::set_var("SOUNDTHIS_PORT", "not_a_port");
    std::env::set_var("SOUNDTHIS_PROTOCOL", "ftp");
    cfg.apply_env_overrides();
    assert_eq!(cfg.port, 8765);
    assert_eq!(cfg.protocol, Protocol::Https);

    match orig_port {
        Some(v) => std::env::set_var("SOUNDTHIS_PORT", v),
        None => std::env::remove_var("SOUNDTHIS_PORT"),
    }
    match orig_host {
        Some(v) => std::env::set_var("SOUNDTHIS_HOST", v),
        None => std::env::remove_var("SOUNDTHIS_HOST"),
    }
    match orig_proto {
        Some(v) => std::env::set_var("SOUNDTHIS_PROTOCOL", v),
        None => std::env::remove_var("SOUNDTHIS_PROTOCOL"),
    }
}
