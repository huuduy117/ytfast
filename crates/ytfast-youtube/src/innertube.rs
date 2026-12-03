use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow};
use reqwest::Client;
use reqwest::header::USER_AGENT;
use serde_json::{Value, json};
use tracing::debug;
use ytfast_core::Track;

use crate::cache::{ResolvedStream, now_unix_secs, parse_expire_unix};

const INNERTUBE_SEARCH: &str = "https://www.youtube.com/youtubei/v1/search?prettyPrint=false";
const INNERTUBE_NEXT: &str = "https://www.youtube.com/youtubei/v1/next?prettyPrint=false";
const INNERTUBE_PLAYER: &str = "https://www.youtube.com/youtubei/v1/player?prettyPrint=false";
const INNERTUBE_BROWSE: &str = "https://www.youtube.com/youtubei/v1/browse?prettyPrint=false";
const YT_SW_JS_DATA: &str = "https://www.youtube.com/sw.js_data";
const INNERTUBE_VISITOR_ID: &str =
    "https://www.youtube.com/youtubei/v1/visitor_id?prettyPrint=false";

const PLAYER_TIMEOUT: Duration = Duration::from_secs(6);
const BROWSE_TIMEOUT: Duration = Duration::from_secs(8);
const API_TIMEOUT: Duration = Duration::from_secs(8);
const VISITOR_TIMEOUT: Duration = Duration::from_secs(4);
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
}

const PLAYER_PROFILES: [PlayerProfile; 1] = [PlayerProfile {
    name: "VISIONOS",
    client_name: "VISIONOS",
    client_version: "1.02",
    client_id_header: "101",
    user_agent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 15_7_3) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Safari/605.1.15",
    device_make: "Apple",
    device_model: "RealityDevice17,1",
    os_name: "visionOS",
    os_version: "26.5.23O471",
}];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RadioMixBatch {
    pub tracks: Vec<Track>,
    pub continuation: Option<String>,
    pub from_radio_mix: bool,
}

#[derive(Clone)]
pub struct InnerTubeClient {
    http: Client,
    visitor_data: Arc<RwLock<Option<String>>>,
}

impl InnerTubeClient {
    pub fn new(http: Client) -> Self {
        Self {
            http,
            visitor_data: Arc::new(RwLock::new(None)),
        }
    }

    fn cached_visitor_data(&self) -> Option<String> {
        self.visitor_data.read().ok().and_then(|g| g.clone())
    }

    fn store_visitor_data(&self, vd: String) {
        if let Ok(mut guard) = self.visitor_data.write()
            && guard.is_none()
        {
            *guard = Some(vd);
        }
    }

    fn record_visitor_data(&self, resp: &Value) {
        if let Some(vd) = resp
            .get("responseContext")
            .and_then(|rc| rc.get("visitorData"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            self.store_visitor_data(vd.to_owned());
        }
    }

    pub async fn ensure_visitor_data(&self) -> Option<String> {
        if let Some(existing) = self.cached_visitor_data() {
            return Some(existing);
        }

        let t0 = Instant::now();
        let body = json!({ "context": Self::client_context() });
        if let Ok(resp) = self
            .http
            .post(INNERTUBE_VISITOR_ID)
            .timeout(VISITOR_TIMEOUT)
            .json(&body)
            .send()
            .await
            && resp.status().is_success()
            && let Ok(json_val) = resp.json::<Value>().await
            && let Some(vd) = json_val
                .get("responseContext")
                .and_then(|rc| rc.get("visitorData"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
        {
            debug!(
                elapsed_ms = t0.elapsed().as_millis() as u64,
                source = "visitor_id",
                "timing: visitorData initialized"
            );
            let vd = vd.to_owned();
            self.store_visitor_data(vd.clone());
            return Some(vd);
        }

        if let Ok(resp) = self
            .http
            .get(YT_SW_JS_DATA)
            .timeout(VISITOR_TIMEOUT)
            .send()
            .await
            && resp.status().is_success()
            && let Ok(text) = resp.text().await
            && let Some(vd) = parse_sw_js_visitor_data(&text)
        {
            debug!(
                elapsed_ms = t0.elapsed().as_millis() as u64,
                source = "sw.js_data",
                "timing: visitorData initialized"
            );
            self.store_visitor_data(vd.clone());
            return Some(vd);
        }

        debug!(
            elapsed_ms = t0.elapsed().as_millis() as u64,
            "timing: visitorData bootstrap unavailable"
        );
        None
    }

    fn client_context() -> Value {
        Self::client_context_with_visitor(None)
    }

    fn client_context_with_visitor(visitor_data: Option<&str>) -> Value {
        let mut client = json!({
            "clientName": "WEB",
            "clientVersion": "2.20251101.00.00",
            "hl": "en",
            "gl": "US"
        });
        if let (Some(vd), Some(obj)) = (visitor_data, client.as_object_mut()) {
            obj.insert("visitorData".to_owned(), json!(vd));
        }
        json!({ "client": client })
    }

    async fn post_next(&self, mut payload: Value) -> Result<Value> {
        let visitor_data = self.cached_visitor_data();
        if let Some(obj) = payload.as_object_mut() {
            obj.insert(
                "context".to_owned(),
                Self::client_context_with_visitor(visitor_data.as_deref()),
            );
        }
        let mut req = self.http.post(INNERTUBE_NEXT).timeout(API_TIMEOUT);
        if let Some(vd) = &visitor_data {
            req = req.header("X-Goog-Visitor-Id", vd);
        }
        let resp: Value = req
            .json(&payload)
            .send()
            .await
            .context("InnerTube next request failed")?
            .error_for_status()?
            .json()
            .await
            .context("InnerTube next JSON decode failed")?;

        self.record_visitor_data(&resp);
        Ok(resp)
    }

    pub async fn search(&self, query: &str, limit: usize) -> Result<Vec<Track>> {
        let visitor_data = self.cached_visitor_data();
        let body = json!({
            "context": Self::client_context_with_visitor(visitor_data.as_deref()),
            "query": query,
            // Restrict to videos (skip channels/shelves when possible).
            "params": "EgIQAQ%3D%3D"
        });
        let mut req = self.http.post(INNERTUBE_SEARCH).timeout(API_TIMEOUT);
        if let Some(vd) = &visitor_data {
            req = req.header("X-Goog-Visitor-Id", vd);
        }
        let resp: Value = req
            .json(&body)
            .send()
            .await
            .context("InnerTube search request failed")?
            .error_for_status()?
            .json()
            .await
            .context("InnerTube search JSON decode failed")?;

        self.record_visitor_data(&resp);
        Ok(extract_tracks(&resp, "videoRenderer", limit))
    }

    pub async fn radio_mix(
        &self,
        video_id: &str,
        continuation: Option<&str>,
        limit: usize,
    ) -> Result<RadioMixBatch> {
        if let Some(token) = continuation.map(str::trim).filter(|s| !s.is_empty())
            && let Ok(resp) = self.post_next(json!({ "continuation": token })).await
        {
            let batch = parse_radio_mix_response(&resp, Some(video_id), limit);
            if !batch.tracks.is_empty() {
                return Ok(batch);
            }
        }

        let mut watch_next_fallback: Option<RadioMixBatch> = None;

        if let Ok(resp1) = self
            .post_next(json!({
                "videoId": video_id,
                "playlistId": format!("RDAMVM{video_id}")
            }))
            .await
        {
            let batch1 = parse_radio_mix_response(&resp1, Some(video_id), limit);
            if batch1.from_radio_mix && !batch1.tracks.is_empty() {
                return Ok(batch1);
            }
            if !batch1.tracks.is_empty() {
                watch_next_fallback = Some(batch1);
            }
        }

        if let Ok(resp2) = self
            .post_next(json!({
                "videoId": video_id,
                "playlistId": format!("RD{video_id}")
            }))
            .await
        {
            let batch2 = parse_radio_mix_response(&resp2, Some(video_id), limit);
            if batch2.from_radio_mix && !batch2.tracks.is_empty() {
                return Ok(batch2);
            }
            if watch_next_fallback.is_none() && !batch2.tracks.is_empty() {
                watch_next_fallback = Some(batch2);
            }
        }

        if let Some(fallback) = watch_next_fallback {
            return Ok(fallback);
        }

        let resp3 = self.post_next(json!({ "videoId": video_id })).await?;
        Ok(parse_radio_mix_response(&resp3, Some(video_id), limit))
    }

    pub async fn related(&self, video_id: &str, limit: usize) -> Result<Vec<Track>> {
        Ok(self.radio_mix(video_id, None, limit).await?.tracks)
    }

    pub async fn player(&self, video_id: &str) -> Result<ResolvedStream> {
        let visitor_data = self.ensure_visitor_data().await;
        let has_visitor_data = visitor_data.is_some();
        let mut last_err = None;
        for profile in &PLAYER_PROFILES {
            let profile_start = Instant::now();
            let mut client_obj = json!({
                "clientName": profile.client_name,
                "clientVersion": profile.client_version,
                "deviceMake": profile.device_make,
                "deviceModel": profile.device_model,
                "userAgent": profile.user_agent,
                "osName": profile.os_name,
                "osVersion": profile.os_version,
                "hl": "en",
                "gl": "US"
            });
            if let (Some(vd), Some(obj)) = (&visitor_data, client_obj.as_object_mut()) {
                obj.insert("visitorData".to_owned(), json!(vd));
            }
            let body = json!({
                "context": { "client": client_obj },
                "videoId": video_id,
                "contentCheckOk": true,
                "racyCheckOk": true
            });

            let mut req = self
                .http
                .post(INNERTUBE_PLAYER)
                .timeout(PLAYER_TIMEOUT)
                .header(USER_AGENT, profile.user_agent)
                .header("Origin", "https://www.youtube.com")
                .header("X-YouTube-Client-Name", profile.client_id_header)
                .header("X-YouTube-Client-Version", profile.client_version);
            if let Some(vd) = &visitor_data {
                req = req.header("X-Goog-Visitor-Id", vd);
            }
            let resp_res = req.json(&body).send().await;

            match resp_res {
                Ok(resp) => {
                    let http_status = resp.status();
                    if !http_status.is_success() {
                        let elapsed_ms = profile_start.elapsed().as_millis() as u64;
                        debug!(
                            video_id,
                            profile = profile.name,
                            http_status = http_status.as_u16(),
                            has_visitor_data,
                            elapsed_ms,
                            "timing: innertube /player HTTP error"
                        );
                        last_err = Some(anyhow!("HTTP {} from {}", http_status, profile.name));
                        continue;
                    }
                    match resp.json::<Value>().await {
                        Ok(json_val) => {
                            let now = now_unix_secs();
                            let elapsed_ms = profile_start.elapsed().as_millis() as u64;
                            if let Some(resolved) =
                                parse_player_response(&json_val, video_id, profile.user_agent, now)
                            {
                                debug!(
                                    video_id,
                                    profile = profile.name,
                                    has_visitor_data,
                                    elapsed_ms,
                                    "timing: innertube /player succeeded"
                                );
                                return Ok(resolved);
                            }
                            let miss_reason = diagnose_player_miss(&json_val);
                            debug!(
                                video_id,
                                profile = profile.name,
                                has_visitor_data,
                                elapsed_ms,
                                reason = %miss_reason,
                                "timing: innertube /player rejected response"
                            );
                            last_err = Some(anyhow!(
                                "InnerTube player ({}): {miss_reason}",
                                profile.name
                            ));
                        }
                        Err(e) => {
                            let elapsed_ms = profile_start.elapsed().as_millis() as u64;
                            debug!(
                                video_id,
                                profile = profile.name,
                                has_visitor_data,
                                elapsed_ms,
                                err = %e,
                                "timing: innertube /player JSON decode failed"
                            );
                            last_err = Some(anyhow!(e));
                        }
                    }
                }
                Err(e) => {
                    let elapsed_ms = profile_start.elapsed().as_millis() as u64;
                    debug!(
                        video_id,
                        profile = profile.name,
                        has_visitor_data,
                        elapsed_ms,
                        timeout = e.is_timeout(),
                        err = %e,
                        "timing: innertube /player request failed"
                    );
                    last_err = Some(anyhow!(e));
                }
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
        let visitor_data = self.cached_visitor_data();
        let body = json!({
            "context": Self::client_context_with_visitor(visitor_data.as_deref()),
            "browseId": browse_id
        });
        let mut req = self.http.post(INNERTUBE_BROWSE).timeout(BROWSE_TIMEOUT);
        if let Some(vd) = &visitor_data {
            req = req.header("X-Goog-Visitor-Id", vd);
        }
        let resp: Value = req
            .json(&body)
            .send()
            .await
            .context("InnerTube browse request failed")?
            .error_for_status()?
            .json()
            .await
            .context("InnerTube browse JSON decode failed")?;

        self.record_visitor_data(&resp);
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

pub(crate) fn parse_sw_js_visitor_data(raw: &str) -> Option<String> {
    let trimmed = raw.trim_start();
    let json_str = trimmed.strip_prefix(")]}'").unwrap_or(trimmed).trim_start();
    let val: Value = serde_json::from_str(json_str).ok()?;

    if let Some(direct) = val
        .get(0)
        .and_then(|v| v.get(2))
        .and_then(|v| v.get(0))
        .and_then(|v| v.get(0))
        .and_then(|v| v.get(13))
        .and_then(Value::as_str)
        && looks_like_visitor_data(direct)
    {
        return Some(direct.to_owned());
    }

    find_visitor_data_recursive(&val)
}

fn looks_like_visitor_data(s: &str) -> bool {
    s.len() >= 16
        && (s.starts_with("Cgt") || s.starts_with("Cg"))
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'=')
}

fn find_visitor_data_recursive(root: &Value) -> Option<String> {
    let mut stack = vec![root];
    while let Some(node) = stack.pop() {
        match node {
            Value::String(s) if looks_like_visitor_data(s) => return Some(s.clone()),
            Value::Array(arr) => {
                for item in arr.iter().rev() {
                    stack.push(item);
                }
            }
            Value::Object(map) => {
                for item in map.values().rev() {
                    stack.push(item);
                }
            }
            _ => {}
        }
    }
    None
}

fn diagnose_player_miss(resp: &Value) -> String {
    let playability = resp.get("playabilityStatus");
    let status = playability
        .and_then(|s| s.get("status"))
        .and_then(Value::as_str)
        .unwrap_or("<missing>");
    if status != "OK" {
        let reason = playability
            .and_then(|s| s.get("reason"))
            .and_then(Value::as_str)
            .unwrap_or("none");
        return format!("playabilityStatus={status} ({reason})");
    }

    let Some(formats) = resp
        .get("streamingData")
        .and_then(|sd| sd.get("adaptiveFormats"))
        .and_then(Value::as_array)
    else {
        return "missing streamingData.adaptiveFormats".to_owned();
    };

    let mut audio_total = 0usize;
    let mut mp4a_direct = 0usize;
    let mut mp4a_cipher = 0usize;
    let mut other_audio_direct = 0usize;
    for fmt in formats {
        let mime = fmt.get("mimeType").and_then(Value::as_str).unwrap_or("");
        if !mime.starts_with("audio/") {
            continue;
        }
        audio_total += 1;
        let has_url = fmt
            .get("url")
            .and_then(Value::as_str)
            .is_some_and(|u| !u.trim().is_empty());
        let has_cipher = fmt.get("signatureCipher").is_some() || fmt.get("cipher").is_some();
        let is_mp4a = mime.contains("audio/mp4") && mime.contains("mp4a");
        if is_mp4a {
            if has_url {
                mp4a_direct += 1;
            } else if has_cipher {
                mp4a_cipher += 1;
            }
        } else if has_url {
            other_audio_direct += 1;
        }
    }

    format!(
        "no usable direct mp4a (audio_total={audio_total}, mp4a_direct={mp4a_direct}, mp4a_cipher={mp4a_cipher}, other_audio_direct={other_audio_direct})"
    )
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

pub(crate) fn parse_radio_mix_response(
    resp: &Value,
    exclude_video_id: Option<&str>,
    limit: usize,
) -> RadioMixBatch {
    let fetch_limit = limit.saturating_add(1);
    let mut tracks = extract_tracks(resp, "playlistPanelVideoRenderer", fetch_limit);
    if let Some(excluded) = exclude_video_id {
        tracks.retain(|t| t.id != excluded);
    }
    tracks.truncate(limit);
    if !tracks.is_empty() {
        return RadioMixBatch {
            tracks,
            continuation: extract_radio_continuation(resp),
            from_radio_mix: true,
        };
    }

    let mut fallback = extract_tracks(resp, "compactVideoRenderer", fetch_limit);
    if let Some(excluded) = exclude_video_id {
        fallback.retain(|t| t.id != excluded);
    }
    fallback.truncate(limit);
    RadioMixBatch {
        tracks: fallback,
        continuation: None,
        from_radio_mix: false,
    }
}

fn extract_radio_continuation(root: &Value) -> Option<String> {
    let mut stack = vec![root];
    while let Some(node) = stack.pop() {
        match node {
            Value::Object(map) => {
                if let Some(panel) = map
                    .get("playlistPanelRenderer")
                    .or_else(|| map.get("playlistPanelContinuation"))
                    && let Some(token) = continuation_from_panel(panel)
                {
                    return Some(token);
                }
                for val in map.values().rev() {
                    stack.push(val);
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

    let endpoints = root
        .get("onResponseReceivedEndpoints")
        .and_then(Value::as_array)?;
    for ep in endpoints {
        let Some(action) = ep.get("appendContinuationItemsAction") else {
            continue;
        };
        let is_comments = action
            .get("targetId")
            .and_then(Value::as_str)
            .is_some_and(|id| id.to_ascii_lowercase().contains("comment"));
        if is_comments {
            continue;
        }
        if let Some(items) = action.get("continuationItems").and_then(Value::as_array) {
            for item in items {
                if let Some(token) = continuation_from_item_renderer(item) {
                    return Some(token);
                }
            }
        }
    }
    None
}

fn continuation_from_panel(panel: &Value) -> Option<String> {
    if let Some(continuations) = panel.get("continuations").and_then(Value::as_array) {
        for entry in continuations {
            let token = entry
                .get("nextRadioContinuationData")
                .or_else(|| entry.get("nextContinuationData"))
                .or_else(|| entry.get("reloadContinuationData"))
                .and_then(|d| d.get("continuation"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty());
            if let Some(token) = token {
                return Some(token.to_owned());
            }
        }
    }
    if let Some(contents) = panel.get("contents").and_then(Value::as_array) {
        for item in contents {
            if let Some(token) = continuation_from_item_renderer(item) {
                return Some(token);
            }
        }
    }
    None
}

fn continuation_from_item_renderer(item: &Value) -> Option<String> {
    item.get("continuationItemRenderer")
        .and_then(|c| c.get("continuationEndpoint"))
        .and_then(|e| e.get("continuationCommand"))
        .and_then(|cmd| cmd.get("token"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

fn parse_renderer(v: &Value) -> Option<Track> {
    if v.get("isPlayable").and_then(Value::as_bool) == Some(false)
        || v.get("unplayableText").is_some()
    {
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

    #[test]
    fn parses_sw_js_data_visitor_token() {
        let payload = ")]}'\n[[null,null,[[[null,null,null,null,null,null,null,null,null,null,null,null,null,\"CgtlbmN5dF90ZXN0MTIzNCiAgAA%3D%3D\"]]]]]";
        assert!(parse_sw_js_visitor_data(payload).is_none());

        let valid_direct = ")]}'\n[[null,null,[[[null,null,null,null,null,null,null,null,null,null,null,null,null,\"CgtlbmN5dF90ZXN0MTIzNBo\"]]]]]";
        assert_eq!(
            parse_sw_js_visitor_data(valid_direct).as_deref(),
            Some("CgtlbmN5dF90ZXN0MTIzNBo")
        );

        let fallback = ")]}'\n[[\"other\", {\"nested\": \"CgtGYWxsYmFja1Zpc2l0b3Ix\"}]]";
        assert_eq!(
            parse_sw_js_visitor_data(fallback).as_deref(),
            Some("CgtGYWxsYmFja1Zpc2l0b3Ix")
        );
    }

    #[test]
    fn parses_radio_mix_playlist_panel_and_continuation() {
        let sample = json!({
            "contents": {
                "twoColumnWatchNextResults": {
                    "results": {
                        "results": {
                            "contents": [{
                                "itemSectionRenderer": {
                                    "contents": [{
                                        "continuationItemRenderer": {
                                            "continuationEndpoint": {
                                                "continuationCommand": { "token": "COMMENT_TOKEN_IGNORE" }
                                            }
                                        }
                                    }]
                                }
                            }]
                        }
                    },
                    "playlist": {
                        "playlist": {
                            "title": "My Mix",
                            "contents": [
                                {
                                    "playlistPanelVideoRenderer": {
                                        "videoId": "seed1111111",
                                        "title": { "simpleText": "Seed Track" },
                                        "shortBylineText": { "runs": [{ "text": "Artist Seed" }] },
                                        "lengthText": { "simpleText": "3:20" }
                                    }
                                },
                                {
                                    "playlistPanelVideoRenderer": {
                                        "videoId": "mix22222222",
                                        "title": { "runs": [{ "text": "Next Mix Song" }] },
                                        "longBylineText": { "runs": [{ "text": "Artist Two" }] },
                                        "lengthText": { "simpleText": "4:05" }
                                    }
                                },
                                {
                                    "playlistPanelVideoRenderer": {
                                        "videoId": "unplay33333",
                                        "title": { "simpleText": "Blocked" },
                                        "unplayableText": { "simpleText": "Unavailable" }
                                    }
                                }
                            ],
                            "continuations": [{
                                "nextRadioContinuationData": {
                                    "continuation": "RADIO_CONT_TOKEN_1"
                                }
                            }]
                        }
                    }
                }
            }
        });
        // Wrap in playlistPanelRenderer key like real InnerTube /next payload
        let wrapped = json!({
            "contents": {
                "twoColumnWatchNextResults": {
                    "results": sample["contents"]["twoColumnWatchNextResults"]["results"],
                    "playlist": {
                        "playlistPanelRenderer": sample["contents"]["twoColumnWatchNextResults"]["playlist"]["playlist"]
                    }
                }
            }
        });

        let batch = parse_radio_mix_response(&wrapped, Some("seed1111111"), 25);
        assert!(batch.from_radio_mix);
        assert_eq!(batch.continuation.as_deref(), Some("RADIO_CONT_TOKEN_1"));
        assert_eq!(batch.tracks.len(), 1);
        assert_eq!(batch.tracks[0].id, "mix22222222");
        assert_eq!(batch.tracks[0].channel, "Artist Two");
        assert_eq!(batch.tracks[0].duration_secs, Some(245));
    }

    #[test]
    fn parses_radio_mix_continuation_append_items() {
        let sample = json!({
            "onResponseReceivedEndpoints": [
                {
                    "appendContinuationItemsAction": {
                        "targetId": "comments-section",
                        "continuationItems": [{
                            "continuationItemRenderer": {
                                "continuationEndpoint": {
                                    "continuationCommand": { "token": "COMMENT_TOKEN" }
                                }
                            }
                        }]
                    }
                },
                {
                    "appendContinuationItemsAction": {
                        "targetId": "playlist-panel-items",
                        "continuationItems": [
                            {
                                "playlistPanelVideoRenderer": {
                                    "videoId": "cont4444444",
                                    "title": { "simpleText": "Continued Track" },
                                    "shortBylineText": { "runs": [{ "text": "Artist Cont" }] },
                                    "lengthText": { "simpleText": "2:50" }
                                }
                            },
                            {
                                "continuationItemRenderer": {
                                    "continuationEndpoint": {
                                        "continuationCommand": { "token": "RADIO_CONT_TOKEN_2" }
                                    }
                                }
                            }
                        ]
                    }
                }
            ]
        });

        let batch = parse_radio_mix_response(&sample, Some("seed1111111"), 25);
        assert!(batch.from_radio_mix);
        assert_eq!(batch.continuation.as_deref(), Some("RADIO_CONT_TOKEN_2"));
        assert_eq!(batch.tracks.len(), 1);
        assert_eq!(batch.tracks[0].id, "cont4444444");
    }

    #[test]
    fn falls_back_to_watch_next_compact_video_renderer() {
        let sample = json!({
            "contents": {
                "twoColumnWatchNextResults": {
                    "secondaryResults": {
                        "secondaryResults": {
                            "results": [
                                {
                                    "compactVideoRenderer": {
                                        "videoId": "seed1111111",
                                        "title": { "simpleText": "Seed Podcast" },
                                        "longBylineText": { "runs": [{ "text": "Podcaster" }] },
                                        "lengthText": { "simpleText": "45:00" }
                                    }
                                },
                                {
                                    "compactVideoRenderer": {
                                        "videoId": "rec55555555",
                                        "title": { "simpleText": "Related Talk" },
                                        "shortBylineText": { "runs": [{ "text": "Speaker B" }] },
                                        "lengthText": { "simpleText": "12:10" }
                                    }
                                }
                            ]
                        }
                    }
                }
            }
        });

        let batch = parse_radio_mix_response(&sample, Some("seed1111111"), 25);
        assert!(!batch.from_radio_mix);
        assert_eq!(batch.continuation, None);
        assert_eq!(batch.tracks.len(), 1);
        assert_eq!(batch.tracks[0].id, "rec55555555");
        assert_eq!(batch.tracks[0].channel, "Speaker B");
        assert_eq!(batch.tracks[0].duration_secs, Some(730));
    }

    #[test]
    fn persists_single_session_visitor_data() {
        let client = InnerTubeClient::new(Client::new());
        assert!(client.cached_visitor_data().is_none());

        client.record_visitor_data(&json!({
            "responseContext": { "visitorData": "CgtFIRST_SESSION_TOKEN" }
        }));
        client.record_visitor_data(&json!({
            "responseContext": { "visitorData": "CgtSECOND_SHOULD_NOT_OVERWRITE" }
        }));

        assert_eq!(
            client.cached_visitor_data().as_deref(),
            Some("CgtFIRST_SESSION_TOKEN")
        );
        let ctx = InnerTubeClient::client_context_with_visitor(
            client.cached_visitor_data().as_deref(),
        );
        assert_eq!(ctx["client"]["visitorData"], "CgtFIRST_SESSION_TOKEN");
    }
}
