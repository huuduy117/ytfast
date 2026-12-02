use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use reqwest::Client;
use reqwest::header::USER_AGENT;
use serde_json::{Value, json};
use ytfast_core::Track;

use crate::cache::{ResolvedStream, now_unix_secs, parse_expire_unix};

const INNERTUBE_SEARCH: &str = "https://www.youtube.com/youtubei/v1/search?prettyPrint=false";
const INNERTUBE_NEXT: &str = "https://www.youtube.com/youtubei/v1/next?prettyPrint=false";
const INNERTUBE_PLAYER: &str = "https://www.youtube.com/youtubei/v1/player?prettyPrint=false";
const INNERTUBE_BROWSE: &str = "https://www.youtube.com/youtubei/v1/browse?prettyPrint=false";

const PLAYER_TIMEOUT: Duration = Duration::from_secs(6);
const BROWSE_TIMEOUT: Duration = Duration::from_secs(8);
const API_TIMEOUT: Duration = Duration::from_secs(8);
const PLAYLIST_TRACK_LIMIT: usize = 500;

struct PlayerProfile {
    name: &'static str,
    client_name: &'static str,
    client_version: &'static str,
    client_id_header: &'static str,
    user_agent: &'static str,
    device_make: &'static str,
    device_model: &'static str,
    os_name: &'static str,
    os_version: &'static str,
    android_sdk_version: Option<u32>,
}

const PLAYER_PROFILES: [PlayerProfile; 2] = [
    PlayerProfile {
        name: "ANDROID_VR",
        client_name: "ANDROID_VR",
        client_version: "1.60.19",
        client_id_header: "28",
        user_agent: "com.google.android.apps.youtube.vr.oculus/1.60.19 (Linux; U; Android 12L; eureka-user Build/SQ3A.220605.009.A1) gzip",
        device_make: "Oculus",
        device_model: "Quest 3",
        os_name: "Android",
        os_version: "12L",
        android_sdk_version: Some(32),
    },
    PlayerProfile {
        name: "IOS",
        client_name: "IOS",
        client_version: "20.10.4",
        client_id_header: "5",
        user_agent: "com.google.ios.youtube/20.10.4 (iPhone16,2; U; CPU iOS 18_3_2 like Mac OS X;)",
        device_make: "Apple",
        device_model: "iPhone16,2",
        os_name: "iPhone",
        os_version: "18.3.2.22D82",
        android_sdk_version: None,
    },
];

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
            .timeout(API_TIMEOUT)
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
            .timeout(API_TIMEOUT)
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

    pub async fn player(&self, video_id: &str) -> Result<ResolvedStream> {
        let mut last_err = None;
        for profile in &PLAYER_PROFILES {
            let mut client_obj = json!({
                "clientName": profile.client_name,
                "clientVersion": profile.client_version,
                "deviceMake": profile.device_make,
                "deviceModel": profile.device_model,
                "osName": profile.os_name,
                "osVersion": profile.os_version,
                "hl": "en",
                "gl": "US"
            });
            if let (Some(sdk), Some(obj)) = (profile.android_sdk_version, client_obj.as_object_mut())
            {
                obj.insert("androidSdkVersion".to_owned(), json!(sdk));
            }
            let body = json!({
                "context": { "client": client_obj },
                "videoId": video_id,
                "contentCheckOk": true,
                "racyCheckOk": true
            });

            let resp_res = self
                .http
                .post(INNERTUBE_PLAYER)
                .timeout(PLAYER_TIMEOUT)
                .header(USER_AGENT, profile.user_agent)
                .header("X-YouTube-Client-Name", profile.client_id_header)
                .header("X-YouTube-Client-Version", profile.client_version)
                .json(&body)
                .send()
                .await;

            match resp_res {
                Ok(resp) => match resp.error_for_status() {
                    Ok(ok_resp) => match ok_resp.json::<Value>().await {
                        Ok(json_val) => {
                            let now = now_unix_secs();
                            if let Some(resolved) =
                                parse_player_response(&json_val, video_id, profile.user_agent, now)
                            {
                                return Ok(resolved);
                            }
                            last_err = Some(anyhow!(
                                "InnerTube player ({}) returned no direct M4A stream",
                                profile.name
                            ));
                        }
                        Err(e) => last_err = Some(anyhow!(e)),
                    },
                    Err(e) => last_err = Some(anyhow!(e)),
                },
                Err(e) => last_err = Some(anyhow!(e)),
            }
        }

        Err(last_err.unwrap_or_else(|| anyhow!("InnerTube player failed")))
    }

    pub async fn playlist(&self, playlist_id: &str) -> Result<(String, Vec<Track>)> {
        let browse_id = if playlist_id.starts_with("VL") {
            playlist_id.to_owned()
        } else {
            format!("VL{playlist_id}")
        };
        let body = json!({
            "context": Self::client_context(),
            "browseId": browse_id
        });
        let resp: Value = self
            .http
            .post(INNERTUBE_BROWSE)
            .timeout(BROWSE_TIMEOUT)
            .json(&body)
            .send()
            .await
            .context("InnerTube browse request failed")?
            .error_for_status()?
            .json()
            .await
            .context("InnerTube browse JSON decode failed")?;

        Ok(parse_playlist_response(&resp, PLAYLIST_TRACK_LIMIT))
    }
}

pub(crate) fn parse_player_response(
    resp: &Value,
    fallback_video_id: &str,
    user_agent: &str,
    now_unix: u64,
) -> Option<ResolvedStream> {
    let status = resp
        .get("playabilityStatus")
        .and_then(|s| s.get("status"))
        .and_then(Value::as_str)?;
    if status != "OK" {
        return None;
    }

    let formats = resp
        .get("streamingData")
        .and_then(|sd| sd.get("adaptiveFormats"))
        .and_then(Value::as_array)?;

    let best = formats
        .iter()
        .filter_map(|fmt| {
            let url = fmt.get("url").and_then(Value::as_str)?.trim();
            if url.is_empty() {
                return None;
            }
            let mime = fmt.get("mimeType").and_then(Value::as_str)?;
            if !mime.contains("audio/mp4") || !mime.contains("mp4a") {
                return None;
            }
            let channels = fmt
                .get("audioChannels")
                .and_then(parse_json_u64)
                .unwrap_or(2);
            if channels > 2 {
                return None;
            }
            let is_default = fmt
                .get("audioTrack")
                .and_then(|at| at.get("audioIsDefault"))
                .and_then(Value::as_bool)
                .unwrap_or(true);
            let itag = fmt.get("itag").and_then(parse_json_u64).unwrap_or(0);
            let bitrate = fmt
                .get("averageBitrate")
                .or_else(|| fmt.get("bitrate"))
                .and_then(parse_json_u64)
                .unwrap_or(0);
            let content_length = fmt.get("contentLength").and_then(parse_json_u64);
            let approx_ms = fmt.get("approxDurationMs").and_then(parse_json_u64);
            Some((
                (is_default, itag == 140, bitrate),
                url.to_owned(),
                content_length,
                approx_ms,
            ))
        })
        .max_by_key(|(rank, _, _, _)| *rank)?;

    let (_, url, content_length, approx_ms) = best;
    let details = resp.get("videoDetails");
    let id = details
        .and_then(|d| d.get("videoId"))
        .and_then(Value::as_str)
        .unwrap_or(fallback_video_id)
        .to_owned();
    let title = details
        .and_then(|d| d.get("title"))
        .and_then(Value::as_str)
        .unwrap_or("Unknown title")
        .to_owned();
    let channel = details
        .and_then(|d| d.get("author"))
        .and_then(Value::as_str)
        .unwrap_or("Unknown")
        .to_owned();
    let duration_secs = details
        .and_then(|d| d.get("lengthSeconds"))
        .and_then(parse_json_u64)
        .or_else(|| approx_ms.map(|ms| ms / 1000));
    let thumbnail_url = details
        .and_then(|d| d.get("thumbnail"))
        .and_then(|t| t.get("thumbnails"))
        .and_then(Value::as_array)
        .and_then(|arr| arr.first())
        .and_then(|t| t.get("url"))
        .and_then(Value::as_str)
        .map(str::to_owned);

    let expires_at_unix = parse_expire_unix(&url, now_unix);
    Some(ResolvedStream {
        track: Track {
            id,
            title,
            channel,
            duration_secs,
            thumbnail_url,
        },
        url,
        content_length,
        user_agent: Some(user_agent.to_owned()),
        expires_at_unix,
    })
}

pub(crate) fn parse_playlist_response(resp: &Value, limit: usize) -> (String, Vec<Track>) {
    let title = resp
        .get("header")
        .and_then(|h| h.get("playlistHeaderRenderer"))
        .and_then(|r| r.get("title"))
        .and_then(read_text)
        .or_else(|| {
            resp.get("metadata")
                .and_then(|m| m.get("playlistMetadataRenderer"))
                .and_then(|r| r.get("title"))
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
        .or_else(|| {
            resp.get("header")
                .and_then(|h| h.get("pageHeaderRenderer"))
                .and_then(|r| r.get("pageTitle"))
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "YouTube Playlist".to_owned());

    let mut tracks = extract_tracks(resp, "playlistVideoRenderer", limit);
    if tracks.is_empty() {
        tracks = extract_tracks(resp, "playlistPanelVideoRenderer", limit);
    }
    (title, tracks)
}

fn parse_json_u64(v: &Value) -> Option<u64> {
    v.as_u64()
        .or_else(|| v.as_str().and_then(|s| s.trim().parse::<u64>().ok()))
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
    if v.get("isPlayable").and_then(Value::as_bool) == Some(false) {
        return None;
    }
    let id = v.get("videoId")?.as_str()?.to_owned();
    if id.len() != 11 {
        return None;
    }
    let title = read_text(v.get("title")?)?;
    if title == "[Deleted video]" || title == "[Private video]" {
        return None;
    }
    let channel = v
        .get("ownerText")
        .or_else(|| v.get("longBylineText"))
        .or_else(|| v.get("shortBylineText"))
        .and_then(read_text)
        .unwrap_or_else(|| "Unknown".to_owned());

    let duration_secs = v
        .get("lengthText")
        .and_then(read_text)
        .and_then(|s| parse_duration_text(&s))
        .or_else(|| v.get("lengthSeconds").and_then(parse_json_u64));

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

    #[test]
    fn parses_player_response_and_rejects_unplayable_or_ciphered() {
        let sample = json!({
            "playabilityStatus": { "status": "OK" },
            "videoDetails": {
                "videoId": "dQw4w9WgXcQ",
                "title": "Never Gonna Give You Up",
                "author": "Rick Astley",
                "lengthSeconds": "213",
                "thumbnail": { "thumbnails": [{ "url": "https://i.ytimg.com/vi/dQw4w9WgXcQ/default.jpg" }] }
            },
            "streamingData": {
                "adaptiveFormats": [
                    {
                        "itag": 251,
                        "mimeType": "audio/webm; codecs=\"opus\"",
                        "bitrate": 160000,
                        "url": "https://rr1.googlevideo.com/opus?expire=2000000000"
                    },
                    {
                        "itag": 140,
                        "mimeType": "audio/mp4; codecs=\"mp4a.40.2\"",
                        "bitrate": 129000,
                        "signatureCipher": "s=abc&url=https://ciphered"
                    },
                    {
                        "itag": 140,
                        "mimeType": "audio/mp4; codecs=\"mp4a.40.2\"",
                        "bitrate": 128000,
                        "contentLength": "3456789",
                        "url": "https://rr1.googlevideo.com/m4a140?expire=2000000000"
                    }
                ]
            }
        });

        let resolved =
            parse_player_response(&sample, "dQw4w9WgXcQ", "TestUA/1.0", 1000).unwrap();
        assert_eq!(resolved.track.id, "dQw4w9WgXcQ");
        assert_eq!(resolved.track.duration_secs, Some(213));
        assert_eq!(resolved.content_length, Some(3_456_789));
        assert_eq!(resolved.user_agent.as_deref(), Some("TestUA/1.0"));
        assert_eq!(
            resolved.url,
            "https://rr1.googlevideo.com/m4a140?expire=2000000000"
        );
        assert_eq!(resolved.expires_at_unix, 2_000_000_000);

        let unplayable = json!({
            "playabilityStatus": { "status": "LOGIN_REQUIRED" },
            "streamingData": sample["streamingData"]
        });
        assert!(parse_player_response(&unplayable, "dQw4w9WgXcQ", "TestUA/1.0", 1000).is_none());
    }

    #[test]
    fn parses_playlist_browse_response_and_skips_unavailable() {
        let sample = json!({
            "metadata": {
                "playlistMetadataRenderer": { "title": "Focus Mix" }
            },
            "contents": {
                "twoColumnBrowseResultsRenderer": {
                    "tabs": [{
                        "tabRenderer": {
                            "content": {
                                "sectionListRenderer": {
                                    "contents": [{
                                        "playlistVideoListRenderer": {
                                            "contents": [
                                                {
                                                    "playlistVideoRenderer": {
                                                        "videoId": "aaaaaaaaaaa",
                                                        "title": { "runs": [{ "text": "Track One" }] },
                                                        "shortBylineText": { "runs": [{ "text": "Artist A" }] },
                                                        "lengthSeconds": "185",
                                                        "isPlayable": true
                                                    }
                                                },
                                                {
                                                    "playlistVideoRenderer": {
                                                        "videoId": "bbbbbbbbbbb",
                                                        "title": { "simpleText": "[Private video]" },
                                                        "isPlayable": false
                                                    }
                                                }
                                            ]
                                        }
                                    }]
                                }
                            }
                        }
                    }]
                }
            }
        });

        let (title, tracks) = parse_playlist_response(&sample, 100);
        assert_eq!(title, "Focus Mix");
        assert_eq!(tracks.len(), 1);
        assert_eq!(tracks[0].id, "aaaaaaaaaaa");
        assert_eq!(tracks[0].channel, "Artist A");
        assert_eq!(tracks[0].duration_secs, Some(185));
    }
}
