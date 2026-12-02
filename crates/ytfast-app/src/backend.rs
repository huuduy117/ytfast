use std::sync::{Arc, Mutex, mpsc};

use tokio::runtime::Runtime;
use tokio::sync::mpsc as tokio_mpsc;
use tracing::{info, warn};
use ytfast_audio::{AudioCommand, AudioEngine, AudioEvent, SpectrumTap};
use ytfast_core::{AppDirs, LibraryDb, LibrarySnapshot, Settings, Track, YouTubeLink};
use ytfast_youtube::{YouTubeService, YtDlpStatus};

use crate::platform::wake_ui;

const HISTORY_LIMIT: usize = 50;

pub enum BackendCommand {
    Search(String),
    OpenLink {
        generation: u64,
        link: YouTubeLink,
    },
    PlayTrack {
        generation: u64,
        track: Track,
        start_secs: Option<f64>,
        force_refresh: bool,
    },
    Prefetch(String),
    FetchRelated(String),
    Audio(AudioCommand),
    SaveSettings(Settings),
    ToggleLike(Track),
    RecordPlay(Track),
    CreatePlaylist {
        name: String,
        source_url: Option<String>,
        tracks: Vec<Track>,
    },
    DeletePlaylist(i64),
    LoadLocalPlaylist(i64),
    AddTrackToPlaylist {
        playlist_id: i64,
        track: Track,
    },
    RemoveTrackFromPlaylist {
        playlist_id: i64,
        index: usize,
    },
    UpdateYtDlp,
}

pub enum BackendEvent {
    SearchResults {
        query: String,
        tracks: Vec<Track>,
    },
    PlaylistLoaded {
        title: String,
        source_url: String,
        tracks: Vec<Track>,
    },
    TrackMetadata {
        generation: u64,
        track: Track,
    },
    RelatedLoaded {
        seed_id: String,
        tracks: Vec<Track>,
    },
    LibraryUpdated(LibrarySnapshot),
    LocalPlaylistTracks {
        playlist_id: i64,
        tracks: Vec<Track>,
    },
    YtDlpStatus(YtDlpStatus),
    Audio(AudioEvent),
    Error(String),
}

pub struct Backend {
    _runtime: Runtime,
    cmd_tx: tokio_mpsc::UnboundedSender<BackendCommand>,
    event_rx: mpsc::Receiver<BackendEvent>,
    spectrum: Arc<SpectrumTap>,
    pub initial_settings: Settings,
    pub initial_library: LibrarySnapshot,
}

impl Backend {
    pub fn start(ctx: egui::Context, main_hwnd: Option<isize>) -> anyhow::Result<Self> {
        let dirs = AppDirs::resolve();
        let initial_settings = Settings::load(&dirs.settings_path());
        let db = LibraryDb::open(&dirs.library_db_path())?;
        let initial_library = db.snapshot(HISTORY_LIMIT).unwrap_or_default();
        let db = Arc::new(Mutex::new(db));

        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .thread_name("ytfast-net")
            .build()?;

        let yt = YouTubeService::new(Some(&dirs.data_dir))?;
        let (event_tx, event_rx) = mpsc::channel();
        let (cmd_tx, mut cmd_rx) = tokio_mpsc::unbounded_channel::<BackendCommand>();

        // Check yt-dlp availability asynchronously on startup without blocking UI.
        {
            let yt = yt.clone();
            let tx = event_tx.clone();
            let ctx = ctx.clone();
            runtime.spawn(async move {
                let status = yt.ytdlp_status().await;
                let _ = tx.send(BackendEvent::YtDlpStatus(status));
                ctx.request_repaint();
            });
        }

        let audio_event_tx = event_tx.clone();
        let audio_ctx = ctx.clone();
        let audio = Arc::new(AudioEngine::spawn(move |ev| {
            // Progress snapshots only repaint when visible (0% GPU while hidden in tray).
            // Lifecycle transitions (TrackFinished, StreamExpired, Error) wake even while hidden
            // so autoplay and 403 recovery keep music going seamlessly during games.
            let needs_hidden_wake = !matches!(ev, AudioEvent::Snapshot(_));
            let _ = audio_event_tx.send(BackendEvent::Audio(ev));
            if needs_hidden_wake {
                wake_ui(&audio_ctx, main_hwnd);
            } else {
                audio_ctx.request_repaint();
            }
        }));
        // Apply persisted audio preferences right away.
        audio.send(AudioCommand::SetVolume(initial_settings.volume));
        audio.send(AudioCommand::SetMuted(initial_settings.muted));
        audio.send(AudioCommand::SetEq(initial_settings.eq));
        let spectrum = audio.spectrum();

        let latest_play_gen = Arc::new(Mutex::new(0u64));
        let settings_path = Arc::new(dirs.settings_path());

        runtime.spawn(async move {
            while let Some(cmd) = cmd_rx.recv().await {
                match cmd {
                    BackendCommand::Audio(audio_cmd) => {
                        audio.send(audio_cmd);
                    }
                    BackendCommand::SaveSettings(settings) => {
                        let path = settings_path.clone();
                        tokio::task::spawn_blocking(move || {
                            if let Err(e) = settings.save_atomic(&path) {
                                warn!("Failed to save settings: {e}");
                            }
                        });
                    }
                    BackendCommand::ToggleLike(track) => {
                        let db = db.clone();
                        let tx = event_tx.clone();
                        let ctx = ctx.clone();
                        tokio::task::spawn_blocking(move || {
                            if let Ok(guard) = db.lock() {
                                if let Err(e) = guard.toggle_like(&track) {
                                    warn!("toggle_like failed: {e}");
                                }
                                if let Ok(snap) = guard.snapshot(HISTORY_LIMIT) {
                                    let _ = tx.send(BackendEvent::LibraryUpdated(snap));
                                    ctx.request_repaint();
                                }
                            }
                        });
                    }
                    BackendCommand::RecordPlay(track) => {
                        let db = db.clone();
                        let tx = event_tx.clone();
                        let ctx = ctx.clone();
                        tokio::task::spawn_blocking(move || {
                            if let Ok(guard) = db.lock() {
                                if let Err(e) = guard.record_play(&track) {
                                    warn!("record_play failed: {e}");
                                }
                                if let Ok(snap) = guard.snapshot(HISTORY_LIMIT) {
                                    let _ = tx.send(BackendEvent::LibraryUpdated(snap));
                                    ctx.request_repaint();
                                }
                            }
                        });
                    }
                    BackendCommand::CreatePlaylist {
                        name,
                        source_url,
                        tracks,
                    } => {
                        let db = db.clone();
                        let tx = event_tx.clone();
                        let ctx = ctx.clone();
                        tokio::task::spawn_blocking(move || {
                            if let Ok(mut guard) = db.lock() {
                                let res = if tracks.is_empty() {
                                    guard.create_playlist(&name, source_url.as_deref())
                                } else {
                                    guard.create_playlist_with_tracks(
                                        &name,
                                        source_url.as_deref(),
                                        &tracks,
                                    )
                                };
                                if let Err(e) = res {
                                    let _ = tx.send(BackendEvent::Error(format!(
                                        "Create playlist failed: {e}"
                                    )));
                                } else if let Ok(snap) = guard.snapshot(HISTORY_LIMIT) {
                                    let _ = tx.send(BackendEvent::LibraryUpdated(snap));
                                }
                                ctx.request_repaint();
                            }
                        });
                    }
                    BackendCommand::DeletePlaylist(playlist_id) => {
                        let db = db.clone();
                        let tx = event_tx.clone();
                        let ctx = ctx.clone();
                        tokio::task::spawn_blocking(move || {
                            if let Ok(guard) = db.lock() {
                                let _ = guard.delete_playlist(playlist_id);
                                if let Ok(snap) = guard.snapshot(HISTORY_LIMIT) {
                                    let _ = tx.send(BackendEvent::LibraryUpdated(snap));
                                    ctx.request_repaint();
                                }
                            }
                        });
                    }
                    BackendCommand::LoadLocalPlaylist(playlist_id) => {
                        let db = db.clone();
                        let tx = event_tx.clone();
                        let ctx = ctx.clone();
                        tokio::task::spawn_blocking(move || {
                            if let Ok(guard) = db.lock() {
                                if let Ok(tracks) = guard.playlist_tracks(playlist_id) {
                                    let _ = tx.send(BackendEvent::LocalPlaylistTracks {
                                        playlist_id,
                                        tracks,
                                    });
                                    ctx.request_repaint();
                                }
                            }
                        });
                    }
                    BackendCommand::AddTrackToPlaylist { playlist_id, track } => {
                        let db = db.clone();
                        let tx = event_tx.clone();
                        let ctx = ctx.clone();
                        tokio::task::spawn_blocking(move || {
                            if let Ok(guard) = db.lock() {
                                let _ = guard.add_track_to_playlist(playlist_id, &track);
                                if let Ok(snap) = guard.snapshot(HISTORY_LIMIT) {
                                    let _ = tx.send(BackendEvent::LibraryUpdated(snap));
                                }
                                if let Ok(tracks) = guard.playlist_tracks(playlist_id) {
                                    let _ = tx.send(BackendEvent::LocalPlaylistTracks {
                                        playlist_id,
                                        tracks,
                                    });
                                }
                                ctx.request_repaint();
                            }
                        });
                    }
                    BackendCommand::RemoveTrackFromPlaylist { playlist_id, index } => {
                        let db = db.clone();
                        let tx = event_tx.clone();
                        let ctx = ctx.clone();
                        tokio::task::spawn_blocking(move || {
                            if let Ok(mut guard) = db.lock() {
                                let _ = guard.remove_playlist_item(playlist_id, index);
                                if let Ok(snap) = guard.snapshot(HISTORY_LIMIT) {
                                    let _ = tx.send(BackendEvent::LibraryUpdated(snap));
                                }
                                if let Ok(tracks) = guard.playlist_tracks(playlist_id) {
                                    let _ = tx.send(BackendEvent::LocalPlaylistTracks {
                                        playlist_id,
                                        tracks,
                                    });
                                }
                                ctx.request_repaint();
                            }
                        });
                    }
                    BackendCommand::UpdateYtDlp => {
                        let yt = yt.clone();
                        let tx = event_tx.clone();
                        let ctx = ctx.clone();
                        let _ = tx.send(BackendEvent::YtDlpStatus(YtDlpStatus::Updating));
                        ctx.request_repaint();
                        tokio::spawn(async move {
                            match yt.update_ytdlp().await {
                                Ok(status) => {
                                    let _ = tx.send(BackendEvent::YtDlpStatus(status));
                                }
                                Err(e) => {
                                    let fallback = yt.ytdlp_status().await;
                                    let _ = tx.send(BackendEvent::YtDlpStatus(fallback));
                                    let _ = tx.send(BackendEvent::Error(format!(
                                        "yt-dlp update failed: {e}"
                                    )));
                                }
                            }
                            ctx.request_repaint();
                        });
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
                                    let source_url = format!(
                                        "https://www.youtube.com/playlist?list={playlist_id}"
                                    );
                                    match yt.fetch_playlist(&playlist_id).await {
                                        Ok((title, tracks)) => {
                                            let _ = tx.send(BackendEvent::PlaylistLoaded {
                                                title,
                                                source_url,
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
            initial_settings,
            initial_library,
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
