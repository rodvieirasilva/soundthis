use crate::config::fs_util::atomic_write;
use crate::config::ServerConfig;
use crate::error::SoundThisError;
use rcgen::generate_simple_self_signed;
use std::fs;
use tracing::info;

impl ServerConfig {
    pub fn resolve_tls_pem(&self, lan_ip: &str) -> Result<(Vec<u8>, Vec<u8>), SoundThisError> {
        let (cert_file, key_file) = match (&self.tls.cert_path, &self.tls.key_path) {
            (Some(c), Some(k)) => (c.clone(), k.clone()),
            _ => {
                let dir = Self::certs_dir();
                (dir.join("cert.pem"), dir.join("key.pem"))
            }
        };

        if cert_file.exists() && key_file.exists() {
            let cert_bytes = fs::read(&cert_file).map_err(|e| {
                SoundThisError::Network(format!(
                    "Failed to read cert file {}: {e}",
                    cert_file.display()
                ))
            })?;
            let key_bytes = fs::read(&key_file).map_err(|e| {
                SoundThisError::Network(format!(
                    "Failed to read key file {}: {e}",
                    key_file.display()
                ))
            })?;
            return Ok((cert_bytes, key_bytes));
        }

        if self.tls.auto_generate {
            info!(
                "Auto-generating self-signed TLS certificates for localhost and {}",
                lan_ip
            );
            let subject_alt_names = vec![
                "localhost".to_string(),
                "127.0.0.1".to_string(),
                lan_ip.to_string(),
            ];

            let cert = generate_simple_self_signed(subject_alt_names).map_err(|e| {
                SoundThisError::Network(format!("Failed to generate self-signed cert: {e}"))
            })?;

            let cert_pem = cert.cert.pem();
            let key_pem = cert.signing_key.serialize_pem();

            atomic_write(&cert_file, cert_pem.as_bytes())?;
            atomic_write(&key_file, key_pem.as_bytes())?;
            info!(
                "Saved self-signed TLS certificates to {}",
                cert_file.display()
            );

            return Ok((cert_pem.into_bytes(), key_pem.into_bytes()));
        }

        Err(SoundThisError::Network(format!(
            "Certificate file {} or key file {} not found and auto_generate is false",
            cert_file.display(),
            key_file.display()
        )))
    }
}
