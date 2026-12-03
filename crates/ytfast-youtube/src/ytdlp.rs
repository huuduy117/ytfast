use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, RwLock};
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use reqwest::Client;
use ring::digest::{SHA256, digest};
use serde_json::Value;
use tokio::process::Command;
use ytfast_core::Track;

use crate::cache::{ResolvedStream, now_unix_secs, parse_expire_unix};

/// Prefer M4A/AAC (itag 140) so symphonia decodes 100% pure Rust without C/Opus deps.
const AUDIO_FORMAT_SELECTOR: &str = "bestaudio[ext=m4a]/bestaudio[acodec^=mp4a]/bestaudio";
const YTDLP_RELEASES_BASE: &str = "https://github.com/yt-dlp/yt-dlp/releases/latest/download";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum YtDlpStatus {
    Checking,
    Installed {
        version: String,
        managed: bool,
    },
    Missing,
    Updating,
}

#[derive(Clone, Debug)]
pub struct YtDlp {
    binary: Arc<RwLock<PathBuf>>,
    managed_path: Option<PathBuf>,
}

impl YtDlp {
    /// Prefers a managed binary inside `<data_dir>/bin/` when present, else falls back to `PATH`.
    pub fn new(data_dir: Option<&Path>) -> Self {
        let managed_path = data_dir.map(managed_binary_path);
        let initial = match &managed_path {
            Some(path) if path.is_file() => path.clone(),
            _ => PathBuf::from(default_bin_name()),
        };
        Self {
            binary: Arc::new(RwLock::new(initial)),
            managed_path,
        }
    }

    fn current_binary(&self) -> PathBuf {
        self.binary
            .read()
            .map(|g| g.clone())
            .unwrap_or_else(|_| PathBuf::from(default_bin_name()))
    }

    fn is_using_managed(&self) -> bool {
        let current = self.current_binary();
        self.managed_path.as_ref().is_some_and(|m| m == &current)
    }

    fn command(&self) -> Command {
        command_for(&self.current_binary())
    }

    pub async fn check_status(&self) -> YtDlpStatus {
        let bin = self.current_binary();
        if let Some(version) = query_version(&bin).await {
            return YtDlpStatus::Installed {
                version,
                managed: self.is_using_managed(),
            };
        }
        let fallback = PathBuf::from(default_bin_name());
        if bin != fallback
            && let Some(version) = query_version(&fallback).await
        {
            if let Ok(mut guard) = self.binary.write() {
                *guard = fallback;
            }
            return YtDlpStatus::Installed {
                version,
                managed: false,
            };
        }
        YtDlpStatus::Missing
    }

    /// Downloads the official `yt-dlp` release binary from GitHub, verifies its SHA-256
    /// against `SHA2-256SUMS`, atomically replaces the managed copy, and activates it live.
    pub async fn download_or_update(&self, http: &Client) -> Result<YtDlpStatus> {
        let target = self
            .managed_path
            .clone()
            .ok_or_else(|| anyhow!("No data directory configured for managed yt-dlp"))?;
        let asset = release_asset_name();

        let sums_url = format!("{YTDLP_RELEASES_BASE}/SHA2-256SUMS");
        let sums_text = http
            .get(&sums_url)
            .send()
            .await
            .context("Failed to download yt-dlp SHA2-256SUMS")?
            .error_for_status()
            .context("GitHub returned an error for yt-dlp SHA2-256SUMS")?
            .text()
            .await?;

        let expected_hash = parse_sha256sums(&sums_text, asset)
            .ok_or_else(|| anyhow!("No SHA-256 checksum found for {asset} in SHA2-256SUMS"))?;

        let check_target = target.clone();
        let check_hash = expected_hash.clone();
        let already_current = tokio::task::spawn_blocking(move || {
            file_matches_sha256(&check_target, &check_hash)
        })
        .await
        .unwrap_or(false);

        if already_current && let Some(version) = query_version(&target).await {
            if let Ok(mut guard) = self.binary.write() {
                *guard = target;
            }
            return Ok(YtDlpStatus::Installed {
                version,
                managed: true,
            });
        }

        let bin_url = format!("{YTDLP_RELEASES_BASE}/{asset}");
        let bytes = http
            .get(&bin_url)
            .timeout(Duration::from_secs(300))
            .send()
            .await
            .with_context(|| format!("Failed to download {asset}"))?
            .error_for_status()
            .with_context(|| format!("GitHub returned an error downloading {asset}"))?
            .bytes()
            .await?;

        verify_sha256(&bytes, &expected_hash)?;

        let write_target = target.clone();
        tokio::task::spawn_blocking(move || write_verified_binary(&write_target, &bytes))
            .await
            .context("yt-dlp write task panicked")??;

        let version = query_version_with_retry(&target)
            .await
            .ok_or_else(|| anyhow!("Downloaded yt-dlp binary did not respond to --version"))?;

        if let Ok(mut guard) = self.binary.write() {
            *guard = target;
        }

        Ok(YtDlpStatus::Installed {
            version,
            managed: true,
        })
    }

    pub async fn resolve_audio(&self, video_id: &str) -> Result<ResolvedStream> {
        let watch_url = format!("https://www.youtube.com/watch?v={video_id}");
        let output = self
            .command()
            .args([
                "--no-playlist",
                "--no-warnings",
                "--no-check-formats",
                "--no-cache-dir",
                "--socket-timeout",
                "15",
                "--extractor-args",
                "youtube:player_client=visionos,web;skip=hls,dash,translated_subs",
                "-f",
                AUDIO_FORMAT_SELECTOR,
                "--dump-single-json",
                &watch_url,
            ])
            .output()
            .await
            .with_context(|| {
                format!(
                    "Failed to run {:?}. Click 'Download yt-dlp' or install yt-dlp in PATH.",
                    self.current_binary()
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

        let content_length = json
            .get("filesize")
            .or_else(|| json.get("filesize_approx"))
            .and_then(Value::as_u64);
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
            duration_secs: json
                .get("duration")
                .and_then(Value::as_f64)
                .map(|d| d as u64),
            thumbnail_url: json
                .get("thumbnail")
                .and_then(Value::as_str)
                .map(str::to_owned),
        };

        Ok(ResolvedStream {
            track,
            url: stream_url,
            content_length,
            user_agent: None,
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

fn default_bin_name() -> &'static str {
    #[cfg(target_os = "windows")]
    {
        "yt-dlp.exe"
    }
    #[cfg(not(target_os = "windows"))]
    {
        "yt-dlp"
    }
}

fn release_asset_name() -> &'static str {
    #[cfg(target_os = "windows")]
    {
        "yt-dlp.exe"
    }
    #[cfg(target_os = "macos")]
    {
        "yt-dlp_macos"
    }
    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    {
        "yt-dlp"
    }
}

pub fn managed_binary_path(data_dir: &Path) -> PathBuf {
    data_dir.join("bin").join(default_bin_name())
}

fn command_for(binary: &Path) -> Command {
    let mut cmd = Command::new(binary);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    // Prevent a console window from flashing over fullscreen games on Windows.
    #[cfg(target_os = "windows")]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

async fn query_version(binary: &Path) -> Option<String> {
    let out = command_for(binary).arg("--version").output().await.ok()?;
    if !out.status.success() {
        return None;
    }
    let version = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    (!version.is_empty()).then_some(version)
}

async fn query_version_with_retry(binary: &Path) -> Option<String> {
    for attempt in 0..5 {
        if let Some(version) = query_version(binary).await {
            return Some(version);
        }
        if attempt < 4 {
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
    }
    None
}

pub(crate) fn file_matches_sha256(path: &Path, expected_hex: &str) -> bool {
    path.is_file()
        && fs::read(path)
            .ok()
            .is_some_and(|bytes| verify_sha256(&bytes, expected_hex).is_ok())
}

fn write_verified_binary(target: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = target.with_extension("tmp");
    let write_res = (|| -> Result<()> {
        let mut file = File::create(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        Ok(())
    })();
    if let Err(e) = write_res {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Err(e) = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o755)) {
            let _ = fs::remove_file(&tmp);
            return Err(e.into());
        }
    }
    for attempt in 0..5 {
        match fs::rename(&tmp, target) {
            Ok(()) => return Ok(()),
            Err(e)
                if (e.kind() == std::io::ErrorKind::PermissionDenied
                    || e.raw_os_error() == Some(32))
                    && attempt < 4 =>
            {
                std::thread::sleep(Duration::from_millis(200));
            }
            Err(e) => {
                let _ = fs::remove_file(&tmp);
                return Err(e.into());
            }
        }
    }
    Ok(())
}

pub(crate) fn parse_sha256sums(sums: &str, asset_name: &str) -> Option<String> {
    for line in sums.lines() {
        let mut parts = line.split_whitespace();
        let (Some(hash), Some(name)) = (parts.next(), parts.next()) else {
            continue;
        };
        let normalized = name.trim_start_matches('*').trim_start_matches("./");
        if normalized == asset_name
            && hash.len() == 64
            && hash.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

pub(crate) fn verify_sha256(bytes: &[u8], expected_hex: &str) -> Result<()> {
    let actual = digest(&SHA256, bytes);
    let mut actual_hex = String::with_capacity(64);
    for b in actual.as_ref() {
        use std::fmt::Write;
        let _ = write!(&mut actual_hex, "{b:02x}");
    }
    if actual_hex != expected_hex.to_ascii_lowercase() {
        bail!(
            "SHA-256 checksum mismatch for yt-dlp (expected {expected_hex}, got {actual_hex})"
        );
    }
    Ok(())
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_sha256sums_and_rejects_tampered_bytes() {
        let sums = "\n# yt-dlp release checksums\n\
b94d27b9934d3e08a52e52d7da7dabfac484efe37a5380ee9088f7ace2efcde9  yt-dlp.exe\n\
e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855  yt-dlp\n";

        let expected = parse_sha256sums(sums, "yt-dlp.exe").unwrap();
        assert_eq!(
            expected,
            "b94d27b9934d3e08a52e52d7da7dabfac484efe37a5380ee9088f7ace2efcde9"
        );
        assert!(verify_sha256(b"hello world", &expected).is_ok());
        assert!(verify_sha256(b"tampered!", &expected).is_err());
        assert!(parse_sha256sums(sums, "nonexistent.bin").is_none());
    }

    #[test]
    fn file_matches_sha256_detects_matching_and_stale_files() {
        let path = std::env::temp_dir().join(format!("ytfast-sha-test-{}.bin", std::process::id()));
        fs::write(&path, b"hello world").unwrap();
        assert!(file_matches_sha256(
            &path,
            "b94d27b9934d3e08a52e52d7da7dabfac484efe37a5380ee9088f7ace2efcde9"
        ));
        assert!(!file_matches_sha256(
            &path,
            "0000000000000000000000000000000000000000000000000000000000000000"
        ));
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn write_verified_binary_overwrites_target_without_leaving_tmp() {
        let target =
            std::env::temp_dir().join(format!("ytfast-write-test-{}.exe", std::process::id()));
        let tmp = target.with_extension("tmp");
        write_verified_binary(&target, b"old-bin").unwrap();
        write_verified_binary(&target, b"new-bin").unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"new-bin");
        assert!(!tmp.exists());
        let _ = fs::remove_file(&target);
    }
}
