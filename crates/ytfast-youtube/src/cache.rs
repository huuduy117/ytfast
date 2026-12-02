use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use url::Url;
use ytfast_core::Track;

/// Renew cached URLs 10 minutes before YouTube's `expire` timestamp.
pub const EXPIRY_MARGIN_SECS: u64 = 600;
/// Fallback TTL when a URL carries no `expire=` parameter.
const DEFAULT_TTL_SECS: u64 = 3600;

#[derive(Clone, Debug)]
pub struct ResolvedStream {
    pub track: Track,
    pub url: String,
    pub content_length: Option<u64>,
    pub user_agent: Option<String>,
    pub expires_at_unix: u64,
}

impl ResolvedStream {
    pub fn is_fresh_at(&self, now_unix: u64) -> bool {
        now_unix + EXPIRY_MARGIN_SECS < self.expires_at_unix
    }
}

/// Extracts GoogleVideo's `expire=<unix_ts>` query parameter if present.
pub fn parse_expire_unix(stream_url: &str, now_unix: u64) -> u64 {
    Url::parse(stream_url)
        .ok()
        .and_then(|u| {
            u.query_pairs()
                .find(|(k, _)| k == "expire")
                .and_then(|(_, v)| v.parse::<u64>().ok())
        })
        .unwrap_or(now_unix + DEFAULT_TTL_SECS)
}

pub fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[derive(Default)]
pub struct StreamCache {
    entries: Mutex<HashMap<String, ResolvedStream>>,
}

impl StreamCache {
    pub fn get(&self, video_id: &str) -> Option<ResolvedStream> {
        let now = now_unix_secs();
        let mut map = self.entries.lock().ok()?;
        match map.get(video_id) {
            Some(entry) if entry.is_fresh_at(now) => Some(entry.clone()),
            Some(_) => {
                map.remove(video_id);
                None
            }
            None => None,
        }
    }

    pub fn put(&self, stream: ResolvedStream) {
        if let Ok(mut map) = self.entries.lock() {
            // Keep cache bounded so long gaming sessions never leak memory.
            if map.len() > 256 {
                let now = now_unix_secs();
                map.retain(|_, v| v.is_fresh_at(now));
            }
            map.insert(stream.track.id.clone(), stream);
        }
    }

    pub fn remove(&self, video_id: &str) {
        if let Ok(mut map) = self.entries.lock() {
            map.remove(video_id);
        }
    }

    pub fn contains_fresh(&self, video_id: &str) -> bool {
        let now = now_unix_secs();
        self.entries
            .lock()
            .ok()
            .and_then(|map| map.get(video_id).map(|entry| entry.is_fresh_at(now)))
            .unwrap_or(false)
    }

    pub fn seed(&self, streams: impl IntoIterator<Item = ResolvedStream>) {
        let now = now_unix_secs();
        if let Ok(mut map) = self.entries.lock() {
            for stream in streams {
                if map.len() >= 256 {
                    break;
                }
                let is_broken_ios = stream
                    .user_agent
                    .as_deref()
                    .is_some_and(|ua| ua.starts_with("com.google.ios.youtube/"));
                if !is_broken_ios && stream.is_fresh_at(now) {
                    map.insert(stream.track.id.clone(), stream);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_expire_param_and_respects_margin() {
        let url = "https://rr1---sn.googlevideo.com/videoplayback?expire=2000000000&itag=140";
        assert_eq!(parse_expire_unix(url, 1000), 2_000_000_000);

        let stream = ResolvedStream {
            track: Track {
                id: "abc12345678".into(),
                title: "Song".into(),
                channel: "Artist".into(),
                duration_secs: Some(200),
                thumbnail_url: None,
            },
            url: url.into(),
            content_length: None,
            user_agent: None,
            expires_at_unix: 10_000,
        };
        assert!(stream.is_fresh_at(9_000));
        assert!(!stream.is_fresh_at(9_500));
    }
}
