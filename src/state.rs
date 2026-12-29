use crate::config::Protocol;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tokio::sync::RwLock;

pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const GIT_SHA: &str = env!("SOUNDTHIS_GIT_SHA");
pub const BUILD_TIME_UTC: &str = env!("SOUNDTHIS_BUILD_TIME_UTC");
pub const REPOSITORY_URL: &str = "https://github.com/rodvieirasilva/soundthis";

#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ClientInfo {
    #[schema(example = "192.168.1.50:48291")]
    pub id: String,
    #[schema(example = "Device")]
    pub name: String,
    #[schema(example = "192.168.1.50")]
    pub ip: String,
    #[schema(example = 1710000000)]
    pub connected_at: u64,
    #[serde(default = "default_listening")]
    #[schema(example = true)]
    pub listening: bool,
}

fn default_listening() -> bool {
    true
}

#[derive(Clone)]
pub struct AppState {
    enabled: Arc<AtomicBool>,
    audio_ready: Arc<AtomicBool>,
    clients: Arc<RwLock<HashMap<String, ClientInfo>>>,
    theme_tx: tokio::sync::broadcast::Sender<crate::server::theme::ThemePalette>,
    pub port: u16,
    pub lan_ip: String,
    pub protocol: Protocol,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct StatusResponse {
    #[schema(example = true)]
    pub online: bool,
    #[schema(example = true)]
    pub enabled: bool,
    #[schema(example = "0.7.0")]
    pub version: &'static str,
    #[schema(example = "93c1391")]
    pub git_sha: &'static str,
    #[schema(example = "2026-12-28T00:00:00Z")]
    pub build_time_utc: &'static str,
    #[schema(example = "http")]
    pub protocol: &'static str,
    #[schema(example = 9697)]
    pub port: u16,
    #[schema(example = "192.168.1.100")]
    pub lan_ip: String,
    #[schema(example = "http://192.168.1.100:9697")]
    pub url: String,
    pub clients: Vec<ClientInfo>,
}

impl AppState {
    pub fn new(port: u16, lan_ip: String, protocol: Protocol) -> Self {
        let (theme_tx, _) = tokio::sync::broadcast::channel(32);
        Self {
            enabled: Arc::new(AtomicBool::new(true)),
            audio_ready: Arc::new(AtomicBool::new(true)),
            clients: Arc::new(RwLock::new(HashMap::new())),
            theme_tx,
            port,
            lan_ip,
            protocol,
        }
    }

    pub fn is_audio_ready(&self) -> bool {
        self.audio_ready.load(Ordering::SeqCst)
    }

    pub fn set_audio_ready(&self, ready: bool) {
        self.audio_ready.store(ready, Ordering::SeqCst);
    }

    pub fn broadcast_theme(&self, palette: crate::server::theme::ThemePalette) {
        let _ = self.theme_tx.send(palette);
    }

    pub fn subscribe_theme(
        &self,
    ) -> tokio::sync::broadcast::Receiver<crate::server::theme::ThemePalette> {
        self.theme_tx.subscribe()
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled.load(Ordering::SeqCst)
    }

    pub fn set_enabled(&self, val: bool) {
        self.enabled.store(val, Ordering::SeqCst);
    }

    pub fn toggle_enabled(&self) -> bool {
        let prev = self.enabled.fetch_xor(true, Ordering::SeqCst);
        !prev
    }

    pub async fn add_client(&self, info: ClientInfo) {
        let mut map = self.clients.write().await;
        map.insert(info.id.clone(), info);
    }

    pub async fn update_client_name(&self, id: &str, name: String) {
        let mut map = self.clients.write().await;
        if let Some(client) = map.get_mut(id) {
            client.name = name;
        }
    }

    pub async fn update_client_listening(&self, id: &str, listening: bool) {
        let mut map = self.clients.write().await;
        if let Some(client) = map.get_mut(id) {
            client.listening = listening;
        }
    }

    pub async fn remove_client(&self, id: &str) {
        let mut map = self.clients.write().await;
        map.remove(id);
    }

    pub async fn get_clients(&self) -> Vec<ClientInfo> {
        let map = self.clients.read().await;
        map.values().cloned().collect()
    }

    pub fn get_url(&self) -> String {
        let scheme = self.protocol.scheme();
        let detected = crate::network::ip::get_lan_ip();
        let lan_ip = if self.lan_ip == "127.0.0.1" && detected != "127.0.0.1" {
            detected
        } else {
            self.lan_ip.clone()
        };
        format!("{scheme}://{lan_ip}:{}", self.port)
    }

    pub async fn to_status_response(&self) -> StatusResponse {
        let scheme = self.protocol.scheme();
        let url = self.get_url();
        let lan_ip = if self.lan_ip == "127.0.0.1" {
            crate::network::ip::get_lan_ip()
        } else {
            self.lan_ip.clone()
        };
        StatusResponse {
            online: true,
            enabled: self.is_enabled(),
            version: APP_VERSION,
            git_sha: GIT_SHA,
            build_time_utc: BUILD_TIME_UTC,
            protocol: scheme,
            port: self.port,
            lan_ip,
            url,
            clients: self.get_clients().await,
        }
    }
}
