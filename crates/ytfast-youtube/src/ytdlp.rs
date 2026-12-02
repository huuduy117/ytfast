use std::path::PathBuf;
use std::process::Stdio;

use anyhow::{Context, Result, anyhow, bail};
use serde_json::Value;
use tokio::process::Command;
use ytfast_core::Track;

use crate::cache::{ResolvedStream, now_unix_secs, parse_expire_unix};

/// Prefer M4A/AAC (itag 140) so symphonia decodes 100% pure Rust without C/Opus deps.
const AUDIO_FORMAT_SELECTOR: &str = "bestaudio[ext=m4a]/bestaudio[acodec^=mp4a]/bestaudio";

#[derive(Clone, Debug)]
pub struct YtDlp {
    binary: PathBuf,
}

impl YtDlp {
    pub fn new(custom_path: Option<PathBuf>) -> Self {
        Self {
            binary: custom_path.unwrap_or_else(|| PathBuf::from("yt-dlp")),
        }
    }

    fn command(&self) -> Command {
        let mut cmd = Command::new(&self.binary);
        cmd.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        // Prevent a console window from flashing over fullscreen games on Windows.
        #[cfg(target_os = "windows")]
        {
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        cmd
    }

    pub async fn resolve_audio(&self, video_id: &str) -> Result<ResolvedStream> {
        let watch_url = format!("https://www.youtube.com/watch?v={video_id}");
        let output = self
            .command()
            .args([
                "--no-playlist",
                "--no-warnings",
                "-f",
                AUDIO_FORMAT_SELECTOR,
                "--dump-single-json",
                &watch_url,
            ])
            .output()
            .await
            .with_context(|| {
                format!(
                    "Failed to run {:?}. Ensure yt-dlp is installed and in PATH.",
                    self.binary
                )
            })?;

        if !output.status.success() {
            let err = String::from_utf8_lossy(&output.stderr);
            bail!("yt-dlp failed: {}", err.trim());
        }

        let json: Value =
            serde_json::from_slice(&output.stdout).context("Invalid JSON from yt-dlp")?;

        let stream_url = json
            .get("url")
            .and_then(Value::as_str)
            .ok_or_else(|| anyhow!("yt-dlp returned no direct audio stream URL"))?
            .to_owned();

        let content_length = json.get("filesize").and_then(Value::as_u64);
        let now = now_unix_secs();
        let expires_at_unix = parse_expire_unix(&stream_url, now);

        let track = Track {
            id: json
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or(video_id)
                .to_owned(),
            title: json
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or("Unknown title")
                .to_owned(),
            channel: json
                .get("channel")
                .or_else(|| json.get("uploader"))
                .and_then(Value::as_str)
                .unwrap_or("Unknown")
                .to_owned(),
            duration_secs: json.get("duration").and_then(Value::as_f64).map(|d| d as u64),
            thumbnail_url: json
                .get("thumbnail")
                .and_then(Value::as_str)
                .map(str::to_owned),
        };

        Ok(ResolvedStream {
            track,
            url: stream_url,
            content_length,
            expires_at_unix,
        })
    }

    pub async fn search(&self, query: &str, limit: usize) -> Result<Vec<Track>> {
        let search_arg = format!("ytsearch{limit}:{query}");
        let output = self
            .command()
            .args(["--flat-playlist", "--no-warnings", "-J", &search_arg])
            .output()
            .await
            .context("Failed to run yt-dlp search")?;

        if !output.status.success() {
            let err = String::from_utf8_lossy(&output.stderr);
            bail!("yt-dlp search failed: {}", err.trim());
        }

        let json: Value = serde_json::from_slice(&output.stdout)?;
        Ok(parse_flat_entries(&json))
    }

    pub async fn fetch_playlist(&self, playlist_id: &str) -> Result<(String, Vec<Track>)> {
        let url = format!("https://www.youtube.com/playlist?list={playlist_id}");
        let output = self
            .command()
            .args(["--flat-playlist", "--no-warnings", "-J", &url])
            .output()
            .await
            .context("Failed to run yt-dlp playlist fetch")?;

        if !output.status.success() {
            let err = String::from_utf8_lossy(&output.stderr);
            bail!("yt-dlp playlist fetch failed: {}", err.trim());
        }

        let json: Value = serde_json::from_slice(&output.stdout)?;
        let title = json
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or("YouTube Playlist")
            .to_owned();
        Ok((title, parse_flat_entries(&json)))
    }
}

fn parse_flat_entries(json: &Value) -> Vec<Track> {
    let Some(entries) = json.get("entries").and_then(Value::as_array) else {
        return Vec::new();
    };
    entries
        .iter()
        .filter_map(|e| {
            let id = e.get("id").and_then(Value::as_str)?.to_owned();
            if id.len() != 11 {
                return None;
            }
            let title = e
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or("Unknown")
                .to_owned();
            if title == "[Deleted video]" || title == "[Private video]" {
                return None;
            }
            let channel = e
                .get("channel")
                .or_else(|| e.get("uploader"))
                .and_then(Value::as_str)
                .unwrap_or("Unknown")
                .to_owned();
            let duration_secs = e.get("duration").and_then(Value::as_f64).map(|d| d as u64);
            let thumbnail_url = e
                .get("thumbnails")
                .and_then(Value::as_array)
                .and_then(|arr| arr.first())
                .and_then(|t| t.get("url"))
                .and_then(Value::as_str)
                .map(str::to_owned);
            Some(Track {
                id,
                title,
                channel,
                duration_secs,
                thumbnail_url,
            })
        })
        .collect()
}
