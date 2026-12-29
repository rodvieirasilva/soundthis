pub mod systemd;

use crate::config::{atomic_write, dirs_home, xdg_config_home, xdg_data_home};
use crate::error::SoundThisError;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use systemd::SystemdManager;
use tracing::info;

pub const PLUGIN_MANIFEST: &str = include_str!("../../plugin/manifest.json");
pub const PLUGIN_PANEL_QML: &str = include_str!("../../plugin/Panel.qml");
pub const THEME_SET_HOOK: &str = include_str!("../../plugin/theme-set-hook.sh");
pub const SERVICE_TEMPLATE: &str = include_str!("../../systemd/soundthis.service.template");
pub const DESKTOP_TEMPLATE: &str = include_str!("../../pkg/soundthis.desktop");
pub const ICON_SVG: &str = include_str!("../../pkg/soundthis.svg");

pub struct Installer;

impl Installer {
    pub fn validate_templates() -> Result<(), SoundThisError> {
        // Validate systemd service template
        if !SERVICE_TEMPLATE.contains("[Unit]")
            || !SERVICE_TEMPLATE.contains("[Service]")
            || !SERVICE_TEMPLATE.contains("[Install]")
        {
            return Err(SoundThisError::Installer(
                "Service template missing standard systemd sections".into(),
            ));
        }
        if !SERVICE_TEMPLATE.contains("%BIN_PATH%") {
            return Err(SoundThisError::Installer(
                "Service template missing %BIN_PATH% placeholder".into(),
            ));
        }

        // Validate plugin manifest
        let manifest: serde_json::Value = serde_json::from_str(PLUGIN_MANIFEST).map_err(|e| {
            SoundThisError::Installer(format!("Plugin manifest is not valid JSON: {e}"))
        })?;
        if manifest.get("id").and_then(|v| v.as_str()) != Some("soundthis") {
            return Err(SoundThisError::Installer(
                "Plugin manifest does not define id 'soundthis'".into(),
            ));
        }

        // Validate Panel.qml
        if !PLUGIN_PANEL_QML.contains("Panel") || !PLUGIN_PANEL_QML.contains("soundthis") {
            return Err(SoundThisError::Installer(
                "Plugin Panel.qml appears incomplete or corrupted".into(),
            ));
        }

        // Validate theme-set hook script
        if !THEME_SET_HOOK.starts_with("#!/usr/bin/env bash")
            || !THEME_SET_HOOK.contains("/api/v1/theme/reload")
        {
            return Err(SoundThisError::Installer(
                "Theme-set hook template appears incomplete or corrupted".into(),
            ));
        }

        // Validate desktop template and icon
        if !DESKTOP_TEMPLATE.contains("[Desktop Entry]")
            || !DESKTOP_TEMPLATE.contains("Name=SoundThis")
        {
            return Err(SoundThisError::Installer(
                "Desktop template missing standard desktop entry sections".into(),
            ));
        }
        if !ICON_SVG.contains("<svg") || !ICON_SVG.contains("</svg>") {
            return Err(SoundThisError::Installer(
                "Icon SVG appears incomplete or corrupted".into(),
            ));
        }

        Ok(())
    }

    pub fn home_dir() -> PathBuf {
        dirs_home().unwrap_or_else(|| {
            PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| "/tmp".into()))
        })
    }

    pub fn resolve_bin_path() -> PathBuf {
        let home = Self::home_dir();
        let cargo_bin = home.join(".cargo/bin/soundthis");
        if cargo_bin.exists() {
            return cargo_bin;
        }

        let local_bin = home.join(".local/bin/soundthis");
        if local_bin.exists() {
            return local_bin;
        }

        std::env::current_exe().unwrap_or_else(|_| PathBuf::from("soundthis"))
    }

    pub fn install() -> Result<(), SoundThisError> {
        let config_dir = xdg_config_home();
        let data_dir = xdg_data_home();
        let bin_path = Self::resolve_bin_path();
        let manage = !systemd::is_test_or_ci();
        Self::install_to_dirs(&config_dir, &data_dir, &bin_path, manage)?;

        println!("\n✅ SoundThis successfully installed!");
        println!("   Desktop: Launch from application menu or run `soundthis`");
        println!("   Plugin:  Installed in Omarchy bar");
        println!("   Server:  Runs on-demand on port 9697 (or `soundthis serve`)\n");

        Ok(())
    }

    pub fn install_to(
        home: &Path,
        bin_path: &Path,
        manage_systemd: bool,
    ) -> Result<(), SoundThisError> {
        Self::install_to_dirs(
            &home.join(".config"),
            &home.join(".local/share"),
            bin_path,
            manage_systemd,
        )
    }

    pub fn install_to_dirs(
        config_home: &Path,
        data_home: &Path,
        bin_path: &Path,
        manage_systemd: bool,
    ) -> Result<(), SoundThisError> {
        Self::validate_templates()?;
        info!("Installing SoundThis using binary: {}", bin_path.display());

        // 1. Install user systemd service
        let systemd_dir = config_home.join("systemd/user");
        let service_file = systemd_dir.join("soundthis.service");
        let service_content = SERVICE_TEMPLATE.replace("%BIN_PATH%", &bin_path.to_string_lossy());
        atomic_write(&service_file, service_content.as_bytes())?;
        info!("Wrote systemd unit to {}", service_file.display());

        if manage_systemd {
            SystemdManager::daemon_reload()?;
        }

        // 2. Install Omarchy plugin
        let plugin_dir = config_home.join("omarchy/plugins/soundthis");
        atomic_write(
            &plugin_dir.join("manifest.json"),
            PLUGIN_MANIFEST.as_bytes(),
        )?;
        atomic_write(&plugin_dir.join("Panel.qml"), PLUGIN_PANEL_QML.as_bytes())?;
        info!("Installed Omarchy plugin files to {}", plugin_dir.display());

        // 3. Register widget in Omarchy shell.json (atomic write)
        let shell_config_file = config_home.join("omarchy/shell.json");
        if shell_config_file.exists() {
            if let Ok(content) = fs::read_to_string(&shell_config_file) {
                if let Ok(mut json) = serde_json::from_str::<serde_json::Value>(&content) {
                    if let Some(right_layout) = json
                        .get_mut("bar")
                        .and_then(|b| b.get_mut("layout"))
                        .and_then(|l| l.get_mut("right"))
                        .and_then(|r| r.as_array_mut())
                    {
                        let already_exists = right_layout.iter().any(|item| {
                            item.as_str() == Some("soundthis")
                                || item.get("id").and_then(|v| v.as_str()) == Some("soundthis")
                        });
                        if !already_exists {
                            let soundthis_val = serde_json::json!({ "id": "soundthis" });
                            right_layout.insert(0, soundthis_val);
                            if let Ok(updated) = serde_json::to_string_pretty(&json) {
                                let _ = atomic_write(&shell_config_file, updated.as_bytes());
                                info!("Added soundthis widget to bar.layout.right in shell.json");
                            }
                        }
                    }
                }
            }
        }

        // 4. Install desktop entry and icon
        let apps_dir = data_home.join("applications");
        let desktop_file = apps_dir.join("soundthis.desktop");
        let desktop_content =
            DESKTOP_TEMPLATE.replace("/usr/bin/soundthis", &bin_path.to_string_lossy());
        atomic_write(&desktop_file, desktop_content.as_bytes())?;
        info!("Installed desktop entry to {}", desktop_file.display());

        let icons_dir = data_home.join("icons/hicolor/scalable/apps");
        let icon_file = icons_dir.join("soundthis.svg");
        atomic_write(&icon_file, ICON_SVG.as_bytes())?;
        info!("Installed icon to {}", icon_file.display());

        let _ = Command::new("update-desktop-database")
            .arg(&apps_dir)
            .status();

        // 5. Install Omarchy theme change hook from external template
        let hooks_dir = config_home.join("omarchy/hooks/theme-set.d");
        let hook_file = hooks_dir.join("soundthis");
        if atomic_write(&hook_file, THEME_SET_HOOK.as_bytes()).is_ok() {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = fs::set_permissions(&hook_file, fs::Permissions::from_mode(0o755));
            }
            info!(
                "Installed Omarchy theme-set hook to {}",
                hook_file.display()
            );
        }

        // 6. Reload Omarchy shell if requested
        if manage_systemd {
            let _ = Command::new("omarchy")
                .args(["plugin", "enable", "soundthis"])
                .status();
            info!("Reloading Omarchy shell...");
            let _ = Command::new("omarchy").args(["restart", "shell"]).status();
        }

        Ok(())
    }

    pub fn uninstall() -> Result<(), SoundThisError> {
        let config_dir = xdg_config_home();
        let data_dir = xdg_data_home();
        let manage = !systemd::is_test_or_ci();
        Self::uninstall_from_dirs(&config_dir, &data_dir, manage)?;
        println!("\n🗑️ SoundThis successfully uninstalled!\n");
        Ok(())
    }

    pub fn uninstall_from(home: &Path, manage_systemd: bool) -> Result<(), SoundThisError> {
        Self::uninstall_from_dirs(
            &home.join(".config"),
            &home.join(".local/share"),
            manage_systemd,
        )
    }

    pub fn uninstall_from_dirs(
        config_home: &Path,
        data_home: &Path,
        manage_systemd: bool,
    ) -> Result<(), SoundThisError> {
        info!("Uninstalling SoundThis...");

        // 1. Stop systemd daemon
        if manage_systemd {
            let _ = SystemdManager::stop_and_disable("soundthis.service");
        }
        let service_file = config_home.join("systemd/user/soundthis.service");
        if service_file.exists() {
            let _ = fs::remove_file(&service_file);
            if manage_systemd {
                let _ = SystemdManager::daemon_reload();
            }
            info!("Removed {}", service_file.display());
        }

        // 2. Remove plugin files
        let plugin_dir = config_home.join("omarchy/plugins/soundthis");
        if plugin_dir.exists() {
            let _ = fs::remove_dir_all(&plugin_dir);
            info!("Removed {}", plugin_dir.display());
        }

        // 3. Remove desktop entry and icon
        let apps_dir = data_home.join("applications");
        let desktop_file = apps_dir.join("soundthis.desktop");
        if desktop_file.exists() {
            let _ = fs::remove_file(&desktop_file);
            info!("Removed {}", desktop_file.display());
            let _ = Command::new("update-desktop-database")
                .arg(&apps_dir)
                .status();
        }
        let icon_file = data_home.join("icons/hicolor/scalable/apps/soundthis.svg");
        if icon_file.exists() {
            let _ = fs::remove_file(&icon_file);
            info!("Removed {}", icon_file.display());
        }

        // 4. Remove Omarchy theme-set hook
        let hook_file = config_home.join("omarchy/hooks/theme-set.d/soundthis");
        if hook_file.exists() {
            let _ = fs::remove_file(&hook_file);
            info!("Removed {}", hook_file.display());
        }

        // 5. Remove from Omarchy shell.json (atomic write)
        let shell_config_file = config_home.join("omarchy/shell.json");
        if shell_config_file.exists() {
            if let Ok(content) = fs::read_to_string(&shell_config_file) {
                if let Ok(mut json) = serde_json::from_str::<serde_json::Value>(&content) {
                    if let Some(right_layout) = json
                        .get_mut("bar")
                        .and_then(|b| b.get_mut("layout"))
                        .and_then(|l| l.get_mut("right"))
                        .and_then(|r| r.as_array_mut())
                    {
                        right_layout.retain(|item| {
                            item.as_str() != Some("soundthis")
                                && item.get("id").and_then(|v| v.as_str()) != Some("soundthis")
                        });
                        if let Ok(updated) = serde_json::to_string_pretty(&json) {
                            let _ = atomic_write(&shell_config_file, updated.as_bytes());
                            info!("Removed soundthis widget from shell.json");
                        }
                    }
                }
            }
        }

        // 6. Reload Omarchy shell
        if manage_systemd {
            let _ = Command::new("omarchy")
                .args(["plugin", "disable", "soundthis"])
                .status();
            let _ = Command::new("omarchy").args(["restart", "shell"]).status();
        }

        Ok(())
    }
}
