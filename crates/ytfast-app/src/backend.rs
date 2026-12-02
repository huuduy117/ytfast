use std::sync::{Arc, Mutex, mpsc};

use tokio::runtime::Runtime;
use tokio::sync::mpsc as tokio_mpsc;
use tracing::{info, warn};
use ytfast_audio::{AudioCommand, AudioEngine, AudioEvent, SpectrumTap};
use ytfast_core::{Track, YouTubeLink};
use ytfast_youtube::YouTubeService;

pub enum BackendCommand {
    Search(String),
    OpenLink { generation: u64, link: YouTubeLink },
    PlayTrack {
        generation: u64,
        track: Track,
        start_secs: Option<f64>,
        force_refresh: bool,
    },
    Prefetch(String),
    FetchRelated(String),
    Audio(AudioCommand),
}

pub enum BackendEvent {
    SearchResults { query: String, tracks: Vec<Track> },
    PlaylistLoaded { title: String, tracks: Vec<Track> },
    TrackMetadata { generation: u64, track: Track },
    RelatedLoaded { seed_id: String, tracks: Vec<Track> },
    Audio(AudioEvent),
    Error(String),
}

pub struct Backend {
    _runtime: Runtime,
    cmd_tx: tokio_mpsc::UnboundedSender<BackendCommand>,
    event_rx: mpsc::Receiver<BackendEvent>,
    spectrum: Arc<SpectrumTap>,
}

impl Backend {
    pub fn start(ctx: egui::Context) -> anyhow::Result<Self> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .thread_name("ytfast-net")
            .build()?;

        let yt = YouTubeService::new()?;
        let (event_tx, event_rx) = mpsc::channel();
        let (cmd_tx, mut cmd_rx) = tokio_mpsc::unbounded_channel::<BackendCommand>();

        let audio_event_tx = event_tx.clone();
        let audio_ctx = ctx.clone();
        let audio = Arc::new(AudioEngine::spawn(move |ev| {
            let _ = audio_event_tx.send(BackendEvent::Audio(ev));
            audio_ctx.request_repaint();
        }));
        let spectrum = audio.spectrum();

        let latest_play_gen = Arc::new(Mutex::new(0u64));

        runtime.spawn(async move {
            while let Some(cmd) = cmd_rx.recv().await {
                match cmd {
                    BackendCommand::Audio(audio_cmd) => {
                        audio.send(audio_cmd);
                    }
                    BackendCommand::Search(query) => {
                        let yt = yt.clone();
                        let tx = event_tx.clone();
                        let ctx = ctx.clone();
                        tokio::spawn(async move {
                            match yt.search(&query, 20).await {
                                Ok(tracks) => {
                                    let _ = tx.send(BackendEvent::SearchResults { query, tracks });
                                }
                                Err(e) => {
                                    let _ = tx.send(BackendEvent::Error(format!(
                                        "Search failed: {e}"
                                    )));
                                }
                            }
                            ctx.request_repaint();
                        });
                    }
                    BackendCommand::OpenLink { generation, link } => {
                        let yt = yt.clone();
                        let tx = event_tx.clone();
                        let ctx = ctx.clone();
                        let audio = audio.clone();
                        let latest_gen = latest_play_gen.clone();
                        if let Ok(mut g) = latest_gen.lock() {
                            *g = generation;
                        }
                        tokio::spawn(async move {
                            match link {
                                YouTubeLink::Playlist { playlist_id } => {
                                    match yt.fetch_playlist(&playlist_id).await {
                                        Ok((title, tracks)) => {
                                            let _ = tx.send(BackendEvent::PlaylistLoaded {
                                                title,
                                                tracks,
                                            });
                                        }
                                        Err(e) => {
                                            let _ = tx.send(BackendEvent::Error(format!(
                                                "Playlist load failed: {e}"
                                            )));
                                        }
                                    }
                                }
                                YouTubeLink::Video { video_id, .. } => {
                                    match yt.resolve_audio_stream(&video_id).await {
                                        Ok(resolved) => {
                                            let is_current = latest_gen
                                                .lock()
                                                .map(|g| *g == generation)
                                                .unwrap_or(false);
                                            if is_current {
                                                let _ = tx.send(BackendEvent::TrackMetadata {
                                                    generation,
                                                    track: resolved.track.clone(),
                                                });
                                                audio.send(AudioCommand::PlayUrl {
                                                    generation,
                                                    video_id: resolved.track.id,
                                                    url: resolved.url,
                                                    content_length: resolved.content_length,
                                                    start_secs: None,
                                                });
                                            }
                                        }
                                        Err(e) => {
                                            let _ = tx.send(BackendEvent::Error(format!(
                                                "Failed to open video: {e}"
                                            )));
                                        }
                                    }
                                }
                            }
                            ctx.request_repaint();
                        });
                    }
                    BackendCommand::PlayTrack {
                        generation,
                        track,
                        start_secs,
                        force_refresh,
                    } => {
                        let yt = yt.clone();
                        let tx = event_tx.clone();
                        let ctx = ctx.clone();
                        let audio = audio.clone();
                        let latest_gen = latest_play_gen.clone();
                        if let Ok(mut g) = latest_gen.lock() {
                            *g = generation;
                        }
                        tokio::spawn(async move {
                            if force_refresh {
                                yt.invalidate_stream(&track.id);
                            }
                            match yt.resolve_audio_stream(&track.id).await {
                                Ok(resolved) => {
                                    let is_current = latest_gen
                                        .lock()
                                        .map(|g| *g == generation)
                                        .unwrap_or(false);
                                    if is_current {
                                        info!(video_id = %resolved.track.id, "Resolved stream URL");
                                        let _ = tx.send(BackendEvent::TrackMetadata {
                                            generation,
                                            track: resolved.track.clone(),
                                        });
                                        audio.send(AudioCommand::PlayUrl {
                                            generation,
                                            video_id: resolved.track.id,
                                            url: resolved.url,
                                            content_length: resolved.content_length,
                                            start_secs,
                                        });
                                    }
                                }
                                Err(e) => {
                                    let _ = tx.send(BackendEvent::Error(format!(
                                        "Could not play '{}': {e}",
                                        track.title
                                    )));
                                }
                            }
                            ctx.request_repaint();
                        });
                    }
                    BackendCommand::Prefetch(video_id) => {
                        let yt = yt.clone();
                        tokio::spawn(async move {
                            if let Err(e) = yt.resolve_audio_stream(&video_id).await {
                                warn!(%video_id, "Prefetch failed: {e}");
                            }
                        });
                    }
                    BackendCommand::FetchRelated(video_id) => {
                        let yt = yt.clone();
                        let tx = event_tx.clone();
                        let ctx = ctx.clone();
                        tokio::spawn(async move {
                            if let Ok(tracks) = yt.related(&video_id, 12).await {
                                let _ = tx.send(BackendEvent::RelatedLoaded {
                                    seed_id: video_id,
                                    tracks,
                                });
                                ctx.request_repaint();
                            }
                        });
                    }
                }
            }
        });

        Ok(Self {
            _runtime: runtime,
            cmd_tx,
            event_rx,
            spectrum,
        })
    }

    pub fn send(&self, cmd: BackendCommand) {
        let _ = self.cmd_tx.send(cmd);
    }

    pub fn poll_events(&self) -> Vec<BackendEvent> {
        let mut out = Vec::new();
        while let Ok(ev) = self.event_rx.try_recv() {
            out.push(ev);
        }
        out
    }

    pub fn spectrum(&self) -> &SpectrumTap {
        &self.spectrum
    }
}
