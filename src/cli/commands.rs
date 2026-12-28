use crate::config::ServerConfig;
use crate::network::ip::get_lan_ip;
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

pub fn get_server_pid_file() -> PathBuf {
    if let Ok(runtime_dir) = std::env::var("XDG_RUNTIME_DIR") {
        let p = PathBuf::from(runtime_dir);
        if p.is_dir() {
            return p.join("soundthis.pid");
        }
    }
    std::env::temp_dir().join("soundthis.pid")
}

pub(crate) fn make_http_client() -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(3))
        .danger_accept_invalid_certs(true)
        .build()
        .unwrap_or_else(|_| reqwest::Client::new())
}

pub async fn cmd_status(config: &ServerConfig) -> Result<(), Box<dyn std::error::Error>> {
    cmd_status_with_format(config, false).await
}

pub async fn cmd_status_with_format(
    config: &ServerConfig,
    json_output: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let scheme = config.protocol.scheme();
    let client = make_http_client();
    let res = client
        .get(format!(
            "{scheme}://127.0.0.1:{}/api/v1/status",
            config.port
        ))
        .send()
        .await;

    match res {
        Ok(resp) if resp.status().is_success() => {
            let data: serde_json::Value = resp.json().await?;
            if json_output {
                println!("{}", serde_json::to_string_pretty(&data)?);
                return Ok(());
            }

            let enabled = data["enabled"].as_bool().unwrap_or(false);
            let lan_ip = data["lan_ip"].as_str().unwrap_or("127.0.0.1");
            let url = data["url"]
                .as_str()
                .map(|u| u.to_string())
                .unwrap_or_else(|| format!("{scheme}://{}:{}", lan_ip, config.port));
            let clients = data["clients"].as_array();
            let client_count = clients.map(|c| c.len()).unwrap_or(0);

            println!("SoundThis Server Status:");
            println!(
                "  State:     {}",
                if enabled {
                    "● Live Broadcasting"
                } else {
                    "⏸ Paused / Disabled"
                }
            );
            println!("  Web UI:    {}", url);
            println!("  Protocol:  {}", scheme.to_uppercase());
            println!("  Listeners: {}", client_count);

            if let Some(list) = clients {
                for c in list {
                    let name = c["name"].as_str().unwrap_or("Device");
                    let ip = c["ip"].as_str().unwrap_or("unknown");
                    let listening = c["listening"].as_bool().unwrap_or(true);
                    let state_str = if listening { "Listening" } else { "Paused" };
                    println!("    - {} ({}) [{}]", name, ip, state_str);
                }
            }
        }
        _ => {
            if json_output {
                let offline = serde_json::json!({
                    "online": false,
                    "enabled": false,
                    "protocol": scheme,
                    "port": config.port,
                    "clients": []
                });
                println!("{}", serde_json::to_string_pretty(&offline)?);
            } else {
                println!("SoundThis Server: ○ Offline");
                println!("  Run `soundthis serve` or `systemctl --user start soundthis` to start.");
            }
        }
    }
    Ok(())
}

pub async fn cmd_toggle(config: &ServerConfig) -> Result<(), Box<dyn std::error::Error>> {
    cmd_toggle_with_format(config, false).await
}

pub async fn cmd_toggle_with_format(
    config: &ServerConfig,
    json_output: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let scheme = config.protocol.scheme();
    let client = make_http_client();
    let res = client
        .post(format!(
            "{scheme}://127.0.0.1:{}/api/v1/toggle",
            config.port
        ))
        .send()
        .await;

    match res {
        Ok(resp) if resp.status().is_success() => {
            let data: serde_json::Value = resp.json().await?;
            if json_output {
                println!("{}", serde_json::to_string_pretty(&data)?);
            } else {
                let enabled = data["enabled"].as_bool().unwrap_or(false);
                println!(
                    "SoundThis is now {}",
                    if enabled {
                        "ENABLED (Broadcasting)"
                    } else {
                        "DISABLED (Muted)"
                    }
                );
            }
        }
        _ => {
            eprintln!(
                "Error: SoundThis server is not running on port {}.",
                config.port
            );
            return Err(format!("SoundThis server is not running on port {}.", config.port).into());
        }
    }
    Ok(())
}

pub async fn cmd_set_enabled(
    config: &ServerConfig,
    enable: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    cmd_set_enabled_with_format(config, enable, false).await
}

pub async fn cmd_set_enabled_with_format(
    config: &ServerConfig,
    enable: bool,
    json_output: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let endpoint = if enable { "enable" } else { "disable" };
    let scheme = config.protocol.scheme();
    let client = make_http_client();
    let res = client
        .post(format!(
            "{scheme}://127.0.0.1:{}/api/v1/{endpoint}",
            config.port
        ))
        .send()
        .await;

    match res {
        Ok(resp) if resp.status().is_success() => {
            if json_output {
                let data: serde_json::Value = resp.json().await?;
                println!("{}", serde_json::to_string_pretty(&data)?);
            } else {
                println!(
                    "SoundThis is now {}",
                    if enable {
                        "ENABLED (Broadcasting)"
                    } else {
                        "DISABLED (Muted)"
                    }
                );
            }
        }
        _ => {
            eprintln!(
                "Error: SoundThis server is not running on port {}.",
                config.port
            );
            return Err(format!("SoundThis server is not running on port {}.", config.port).into());
        }
    }
    Ok(())
}

pub async fn cmd_open(config: &ServerConfig) -> Result<(), Box<dyn std::error::Error>> {
    let lan_ip = get_lan_ip();
    let scheme = config.protocol.scheme();
    let url = format!("{scheme}://{}:{}", lan_ip, config.port);
    println!("Opening {}", url);
    // Never invoke external browser during unit/integration tests or CI runs
    if std::env::var("SOUNDTHIS_TEST").is_err() && std::env::var("CI").is_err() && !cfg!(test) {
        let _ = Command::new("xdg-open").arg(url).status();
    }
    Ok(())
}

pub async fn cmd_app(config: &ServerConfig) -> Result<(), Box<dyn std::error::Error>> {
    run_desktop_workflow(config).await
}

pub async fn run_desktop_workflow(config: &ServerConfig) -> Result<(), Box<dyn std::error::Error>> {
    crate::ui::run_desktop_workflow(config).await
}

pub async fn cmd_stop(config: &ServerConfig) -> Result<(), Box<dyn std::error::Error>> {
    // 1. Terminate GUI application window if running
    crate::ui::stop_gui_process();

    // 2. Try to stop systemd user service if running
    let _ = Command::new("systemctl")
        .args(["--user", "stop", "soundthis.service"])
        .status();

    // 3. Try disabling active streaming via HTTP API
    let scheme = config.protocol.scheme();
    let client = make_http_client();
    let _ = client
        .post(format!(
            "{scheme}://127.0.0.1:{}/api/v1/disable",
            config.port
        ))
        .send()
        .await;

    // 4. Terminate tracked standalone server PID if present
    let pid_file = get_server_pid_file();
    if let Ok(content) = std::fs::read_to_string(&pid_file) {
        if let Ok(pid) = content.trim().parse::<u32>() {
            if pid != std::process::id() {
                let _ = Command::new("kill").arg(pid.to_string()).status();
            }
        }
        let _ = std::fs::remove_file(&pid_file);
    }

    // 5. Fallback: terminate any remaining standalone 'soundthis serve' processes
    let _ = Command::new("pkill")
        .args(["-f", "soundthis serve"])
        .status();

    println!("SoundThis audio streaming service stopped.");
    Ok(())
}
