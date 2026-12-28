use crate::config::Protocol;
use std::time::Duration;

#[derive(Debug, PartialEq, Eq, Clone)]
pub struct ClientSummary {
    pub name: String,
    pub ip: String,
}

#[derive(Debug, PartialEq, Eq, Clone)]
pub struct SimpleStatus {
    pub enabled: bool,
    pub clients: Vec<ClientSummary>,
}

pub fn build_local_api_url(protocol: Protocol, port: u16, path: &str) -> String {
    let scheme = protocol.scheme();
    let trimmed = path.trim_start_matches('/');
    format!("{scheme}://127.0.0.1:{port}/{trimmed}")
}

pub fn parse_status_json(val: &serde_json::Value) -> SimpleStatus {
    let enabled = val["enabled"].as_bool().unwrap_or(false);
    let mut clients = Vec::new();
    if let Some(list) = val["clients"].as_array() {
        for c in list {
            let name = c["name"].as_str().unwrap_or("Device").to_string();
            let ip = c["ip"].as_str().unwrap_or("unknown").to_string();
            clients.push(ClientSummary { name, ip });
        }
    }
    SimpleStatus { enabled, clients }
}

fn run_outside_tokio<T, F>(f: F) -> Result<T, Box<dyn std::error::Error>>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, String> + Send + 'static,
{
    if tokio::runtime::Handle::try_current().is_ok() {
        let res = std::thread::spawn(f)
            .join()
            .map_err(|_| "HTTP worker thread panicked".to_string())?;
        res.map_err(|e| e.into())
    } else {
        f().map_err(|e| e.into())
    }
}

fn blocking_http_client() -> Result<reqwest::blocking::Client, String> {
    reqwest::blocking::Client::builder()
        .timeout(Duration::from_millis(800))
        .danger_accept_invalid_certs(true)
        .build()
        .map_err(|e| e.to_string())
}

pub fn fetch_status(port: u16) -> Result<SimpleStatus, Box<dyn std::error::Error>> {
    fetch_status_for(Protocol::Http, port)
}

pub fn fetch_status_for(
    protocol: Protocol,
    port: u16,
) -> Result<SimpleStatus, Box<dyn std::error::Error>> {
    let url = build_local_api_url(protocol, port, "/api/v1/status");
    run_outside_tokio(move || {
        let client = blocking_http_client()?;
        let resp = client.get(&url).send().map_err(|e| e.to_string())?;
        if !resp.status().is_success() {
            return Err(format!(
                "Unexpected HTTP status {} from {url}",
                resp.status()
            ));
        }
        let val: serde_json::Value = resp.json().map_err(|e| e.to_string())?;
        Ok(parse_status_json(&val))
    })
}

pub fn ureq_post(url: &str) -> Result<(), Box<dyn std::error::Error>> {
    let url = url.to_string();
    run_outside_tokio(move || {
        let client = blocking_http_client()?;
        let resp = client.post(&url).send().map_err(|e| e.to_string())?;
        if !resp.status().is_success() {
            return Err(format!(
                "Unexpected HTTP status {} from {url}",
                resp.status()
            ));
        }
        Ok(())
    })
}
