use crate::audio::source::AudioSource;
use crate::config::BROADCAST_CAPACITY;
use crate::error::SoundThisError;
use crate::state::AppState;
use std::sync::Arc;
use tokio::sync::broadcast;
use tracing::info;

#[cfg(test)]
const INITIAL_RETRY_DELAY_MS: u64 = 10;
#[cfg(not(test))]
const INITIAL_RETRY_DELAY_MS: u64 = 500;

#[cfg(test)]
const MAX_RETRY_DELAY_MS: u64 = 80;
#[cfg(not(test))]
const MAX_RETRY_DELAY_MS: u64 = 10_000;

pub fn next_backoff_ms(current_ms: u64, max_ms: u64) -> u64 {
    current_ms.saturating_mul(2).min(max_ms)
}

pub struct AudioBroadcaster {
    sender: broadcast::Sender<Arc<Vec<u8>>>,
}

impl Default for AudioBroadcaster {
    fn default() -> Self {
        Self::new()
    }
}

impl AudioBroadcaster {
    pub fn new() -> Self {
        let (sender, _) = broadcast::channel(BROADCAST_CAPACITY);
        Self { sender }
    }

    pub fn subscribe(&self) -> broadcast::Receiver<Arc<Vec<u8>>> {
        self.sender.subscribe()
    }

    pub fn broadcast_chunk(&self, chunk: Arc<Vec<u8>>) {
        let _ = self.sender.send(chunk);
    }

    pub fn start_broadcasting<S>(
        &self,
        mut source: S,
        state: AppState,
    ) -> Result<(), SoundThisError>
    where
        S: AudioSource + 'static,
    {
        let sender = self.sender.clone();

        tokio::spawn(async move {
            info!("Starting audio capture & broadcast loop...");
            let mut retry_delay_ms = INITIAL_RETRY_DELAY_MS;
            loop {
                match source.start().await {
                    Ok(mut rx) => {
                        state.set_audio_ready(true);
                        let mut received_any = false;
                        while let Some(chunk) = rx.recv().await {
                            if !received_any {
                                received_any = true;
                                retry_delay_ms = INITIAL_RETRY_DELAY_MS;
                            }
                            // Only broadcast audio if server enabled
                            if state.is_enabled() {
                                let arc_chunk = Arc::new(chunk);
                                // It's normal if there are currently 0 active subscribers
                                let _ = sender.send(arc_chunk);
                            }
                        }
                        let _ = source.stop().await;
                        state.set_audio_ready(false);
                        tracing::warn!(
                            "Audio capture stream ended; restarting in {retry_delay_ms}ms..."
                        );
                    }
                    Err(e) => {
                        state.set_audio_ready(false);
                        crate::observability::log_exception(
                            &e,
                            &format!(
                                "Failed to start audio source; retrying in {retry_delay_ms}ms"
                            ),
                        );
                    }
                }
                tokio::time::sleep(tokio::time::Duration::from_millis(retry_delay_ms)).await;
                retry_delay_ms = next_backoff_ms(retry_delay_ms, MAX_RETRY_DELAY_MS);
            }
        });

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::source::MockAudioSource;
    use crate::config::Protocol;

    #[tokio::test]
    async fn test_broadcaster_with_mock_source() {
        let broadcaster = AudioBroadcaster::default();
        let state = AppState::new(9697, "127.0.0.1".into(), Protocol::Http);

        let mut sub = broadcaster.subscribe();
        let mock_chunks = vec![vec![10, 20, 30], vec![40, 50, 60]];
        let source = MockAudioSource::new(mock_chunks);

        assert!(broadcaster
            .start_broadcasting(source, state.clone())
            .is_ok());

        let chunk1 = tokio::time::timeout(tokio::time::Duration::from_millis(200), sub.recv())
            .await
            .expect("Timeout waiting for chunk 1")
            .expect("Recv error");
        assert_eq!(*chunk1, vec![10, 20, 30]);

        let chunk2 = tokio::time::timeout(tokio::time::Duration::from_millis(200), sub.recv())
            .await
            .expect("Timeout waiting for chunk 2")
            .expect("Recv error");
        assert_eq!(*chunk2, vec![40, 50, 60]);

        // Broadcast manual chunk
        broadcaster.broadcast_chunk(Arc::new(vec![99]));
        let chunk3 = sub.recv().await.unwrap();
        assert_eq!(*chunk3, vec![99]);
    }

    struct FailingMockAudioSource {
        attempts: usize,
    }

    #[async_trait::async_trait]
    impl AudioSource for FailingMockAudioSource {
        async fn start(&mut self) -> Result<tokio::sync::mpsc::Receiver<Vec<u8>>, SoundThisError> {
            self.attempts += 1;
            if self.attempts == 1 {
                Err(SoundThisError::AudioCapture("simulated failure".into()))
            } else {
                let (tx, rx) = tokio::sync::mpsc::channel(1);
                let _ = tx.send(vec![42]).await;
                Ok(rx)
            }
        }

        async fn stop(&mut self) -> Result<(), SoundThisError> {
            Ok(())
        }
    }

    #[tokio::test]
    async fn test_broadcaster_retry_on_error() {
        let broadcaster = AudioBroadcaster::default();
        let state = AppState::new(9697, "127.0.0.1".into(), Protocol::Http);

        let mut sub = broadcaster.subscribe();
        let source = FailingMockAudioSource { attempts: 0 };

        assert!(broadcaster.start_broadcasting(source, state).is_ok());

        let chunk = tokio::time::timeout(tokio::time::Duration::from_millis(500), sub.recv())
            .await
            .expect("Timeout waiting for recovered chunk")
            .expect("Recv error");
        assert_eq!(*chunk, vec![42]);
    }

    #[test]
    fn test_next_backoff_ms_exponential_cap() {
        assert_eq!(next_backoff_ms(500, 10_000), 1_000);
        assert_eq!(next_backoff_ms(1_000, 10_000), 2_000);
        assert_eq!(next_backoff_ms(8_000, 10_000), 10_000);
        assert_eq!(next_backoff_ms(10_000, 10_000), 10_000);
    }
}
