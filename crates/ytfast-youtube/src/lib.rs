pub mod cache;
pub mod innertube;
pub mod ytdlp;

use std::path::Path;
use std::sync::Arc;

use anyhow::Result;
use reqwest::Client;
use tracing::warn;
use ytfast_core::Track;

pub use cache::{ResolvedStream, StreamCache};
pub use innertube::InnerTubeClient;
pub use ytdlp::{YtDlp, YtDlpStatus};

#[derive(Clone)]
pub struct YouTubeService {
    http: Client,
    innertube: InnerTubeClient,
    ytdlp: YtDlp,
    cache: Arc<StreamCache>,
}

impl YouTubeService {
    pub fn new(data_dir: Option<&Path>) -> Result<Self> {
        let http = Client::builder()
            .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36")
            .gzip(true)
            .timeout(std::time::Duration::from_secs(60))
            .build()?;

        Ok(Self {
            innertube: InnerTubeClient::new(http.clone()),
            http,
            ytdlp: YtDlp::new(data_dir),
            cache: Arc::new(StreamCache::default()),
        })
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

    /// Fetches playlist tracks without resolving individual audio streams yet.
    pub async fn fetch_playlist(&self, playlist_id: &str) -> Result<(String, Vec<Track>)> {
        self.ytdlp.fetch_playlist(playlist_id).await
    }

    /// Resolves a playable M4A/AAC stream URL (cached until near its `expire=` timestamp).
    pub async fn resolve_audio_stream(&self, video_id: &str) -> Result<ResolvedStream> {
        if let Some(cached) = self.cache.get(video_id) {
            return Ok(cached);
        }
        let resolved = self.ytdlp.resolve_audio(video_id).await?;
        self.cache.put(resolved.clone());
        Ok(resolved)
    }

    pub fn invalidate_stream(&self, video_id: &str) {
        self.cache.remove(video_id);
    }
}
