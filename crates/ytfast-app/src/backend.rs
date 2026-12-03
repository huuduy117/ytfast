use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};

use tokio::runtime::Runtime;
use tokio::sync::{Semaphore, mpsc as tokio_mpsc};
use tokio::task::JoinHandle;
use tracing::{info, warn};
use ytfast_audio::{AudioCommand, AudioEngine, AudioEvent, SpectrumTap};
use ytfast_core::{
    AppDirs, CachedStreamRow, LibraryDb, LibrarySnapshot, PlaybackPhase, PlaybackSnapshot, Settings,
    Track, YouTubeLink,
};
use ytfast_youtube::{
    EXPIRY_MARGIN_SECS, RadioMixBatch, ResolvedStream, YouTubeService, YtDlpStatus, now_unix_secs,
};

use crate::platform::wake_ui;

const HISTORY_LIMIT: usize = 50;

#[inline]
fn repaint_if_visible(ctx: &egui::Context, ui_visible: &AtomicBool) {
    if ui_visible.load(Ordering::Relaxed) {
        ctx.request_repaint();
    }
}

fn persist_cached_stream(db: &Arc<Mutex<LibraryDb>>, stream: &ResolvedStream) {
    let db = db.clone();
    let row = CachedStreamRow {
        track: stream.track.clone(),
        url: stream.url.clone(),
        content_length: stream.content_length,
        user_agent: stream.user_agent.clone(),
        expires_at_unix: stream.expires_at_unix,
    };
    tokio::task::spawn_blocking(move || {
        if let Ok(guard) = db.lock()
            && let Err(e) = guard.put_cached_stream(&row)
        {
            warn!("Failed to persist cached stream: {e}");
        }
    });
}

fn delete_cached_stream(db: &Arc<Mutex<LibraryDb>>, video_id: String) {
    let db = db.clone();
    tokio::task::spawn_blocking(move || {
        if let Ok(guard) = db.lock() {
            let _ = guard.delete_cached_stream(&video_id);
        }
    });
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
    PrefetchBatch(Vec<String>),
    FetchRadioMix {
        session_id: u64,
        seed_id: String,
        seed_duration_secs: Option<u64>,
        continuation: Option<String>,
        explicit: bool,
    },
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
    RadioMixLoaded {
        session_id: u64,
        seed_duration_secs: Option<u64>,
        used_continuation: bool,
        batch: RadioMixBatch,
    },
    RadioMixFailed {
        session_id: u64,
        explicit: bool,
        error: String,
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
    audio: Arc<AudioEngine>,
    ui_visible: Arc<AtomicBool>,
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
        if let Ok(guard) = db.lock() {
            let min_exp = now_unix_secs() + EXPIRY_MARGIN_SECS;
            if let Ok(rows) = guard.load_fresh_streams(min_exp, 256) {
                let mut valid = Vec::with_capacity(rows.len());
                for r in rows {
                    let is_broken_ios = r
                        .user_agent
                        .as_deref()
                        .is_some_and(|ua| ua.starts_with("com.google.ios.youtube/"));
                    if is_broken_ios {
                        let _ = guard.delete_cached_stream(&r.track.id);
                    } else {
                        valid.push(ResolvedStream {
                            track: r.track,
                            url: r.url,
                            content_length: r.content_length,
                            user_agent: r.user_agent,
                            expires_at_unix: r.expires_at_unix,
                        });
                    }
                }
                yt.seed_cache(valid);
            }
        }
        let (event_tx, event_rx) = mpsc::channel();
        let (cmd_tx, mut cmd_rx) = tokio_mpsc::unbounded_channel::<BackendCommand>();

        let ui_visible = Arc::new(AtomicBool::new(true));

        // Check yt-dlp availability and pre-warm InnerTube visitorData asynchronously on startup.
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
        {
            let yt = yt.clone();
            runtime.spawn(async move {
                yt.warm_visitor_data().await;
            });
        }

        let audio_event_tx = event_tx.clone();
        let audio_ctx = ctx.clone();
        let cb_ui_visible = ui_visible.clone();
        let yt_cb = yt.clone();
        let audio = Arc::new(AudioEngine::spawn(move |ev| {
            if let AudioEvent::Snapshot(ref s) = ev
                && s.phase == PlaybackPhase::Playing
                && s.position_secs >= 2.0
            {
                yt_cb.report_stream_ok();
            }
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

        let latest_play_gen = Arc::new(AtomicU64::new(0));
        let settings_path = Arc::new(dirs.settings_path());
        let prefetch_sem = Arc::new(Semaphore::new(2));

        runtime.spawn(async move {
            let mut active_play_task: Option<JoinHandle<()>> = None;
            let mut active_play_video_id: Option<String> = None;
            let mut active_prefetch_tasks: HashMap<String, JoinHandle<()>> = HashMap::new();
            let mut active_radio_task: Option<JoinHandle<()>> = None;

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
                        latest_play_gen.store(generation, Ordering::Release);
                        if let Some(prev) = active_play_task.take() {
                            prev.abort();
                        }
                        active_play_video_id = match &link {
                            YouTubeLink::Video { video_id, .. } => Some(video_id.clone()),
                            YouTubeLink::Playlist { .. } => None,
                        };

                        let yt = yt.clone();
                        let db = db.clone();
                        let tx = event_tx.clone();
                        let ctx = ctx.clone();
                        let vis = router_ui_visible.clone();
                        let audio = audio.clone();
                        let latest_gen = latest_play_gen.clone();
                        active_play_task = Some(tokio::spawn(async move {
                            match link {
                                YouTubeLink::Playlist { playlist_id } => {
                                    let source_url = format!(
                                        "https://www.youtube.com/playlist?list={playlist_id}"
                                    );
                                    match yt.fetch_playlist(&playlist_id).await {
                                        Ok((title, tracks)) => {
                                            if latest_gen.load(Ordering::Acquire) == generation {
                                                let _ = tx.send(BackendEvent::PlaylistLoaded {
                                                    title,
                                                    source_url,
                                                    tracks,
                                                });
                                                repaint_if_visible(&ctx, &vis);
                                            }
                                        }
                                        Err(e) => {
                                            if latest_gen.load(Ordering::Acquire) == generation {
                                                let _ = tx.send(BackendEvent::Error(format!(
                                                    "Playlist load failed: {e}"
                                                )));
                                                repaint_if_visible(&ctx, &vis);
                                            }
                                        }
                                    }
                                }
                                YouTubeLink::Video { video_id, .. } => {
                                    match yt.resolve_audio_stream_opts(&video_id, false).await {
                                        Ok((resolved, fresh)) => {
                                            if fresh {
                                                persist_cached_stream(&db, &resolved);
                                            }
                                            if latest_gen.load(Ordering::Acquire) == generation {
                                                let _ = tx.send(BackendEvent::TrackMetadata {
                                                    generation,
                                                    track: resolved.track.clone(),
                                                });
                                                audio.send(AudioCommand::PlayUrl {
                                                    generation,
                                                    video_id: resolved.track.id,
                                                    url: resolved.url,
                                                    content_length: resolved.content_length,
                                                    user_agent: resolved.user_agent,
                                                    start_secs: None,
                                                });
                                                wake_ui(&ctx, main_hwnd);
                                            }
                                        }
                                        Err(e) => {
                                            if latest_gen.load(Ordering::Acquire) == generation {
                                                let _ = tx.send(BackendEvent::Error(format!(
                                                    "Failed to open video: {e}"
                                                )));
                                                wake_ui(&ctx, main_hwnd);
                                            }
                                        }
                                    }
                                }
                            }
                        }));
                    }
                    BackendCommand::PlayTrack {
                        generation,
                        track,
                        start_secs,
                        force_refresh,
                    } => {
                        latest_play_gen.store(generation, Ordering::Release);
                        if let Some(prev) = active_play_task.take() {
                            prev.abort();
                        }
                        active_play_video_id = Some(track.id.clone());

                        let yt = yt.clone();
                        let db = db.clone();
                        let tx = event_tx.clone();
                        let ctx = ctx.clone();
                        let audio = audio.clone();
                        let latest_gen = latest_play_gen.clone();
                        active_play_task = Some(tokio::spawn(async move {
                            if force_refresh {
                                yt.report_stream_403(yt.has_custom_ua(&track.id));
                                yt.invalidate_stream(&track.id);
                                delete_cached_stream(&db, track.id.clone());
                            }
                            match yt.resolve_audio_stream_opts(&track.id, force_refresh).await {
                                Ok((resolved, fresh)) => {
                                    if fresh {
                                        persist_cached_stream(&db, &resolved);
                                    }
                                    if latest_gen.load(Ordering::Acquire) == generation {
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
                                            user_agent: resolved.user_agent,
                                            start_secs,
                                        });
                                        wake_ui(&ctx, main_hwnd);
                                    }
                                }
                                Err(e) => {
                                    if latest_gen.load(Ordering::Acquire) == generation {
                                        let _ = tx.send(BackendEvent::Error(format!(
                                            "Could not play '{}': {e}",
                                            track.title
                                        )));
                                        wake_ui(&ctx, main_hwnd);
                                    }
                                }
                            }
                        }));
                    }
                    BackendCommand::PrefetchBatch(video_ids) => {
                        active_prefetch_tasks.retain(|_, handle| !handle.is_finished());

                        let mut desired: Vec<String> = Vec::with_capacity(2);
                        for id in video_ids {
                            if desired.len() >= 2 {
                                break;
                            }
                            if !desired.contains(&id) {
                                desired.push(id);
                            }
                        }

                        active_prefetch_tasks.retain(|id, handle| {
                            let keep = desired.contains(id)
                                || active_play_video_id.as_deref() == Some(id.as_str());
                            if !keep {
                                handle.abort();
                            }
                            keep
                        });

                        for video_id in desired {
                            if yt.is_cached_fresh(&video_id)
                                || active_prefetch_tasks.contains_key(&video_id)
                            {
                                continue;
                            }
                            let yt = yt.clone();
                            let db = db.clone();
                            let sem = prefetch_sem.clone();
                            let id_for_task = video_id.clone();
                            let handle = tokio::spawn(async move {
                                let Ok(_permit) = sem.acquire_owned().await else {
                                    return;
                                };
                                if yt.is_cached_fresh(&id_for_task) {
                                    return;
                                }
                                match yt.resolve_audio_stream_opts(&id_for_task, false).await {
                                    Ok((resolved, fresh)) => {
                                        if fresh {
                                            persist_cached_stream(&db, &resolved);
                                        }
                                    }
                                    Err(e) => {
                                        warn!(video_id = %id_for_task, "Prefetch failed: {e}");
                                    }
                                }
                            });
                            active_prefetch_tasks.insert(video_id, handle);
                        }
                    }
                    BackendCommand::FetchRadioMix {
                        session_id,
                        seed_id,
                        seed_duration_secs,
                        continuation,
                        explicit,
                    } => {
                        if let Some(prev) = active_radio_task.take() {
                            prev.abort();
                        }
                        let yt = yt.clone();
                        let tx = event_tx.clone();
                        let ctx = ctx.clone();
                        active_radio_task = Some(tokio::spawn(async move {
                            let used_continuation = continuation.is_some();
                            match yt.radio_mix(&seed_id, continuation.as_deref(), 25).await {
                                Ok(batch) => {
                                    let _ = tx.send(BackendEvent::RadioMixLoaded {
                                        session_id,
                                        seed_duration_secs,
                                        used_continuation,
                                        batch,
                                    });
                                }
                                Err(e) => {
                                    warn!(video_id = %seed_id, "Radio mix fetch failed: {e}");
                                    let _ = tx.send(BackendEvent::RadioMixFailed {
                                        session_id,
                                        explicit,
                                        error: e.to_string(),
                                    });
                                }
                            }
                            wake_ui(&ctx, main_hwnd);
                        }));
                    }
                }
            }
        });

        Ok(Self {
            _runtime: runtime,
            cmd_tx,
            event_rx,
            audio: audio_for_handle,
            ui_visible,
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
}
