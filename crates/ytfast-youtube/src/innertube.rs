use anyhow::{Context, Result};
use reqwest::Client;
use serde_json::{Value, json};
use ytfast_core::Track;

const INNERTUBE_SEARCH: &str = "https://www.youtube.com/youtubei/v1/search?prettyPrint=false";
const INNERTUBE_NEXT: &str = "https://www.youtube.com/youtubei/v1/next?prettyPrint=false";

#[derive(Clone)]
pub struct InnerTubeClient {
    http: Client,
}

impl InnerTubeClient {
    pub fn new(http: Client) -> Self {
        Self { http }
    }

    fn client_context() -> Value {
        json!({
            "client": {
                "clientName": "WEB",
                "clientVersion": "2.20251101.00.00",
                "hl": "en",
                "gl": "US"
            }
        })
    }

    pub async fn search(&self, query: &str, limit: usize) -> Result<Vec<Track>> {
        let body = json!({
            "context": Self::client_context(),
            "query": query,
            // Restrict to videos (skip channels/shelves when possible).
            "params": "EgIQAQ%3D%3D"
        });
        let resp: Value = self
            .http
            .post(INNERTUBE_SEARCH)
            .json(&body)
            .send()
            .await
            .context("InnerTube search request failed")?
            .error_for_status()?
            .json()
            .await
            .context("InnerTube search JSON decode failed")?;

        Ok(extract_tracks(&resp, "videoRenderer", limit))
    }

    pub async fn related(&self, video_id: &str, limit: usize) -> Result<Vec<Track>> {
        let body = json!({
            "context": Self::client_context(),
            "videoId": video_id,
            "playlistId": format!("RD{video_id}")
        });
        let resp: Value = self
            .http
            .post(INNERTUBE_NEXT)
            .json(&body)
            .send()
            .await
            .context("InnerTube next request failed")?
            .error_for_status()?
            .json()
            .await
            .context("InnerTube next JSON decode failed")?;

        let mut tracks = extract_tracks(&resp, "playlistPanelVideoRenderer", limit);
        if tracks.is_empty() {
            tracks = extract_tracks(&resp, "compactVideoRenderer", limit);
        }
        tracks.retain(|t| t.id != video_id);
        Ok(tracks)
    }
}

fn extract_tracks(root: &Value, renderer_key: &str, limit: usize) -> Vec<Track> {
    let mut out = Vec::new();
    let mut stack = vec![root];
    while let Some(node) = stack.pop() {
        if out.len() >= limit {
            break;
        }
        match node {
            Value::Object(map) => {
                if let Some(renderer) = map.get(renderer_key) {
                    if let Some(track) = parse_renderer(renderer) {
                        if !out.iter().any(|t: &Track| t.id == track.id) {
                            out.push(track);
                        }
                    }
                } else {
                    for val in map.values().rev() {
                        stack.push(val);
                    }
                }
            }
            Value::Array(arr) => {
                for val in arr.iter().rev() {
                    stack.push(val);
                }
            }
            _ => {}
        }
    }
    out
}

fn parse_renderer(v: &Value) -> Option<Track> {
    let id = v.get("videoId")?.as_str()?.to_owned();
    if id.len() != 11 {
        return None;
    }
    let title = read_text(v.get("title")?)?;
    let channel = v
        .get("ownerText")
        .or_else(|| v.get("longBylineText"))
        .or_else(|| v.get("shortBylineText"))
        .and_then(read_text)
        .unwrap_or_else(|| "Unknown".to_owned());

    let duration_secs = v
        .get("lengthText")
        .and_then(read_text)
        .and_then(|s| parse_duration_text(&s));

    // Skip live streams (no duration) from music results? Keep them, just duration_secs = None.
    let thumbnail_url = v
        .get("thumbnail")
        .and_then(|t| t.get("thumbnails"))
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
}

fn read_text(v: &Value) -> Option<String> {
    if let Some(simple) = v.get("simpleText").and_then(Value::as_str) {
        return Some(simple.to_owned());
    }
    let runs = v.get("runs")?.as_array()?;
    let mut buf = String::new();
    for run in runs {
        if let Some(t) = run.get("text").and_then(Value::as_str) {
            buf.push_str(t);
        }
    }
    (!buf.is_empty()).then_some(buf)
}

pub(crate) fn parse_duration_text(text: &str) -> Option<u64> {
    let parts: Vec<u64> = text
        .trim()
        .split(':')
        .map(|p| p.trim().parse::<u64>().ok())
        .collect::<Option<Vec<_>>>()?;
    match parts.as_slice() {
        [m, s] => Some(m * 60 + s),
        [h, m, s] => Some(h * 3600 + m * 60 + s),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_video_renderer_tracks() {
        let sample = json!({
            "contents": [{
                "videoRenderer": {
                    "videoId": "dQw4w9WgXcQ",
                    "title": { "runs": [{ "text": "Never Gonna Give You Up" }] },
                    "ownerText": { "runs": [{ "text": "Rick Astley" }] },
                    "lengthText": { "simpleText": "3:33" },
                    "thumbnail": { "thumbnails": [{ "url": "https://i.ytimg.com/vi/dQw4w9WgXcQ/default.jpg" }] }
                }
            }]
        });
        let tracks = extract_tracks(&sample, "videoRenderer", 10);
        assert_eq!(tracks.len(), 1);
        assert_eq!(tracks[0].id, "dQw4w9WgXcQ");
        assert_eq!(tracks[0].title, "Never Gonna Give You Up");
        assert_eq!(tracks[0].channel, "Rick Astley");
        assert_eq!(tracks[0].duration_secs, Some(213));
    }

    #[test]
    fn parses_durations() {
        assert_eq!(parse_duration_text("3:33"), Some(213));
        assert_eq!(parse_duration_text("1:02:03"), Some(3723));
        assert_eq!(parse_duration_text("LIVE"), None);
    }
}
