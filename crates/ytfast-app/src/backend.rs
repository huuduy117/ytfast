use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use tokio::runtime::Runtime;
use tokio::sync::mpsc as tokio_mpsc;
use tracing::{info, warn};
use ytfast_audio::{AudioCommand, AudioEngine, AudioEvent, SpectrumTap};
use ytfast_core::{
    AppDirs, LibraryDb, LibrarySnapshot, PlaybackSnapshot, Settings, Track, YouTubeLink,
};
use ytfast_youtube::{YouTubeService, YtDlpStatus};

use crate::platform::{post_hidden_flush, wake_ui};

const HISTORY_LIMIT: usize = 50;

#[inline]
fn repaint_if_visible(ctx: &egui::Context, ui_visible: &AtomicBool) {
    if ui_visible.load(Ordering::Relaxed) {
        ctx.request_repaint();
    }
}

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
    runtime: Runtime,
    cmd_tx: tokio_mpsc::UnboundedSender<BackendCommand>,
    event_rx: mpsc::Receiver<BackendEvent>,
    audio: Arc<AudioEngine>,
    ui_visible: Arc<AtomicBool>,
    main_hwnd: Option<isize>,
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

        let ui_visible = Arc::new(AtomicBool::new(true));

        // Check yt-dlp availability asynchronously on startup without blocking UI.
        {
            let yt = yt.clone();
            let tx = event_tx.clone();
            let ctx = ctx.clone();
            let vis = ui_visible.clone();
            runtime.spawn(async move {
                let status = yt.ytdlp_status().await;
                let _ = tx.send(BackendEvent::YtDlpStatus(status));
                repaint_if_visible(&ctx, &vis);
            });
        }

        let audio_event_tx = event_tx.clone();
        let audio_ctx = ctx.clone();
        let cb_ui_visible = ui_visible.clone();
        let audio = Arc::new(AudioEngine::spawn(move |ev| {
            // Progress snapshots only repaint when the window is visible (0% GPU while hidden/minimized).
            // Lifecycle transitions (PrefetchHint, TrackFinished, StreamExpired, Error) wake even
            // while hidden so prefetch, autoplay, and 403 recovery keep music going during games.
            let needs_hidden_wake = !matches!(ev, AudioEvent::Snapshot(_));
            if needs_hidden_wake {
                let _ = audio_event_tx.send(BackendEvent::Audio(ev));
                wake_ui(&audio_ctx, main_hwnd);
            } else if cb_ui_visible.load(Ordering::Relaxed) {
                let _ = audio_event_tx.send(BackendEvent::Audio(ev));
                audio_ctx.request_repaint();
            }
        }));
        // Apply persisted audio preferences right away.
        audio.send(AudioCommand::SetVolume(initial_settings.volume));
        audio.send(AudioCommand::SetMuted(initial_settings.muted));
        audio.send(AudioCommand::SetEq(initial_settings.eq));
        let spectrum = audio.spectrum();
        let audio_for_handle = audio.clone();
        let router_ui_visible = ui_visible.clone();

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
                        let vis = router_ui_visible.clone();
                        tokio::task::spawn_blocking(move || {
                            if let Ok(guard) = db.lock() {
                                if let Err(e) = guard.toggle_like(&track) {
                                    warn!("toggle_like failed: {e}");
                                }
                                if let Ok(snap) = guard.snapshot(HISTORY_LIMIT) {
                                    let _ = tx.send(BackendEvent::LibraryUpdated(snap));
                                    repaint_if_visible(&ctx, &vis);
                                }
                            }
                        });
                    }
                    BackendCommand::RecordPlay(track) => {
                        let db = db.clone();
                        let tx = event_tx.clone();
                        let ctx = ctx.clone();
                        let vis = router_ui_visible.clone();
                        tokio::task::spawn_blocking(move || {
                            if let Ok(guard) = db.lock() {
                                if let Err(e) = guard.record_play(&track) {
                                    warn!("record_play failed: {e}");
                                }
                                if let Ok(snap) = guard.snapshot(HISTORY_LIMIT) {
                                    let _ = tx.send(BackendEvent::LibraryUpdated(snap));
                                    repaint_if_visible(&ctx, &vis);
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
                        let vis = router_ui_visible.clone();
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
                                repaint_if_visible(&ctx, &vis);
                            }
                        });
                    }
                    BackendCommand::DeletePlaylist(playlist_id) => {
                        let db = db.clone();
                        let tx = event_tx.clone();
                        let ctx = ctx.clone();
                        let vis = router_ui_visible.clone();
                        tokio::task::spawn_blocking(move || {
                            if let Ok(guard) = db.lock() {
                                let _ = guard.delete_playlist(playlist_id);
                                if let Ok(snap) = guard.snapshot(HISTORY_LIMIT) {
                                    let _ = tx.send(BackendEvent::LibraryUpdated(snap));
                                    repaint_if_visible(&ctx, &vis);
                                }
                            }
                        });
                    }
                    BackendCommand::LoadLocalPlaylist(playlist_id) => {
                        let db = db.clone();
                        let tx = event_tx.clone();
                        let ctx = ctx.clone();
                        let vis = router_ui_visible.clone();
                        tokio::task::spawn_blocking(move || {
                            if let Ok(guard) = db.lock() {
                                if let Ok(tracks) = guard.playlist_tracks(playlist_id) {
                                    let _ = tx.send(BackendEvent::LocalPlaylistTracks {
                                        playlist_id,
                                        tracks,
                                    });
                                    repaint_if_visible(&ctx, &vis);
                                }
                            }
                        });
                    }
                    BackendCommand::AddTrackToPlaylist { playlist_id, track } => {
                        let db = db.clone();
                        let tx = event_tx.clone();
                        let ctx = ctx.clone();
                        let vis = router_ui_visible.clone();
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
                                repaint_if_visible(&ctx, &vis);
                            }
                        });
                    }
                    BackendCommand::RemoveTrackFromPlaylist { playlist_id, index } => {
                        let db = db.clone();
                        let tx = event_tx.clone();
                        let ctx = ctx.clone();
                        let vis = router_ui_visible.clone();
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
                                repaint_if_visible(&ctx, &vis);
                            }
                        });
                    }
                    BackendCommand::UpdateYtDlp => {
                        let yt = yt.clone();
                        let tx = event_tx.clone();
                        let ctx = ctx.clone();
                        let vis = router_ui_visible.clone();
                        let _ = tx.send(BackendEvent::YtDlpStatus(YtDlpStatus::Updating));
                        repaint_if_visible(&ctx, &vis);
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
                            repaint_if_visible(&ctx, &vis);
                        });
                    }
                    BackendCommand::Search(query) => {
                        let yt = yt.clone();
                        let tx = event_tx.clone();
                        let ctx = ctx.clone();
                        let vis = router_ui_visible.clone();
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
                            repaint_if_visible(&ctx, &vis);
                        });
                    }
                    BackendCommand::OpenLink { generation, link } => {
                        let yt = yt.clone();
                        let tx = event_tx.clone();
                        let ctx = ctx.clone();
                        let vis = router_ui_visible.clone();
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
                            repaint_if_visible(&ctx, &vis);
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
                            wake_ui(&ctx, main_hwnd);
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
                                wake_ui(&ctx, main_hwnd);
                            }
                        });
                    }
                }
            }
        });

        Ok(Self {
            runtime,
            cmd_tx,
            event_rx,
            audio: audio_for_handle,
            ui_visible,
            main_hwnd,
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

    pub fn set_ui_visible(&self, visible: bool) {
        self.ui_visible.store(visible, Ordering::Relaxed);
        self.audio.set_ui_visible(visible);
    }

    pub fn set_visualizer_active(&self, active: bool) {
        self.audio.set_visualizer_active(active);
    }

    pub fn latest_audio_snapshot(&self) -> PlaybackSnapshot {
        self.audio.latest_snapshot()
    }

    /// Posts a `WM_SIZE` flush right after `ViewportCommand::Visible(false)` (plus a single
    /// 60 ms follow-up if still hidden) so `eframe` clears any pending `repaint_when` left by
    /// `ShowWindow(SW_HIDE)`'s `Focused(false)` / `CursorLeft` events and enters `ControlFlow::Wait`.
    pub fn schedule_hidden_flush(&self) {
        post_hidden_flush(self.main_hwnd, false);
        let hwnd = self.main_hwnd;
        let vis = self.ui_visible.clone();
        self.runtime.spawn(async move {
            tokio::time::sleep(Duration::from_millis(60)).await;
            if !vis.load(Ordering::Relaxed) {
                post_hidden_flush(hwnd, true);
            }
        });
    }
}
