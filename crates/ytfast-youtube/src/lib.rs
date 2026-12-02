pub mod cache;
pub mod innertube;
pub mod ytdlp;

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Result, anyhow};
use reqwest::Client;
use tokio::sync::broadcast;
use tracing::{debug, warn};
use ytfast_core::Track;

pub use cache::{EXPIRY_MARGIN_SECS, ResolvedStream, StreamCache, now_unix_secs};
pub use innertube::InnerTubeClient;
pub use ytdlp::{YtDlp, YtDlpStatus};

type InFlightMap = Mutex<HashMap<String, broadcast::Sender<Result<ResolvedStream, String>>>>;

#[derive(Clone)]
pub struct YouTubeService {
    http: Client,
    innertube: InnerTubeClient,
    ytdlp: YtDlp,
    cache: Arc<StreamCache>,
    in_flight: Arc<InFlightMap>,
}

struct InFlightGuard {
    map: Arc<InFlightMap>,
    video_id: String,
}

impl Drop for InFlightGuard {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.map.lock() {
            guard.remove(&self.video_id);
        }
    }
}

impl YouTubeService {
    pub fn new(data_dir: Option<&Path>) -> Result<Self> {
        let http = Client::builder()
            .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36")
            .gzip(true)
            .connect_timeout(Duration::from_secs(5))
            .tcp_keepalive(Duration::from_secs(30))
            .pool_idle_timeout(Duration::from_secs(90))
            .pool_max_idle_per_host(8)
            .timeout(Duration::from_secs(60))
            .build()?;

        Ok(Self {
            innertube: InnerTubeClient::new(http.clone()),
            http,
            ytdlp: YtDlp::new(data_dir),
            cache: Arc::new(StreamCache::default()),
            in_flight: Arc::new(Mutex::new(HashMap::new())),
        })
    }

    pub fn seed_cache(&self, streams: impl IntoIterator<Item = ResolvedStream>) {
        self.cache.seed(streams);
    }

    pub fn is_cached_fresh(&self, video_id: &str) -> bool {
        self.cache.contains_fresh(video_id)
    }

    pub async fn ytdlp_status(&self) -> YtDlpStatus {
        self.ytdlp.check_status().await
    }

    pub async fn update_ytdlp(&self) -> Result<YtDlpStatus> {
        self.ytdlp.download_or_update(&self.http).await
    }

    /// Searches YouTube fast via InnerTube, falling back to `yt-dlp ytsearch` if InnerTube fails.
    pub async fn search(&self, query: &str, limit: usize) -> Result<Vec<Track>> {
        match self.innertube.search(query, limit).await {
            Ok(tracks) if !tracks.is_empty() => Ok(tracks),
            Ok(_) | Err(_) => {
                warn!("InnerTube search unavailable, falling back to yt-dlp");
                self.ytdlp.search(query, limit).await
            }
        }
    }

    /// Fetches related tracks for autoplay via InnerTube `/next`.
    pub async fn related(&self, video_id: &str, limit: usize) -> Result<Vec<Track>> {
        self.innertube.related(video_id, limit).await
    }

    /// Fetches metadata for a single video URL/ID.
    pub async fn fetch_track(&self, video_id: &str) -> Result<Track> {
        let resolved = self.resolve_audio_stream(video_id).await?;
        Ok(resolved.track)
    }

    /// Fetches playlist tracks fast via InnerTube `/browse`, falling back to `yt-dlp` on failure.
    pub async fn fetch_playlist(&self, playlist_id: &str) -> Result<(String, Vec<Track>)> {
        match self.innertube.playlist(playlist_id).await {
            Ok((title, tracks)) if !tracks.is_empty() => Ok((title, tracks)),
            Ok(_) | Err(_) => {
                warn!(%playlist_id, "InnerTube playlist unavailable, falling back to yt-dlp");
                self.ytdlp.fetch_playlist(playlist_id).await
            }
        }
    }

    /// Resolves a playable M4A/AAC stream URL (cached until near its `expire=` timestamp).
    pub async fn resolve_audio_stream(&self, video_id: &str) -> Result<ResolvedStream> {
        self.resolve_audio_stream_opts(video_id, false)
            .await
            .map(|(stream, _)| stream)
    }

    /// Resolves a playable M4A/AAC stream URL, returning `(stream, freshly_resolved)`.
    /// When `force_ytdlp` is false, checks RAM cache and joins any in-flight resolution for `video_id`,
    /// then tries InnerTube `/player` first before falling back to `yt-dlp`.
    pub async fn resolve_audio_stream_opts(
        &self,
        video_id: &str,
        force_ytdlp: bool,
    ) -> Result<(ResolvedStream, bool)> {
        loop {
            if !force_ytdlp && let Some(cached) = self.cache.get(video_id) {
                return Ok((cached, false));
            }

            let mut subscriber = None;
            let mut leader: Option<(broadcast::Sender<Result<ResolvedStream, String>>, InFlightGuard)> =
                None;

            if !force_ytdlp && let Ok(mut map) = self.in_flight.lock() {
                if let Some(existing_tx) = map.get(video_id) {
                    subscriber = Some(existing_tx.subscribe());
                } else {
                    let (tx, _) = broadcast::channel(4);
                    map.insert(video_id.to_owned(), tx.clone());
                    leader = Some((
                        tx,
                        InFlightGuard {
                            map: self.in_flight.clone(),
                            video_id: video_id.to_owned(),
                        },
                    ));
                }
            }

            if let Some(mut rx) = subscriber {
                match rx.recv().await {
                    Ok(Ok(stream)) => return Ok((stream, false)),
                    Ok(Err(msg)) => return Err(anyhow!(msg)),
                    Err(_) => continue,
                }
            }

            let result = if force_ytdlp {
                self.cache.remove(video_id);
                self.ytdlp.resolve_audio(video_id).await
            } else {
                match self.innertube.player(video_id).await {
                    Ok(resolved) => Ok(resolved),
                    Err(e) => {
                        debug!(%video_id, "InnerTube player failed ({e}), falling back to yt-dlp");
                        self.ytdlp.resolve_audio(video_id).await
                    }
                }
            };

            return match result {
                Ok(resolved) => {
                    self.cache.put(resolved.clone());
                    if let Some((tx, _guard)) = leader {
                        let _ = tx.send(Ok(resolved.clone()));
                    }
                    Ok((resolved, true))
                }
                Err(e) => {
                    if let Some((tx, _guard)) = leader {
                        let _ = tx.send(Err(e.to_string()));
                    }
                    Err(e)
                }
            };
        }
    }

    pub fn invalidate_stream(&self, video_id: &str) {
        self.cache.remove(video_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inflight_guard_cleans_up_on_drop_and_seed_cache_checks_freshness() {
        let svc = YouTubeService::new(None).unwrap();
        let (tx, _) = broadcast::channel(1);
        {
            svc.in_flight.lock().unwrap().insert("abc12345678".into(), tx);
            let _guard = InFlightGuard {
                map: svc.in_flight.clone(),
                video_id: "abc12345678".into(),
            };
            assert!(svc.in_flight.lock().unwrap().contains_key("abc12345678"));
        }
        assert!(!svc.in_flight.lock().unwrap().contains_key("abc12345678"));

        let now = now_unix_secs();
        let fresh = ResolvedStream {
            track: Track {
                id: "fresh111111".into(),
                title: "Fresh".into(),
                channel: "Ch".into(),
                duration_secs: Some(120),
                thumbnail_url: None,
            },
            url: "https://example.com/fresh".into(),
            content_length: None,
            user_agent: None,
            expires_at_unix: now + EXPIRY_MARGIN_SECS + 1200,
        };
        let stale = ResolvedStream {
            track: Track {
                id: "stale222222".into(),
                title: "Stale".into(),
                channel: "Ch".into(),
                duration_secs: Some(120),
                thumbnail_url: None,
            },
            url: "https://example.com/stale".into(),
            content_length: None,
            user_agent: None,
            expires_at_unix: now + 60,
        };
        svc.seed_cache([fresh, stale]);
        assert!(svc.is_cached_fresh("fresh111111"));
        assert!(!svc.is_cached_fresh("stale222222"));
    }
}
