pub mod commands;

pub use commands::*;

use crate::audio::{AudioBroadcaster, ParecAudioSource};
use crate::config::{Protocol, ServerConfig};
use crate::installer::Installer;
use crate::network::ip::get_lan_ip;
use crate::server;
use crate::state::AppState;
use clap::{Parser, Subcommand};
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};

const LONG_VERSION: &str = concat!(
    env!("CARGO_PKG_VERSION"),
    " (commit ",
    env!("SOUNDTHIS_GIT_SHA"),
    ", built ",
    env!("SOUNDTHIS_BUILD_TIME_UTC"),
    ")\nhttps://github.com/rodvieirasilva/soundthis/releases/tag/v",
    env!("CARGO_PKG_VERSION"),
);

#[derive(Parser, Debug)]
#[command(name = "soundthis")]
#[command(author = "rvs")]
#[command(version = env!("CARGO_PKG_VERSION"), long_version = LONG_VERSION)]
#[command(about = "Real-time desktop audio streaming server for Omarchy", long_about = None)]
pub struct Cli {
    /// Path to custom config.toml
    #[arg(short, long, global = true)]
    pub config: Option<PathBuf>,

    /// Emit machine-readable JSON output for supported commands
    #[arg(long, global = true)]
    pub json: bool,

    #[command(subcommand)]
    pub command: Option<Commands>,
}

#[derive(Subcommand, Debug, Clone)]
pub enum Commands {
    /// Start the audio streaming server
    Serve {
        #[arg(short, long)]
        port: Option<u16>,

        #[arg(long)]
        host: Option<String>,

        #[arg(long)]
        https: bool,
    },
    /// Check server status and connected listeners
    Status,
    /// Launch the native Omarchy desktop control window
    App,
    /// Stop the running audio streaming server
    Stop,
    /// Toggle audio streaming on/off
    Toggle,
    /// Enable audio streaming
    Enable,
    /// Disable audio streaming
    Disable,
    /// Open the web player in the default browser
    Open,
    /// Install systemd user service and Omarchy shell plugin
    Install,
    /// Uninstall systemd user service and Omarchy shell plugin
    Uninstall,
}

pub async fn run() -> Result<(), Box<dyn std::error::Error>> {
    let cli = Cli::parse();
    run_with_cli(cli).await
}

pub fn has_gui_support() -> bool {
    cfg!(feature = "gui")
}

pub fn has_gui_binary() -> bool {
    has_gui_support()
}

pub fn which_command_exists(cmd: &str) -> bool {
    Command::new("which")
        .arg(cmd)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

pub fn init_logging() {
    let _ = tracing_subscriber::registry()
        .with(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .with(tracing_subscriber::fmt::layer())
        .try_init();
}

pub async fn check_server_running(port: u16) -> bool {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_millis(300))
        .danger_accept_invalid_certs(true)
        .build()
        .unwrap_or_else(|_| reqwest::Client::new());

    if let Ok(r) = client
        .get(format!("http://127.0.0.1:{port}/health"))
        .send()
        .await
    {
        if r.status().is_success() {
            return true;
        }
    }

    if let Ok(r) = client
        .get(format!("https://127.0.0.1:{port}/health"))
        .send()
        .await
    {
        if r.status().is_success() {
            return true;
        }
    }

    false
}

pub async fn run_with_cli(cli: Cli) -> Result<(), Box<dyn std::error::Error>> {
    init_logging();
    let mut config = ServerConfig::load_or_create(cli.config.as_deref())?;
    // Precedence: CLI flags > env vars > config file > defaults
    config.apply_env_overrides();

    let json = cli.json;
    let command = cli.command.unwrap_or_else(|| {
        let in_graphical_session =
            std::env::var("WAYLAND_DISPLAY").is_ok() || std::env::var("DISPLAY").is_ok();
        if in_graphical_session && has_gui_support() {
            Commands::App
        } else {
            Commands::Serve {
                port: None,
                host: None,
                https: false,
            }
        }
    });

    match command {
        Commands::Serve { port, host, https } => {
            if let Some(p) = port {
                config.port = p;
            }
            if let Some(h) = host {
                config.host = h;
            }
            if https {
                config.protocol = Protocol::Https;
            }

            let pid_file = get_server_pid_file();
            let _ =
                crate::config::atomic_write(&pid_file, std::process::id().to_string().as_bytes());
            struct PidGuard(PathBuf);
            impl Drop for PidGuard {
                fn drop(&mut self) {
                    let _ = std::fs::remove_file(&self.0);
                }
            }
            let _pid_guard = PidGuard(pid_file);

            let lan_ip = get_lan_ip();
            let state = AppState::new(config.port, lan_ip, config.protocol);
            let broadcaster = Arc::new(AudioBroadcaster::new());

            let source = ParecAudioSource::with_config(config.audio.clone());
            broadcaster.start_broadcasting(source, state.clone())?;

            server::run_server(state, broadcaster, &config).await?;
        }
        Commands::App => {
            cmd_app(&config).await?;
        }
        Commands::Stop => {
            cmd_stop(&config).await?;
        }
        Commands::Status => {
            cmd_status_with_format(&config, json).await?;
        }
        Commands::Toggle => {
            cmd_toggle_with_format(&config, json).await?;
        }
        Commands::Enable => {
            cmd_set_enabled_with_format(&config, true, json).await?;
        }
        Commands::Disable => {
            cmd_set_enabled_with_format(&config, false, json).await?;
        }
        Commands::Open => {
            cmd_open(&config).await?;
        }
        Commands::Install => {
            Installer::install()?;
        }
        Commands::Uninstall => {
            Installer::uninstall()?;
        }
    }

    Ok(())
}
