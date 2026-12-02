use std::io::{self, Read, Seek, SeekFrom};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Instant;

use reqwest::blocking::Client;
use reqwest::header::{CONTENT_RANGE, RANGE, USER_AGENT};
use symphonia::core::io::MediaSource;
use tracing::debug;

/// Fetch audio in 256 KiB HTTP Range chunks so playback stays under ~512 KiB RAM.
const CHUNK_SIZE: usize = 256 * 1024;
const MAX_RETRIES: usize = 2;

/// Bounded-RAM seekable HTTP Range reader for `symphonia`.
pub struct HttpRangeSource {
    client: Client,
    url: String,
    user_agent: Option<String>,
    pos: u64,
    total_len: Option<u64>,
    chunk_start: u64,
    chunk: Vec<u8>,
    cancel: Arc<AtomicBool>,
    forbidden: Arc<AtomicBool>,
    range_requests: Arc<AtomicUsize>,
    seekable_enabled: Arc<AtomicBool>,
}

impl HttpRangeSource {
    #[allow(clippy::too_many_arguments)]
    pub fn open(
        client: Client,
        url: String,
        known_len: Option<u64>,
        user_agent: Option<String>,
        cancel: Arc<AtomicBool>,
        forbidden: Arc<AtomicBool>,
        range_requests: Arc<AtomicUsize>,
        seekable_enabled: Arc<AtomicBool>,
    ) -> io::Result<Self> {
        let mut src = Self {
            client,
            url,
            user_agent,
            pos: 0,
            total_len: known_len,
            chunk_start: 0,
            chunk: Vec::new(),
            cancel,
            forbidden,
            range_requests,
            seekable_enabled,
        };
        // Prime the first chunk so total_len is known before symphonia probes the container.
        let t0 = Instant::now();
        match src.fetch_chunk(0) {
            Ok(()) => {
                debug!(
                    first_chunk_ms = t0.elapsed().as_millis() as u64,
                    bytes = src.chunk.len(),
                    total_len = ?src.total_len,
                    has_custom_ua = src.user_agent.is_some(),
                    "timing: googlevideo first range chunk"
                );
                Ok(src)
            }
            Err(e) => {
                let first_chunk_ms = t0.elapsed().as_millis() as u64;
                if src.forbidden.load(Ordering::Relaxed) {
                    debug!(
                        first_chunk_ms,
                        status = 403,
                        has_custom_ua = src.user_agent.is_some(),
                        "timing: googlevideo byte-0 403 (StreamExpired)"
                    );
                } else {
                    debug!(
                        first_chunk_ms,
                        err = %e,
                        "timing: googlevideo first range chunk failed"
                    );
                }
                Err(e)
            }
        }
    }

    fn fetch_chunk(&mut self, offset: u64) -> io::Result<()> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "playback cancelled"));
        }
        if let Some(len) = self.total_len {
            if offset >= len {
                self.chunk_start = offset;
                self.chunk.clear();
                return Ok(());
            }
        }

        let end = match self.total_len {
            Some(len) => (offset + CHUNK_SIZE as u64 - 1).min(len.saturating_sub(1)),
            None => offset + CHUNK_SIZE as u64 - 1,
        };
        let range_header = format!("bytes={offset}-{end}");

        let mut last_err = None;
        for _ in 0..=MAX_RETRIES {
            if self.cancel.load(Ordering::Relaxed) {
                return Err(io::Error::new(io::ErrorKind::Interrupted, "playback cancelled"));
            }
            let mut req = self.client.get(&self.url).header(RANGE, &range_header);
            if let Some(ua) = &self.user_agent {
                req = req.header(USER_AGENT, ua);
            }
            self.range_requests.fetch_add(1, Ordering::Relaxed);
            match req.send() {
                Ok(resp) => {
                    let status = resp.status();
                    if status.as_u16() == 403 {
                        self.forbidden.store(true, Ordering::Relaxed);
                        return Err(io::Error::new(
                            io::ErrorKind::PermissionDenied,
                            "YouTube stream URL returned 403 (expired)",
                        ));
                    }
                    if status.as_u16() == 416 {
                        self.chunk_start = offset;
                        self.chunk.clear();
                        return Ok(());
                    }
                    if !status.is_success() {
                        last_err = Some(io::Error::other(format!("HTTP {status}")));
                        continue;
                    }

                    if self.total_len.is_none() {
                        if let Some(cr) = resp
                            .headers()
                            .get(CONTENT_RANGE)
                            .and_then(|v| v.to_str().ok())
                        {
                            self.total_len = parse_content_range_total(cr);
                        } else if let Some(cl) = resp.content_length() {
                            if offset == 0 {
                                self.total_len = Some(cl);
                            }
                        }
                    }

                    match resp.bytes() {
                        Ok(bytes) => {
                            self.chunk_start = offset;
                            self.chunk.clear();
                            self.chunk.extend_from_slice(&bytes);
                            return Ok(());
                        }
                        Err(e) => last_err = Some(io::Error::other(e)),
                    }
                }
                Err(e) => last_err = Some(io::Error::other(e)),
            }
        }

        Err(last_err.unwrap_or_else(|| io::Error::other("HTTP range fetch failed")))
    }
}

fn parse_content_range_total(header: &str) -> Option<u64> {
    let (_, total) = header.rsplit_once('/')?;
    total.trim().parse::<u64>().ok()
}

impl Read for HttpRangeSource {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        if self.cancel.load(Ordering::Relaxed) {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "playback cancelled"));
        }
        if let Some(len) = self.total_len {
            if self.pos >= len {
                return Ok(0);
            }
        }

        let chunk_end = self.chunk_start + self.chunk.len() as u64;
        if self.pos < self.chunk_start || self.pos >= chunk_end {
            self.fetch_chunk(self.pos)?;
            if self.chunk.is_empty() {
                return Ok(0);
            }
        }

        let local = (self.pos - self.chunk_start) as usize;
        let available = self.chunk.len().saturating_sub(local);
        let n = available.min(buf.len());
        buf[..n].copy_from_slice(&self.chunk[local..local + n]);
        self.pos += n as u64;
        Ok(n)
    }
}

impl Seek for HttpRangeSource {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        let target: i128 = match pos {
            SeekFrom::Start(n) => i128::from(n),
            SeekFrom::Current(delta) => i128::from(self.pos) + i128::from(delta),
            SeekFrom::End(delta) => {
                let len = self.total_len.ok_or_else(|| {
                    io::Error::new(io::ErrorKind::Unsupported, "unknown stream length")
                })?;
                i128::from(len) + i128::from(delta)
            }
        };
        if target < 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "cannot seek before start",
            ));
        }
        self.pos = target as u64;
        Ok(self.pos)
    }
}

impl MediaSource for HttpRangeSource {
    fn is_seekable(&self) -> bool {
        self.seekable_enabled.load(Ordering::Acquire) && self.total_len.is_some()
    }

    fn byte_len(&self) -> Option<u64> {
        self.total_len
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_content_range_header() {
        assert_eq!(parse_content_range_total("bytes 0-262143/4194304"), Some(4_194_304));
        assert_eq!(parse_content_range_total("bytes 0-100/*"), None);
    }

    #[test]
    fn is_seekable_tracks_seekable_enabled_flag() {
        let seekable_enabled = Arc::new(AtomicBool::new(false));
        let src = HttpRangeSource {
            client: Client::new(),
            url: "https://example.com/audio.m4a".into(),
            user_agent: None,
            pos: 0,
            total_len: Some(1_048_576),
            chunk_start: 0,
            chunk: Vec::new(),
            cancel: Arc::new(AtomicBool::new(false)),
            forbidden: Arc::new(AtomicBool::new(false)),
            range_requests: Arc::new(AtomicUsize::new(0)),
            seekable_enabled: seekable_enabled.clone(),
        };
        assert!(!src.is_seekable());
        seekable_enabled.store(true, Ordering::Release);
        assert!(src.is_seekable());
    }
}
