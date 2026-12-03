use std::collections::HashSet;
use std::time::{Duration, Instant};

use egui::{
    Align, Align2, Color32, CornerRadius, CursorIcon, FontId, Key, Margin, Modifiers,
    PopupCloseBehavior, Pos2, Rect, RichText, ScrollArea, Sense, Stroke, Ui, Vec2,
};
use ytfast_audio::{AudioCommand, AudioEvent};
use ytfast_core::{
    AutoplayFilterConfig, CustomEqPreset, LibrarySnapshot, MAX_CONSECUTIVE_SAME_CHANNEL,
    PlayQueue, PlaybackPhase, PlaybackSnapshot, PlaylistSummary, RepeatMode, Settings, Track,
    VisualizerMode, filter_radio_candidates, model::format_time, parse_youtube_link,
};
use ytfast_youtube::YtDlpStatus;

use crate::backend::{Backend, BackendCommand, BackendEvent};
use crate::platform::{
    PlatformEvent, PlatformHost, hide_to_tray_native, restore_from_tray_native,
};
use crate::ui::theme::{self, Icon, IconBtnStyle};
use crate::ui::{self, ActiveView, UiAction};

const TOP_SEARCH_INPUT_ID: &str = "top_search_input";
const AUTOPLAY_LOW_WATER_TRACKS: usize = 3;

struct StatusNotice {
    message: String,
    is_success: bool,
    expires_at: Option<Instant>,
}

pub struct YtFastApp {
    backend: Backend,
    platform: PlatformHost,
    settings: Settings,
    library: LibrarySnapshot,
    queue: PlayQueue,
    snapshot: PlaybackSnapshot,
    active_view: ActiveView,
    search_input: String,
    new_playlist_name: String,
    new_eq_preset_name: String,
    search_title: String,
    search_tracks: Vec<Track>,
    imported_playlist: Option<(String, String)>,
    active_local_playlist_tracks: Vec<Track>,
    loading_search: bool,
    status_notice: Option<StatusNotice>,
    ytdlp_status: YtDlpStatus,
    ytdlp_up_to_date: bool,
    generation: u64,
    expired_retry_video_id: Option<String>,
    session_played_ids: HashSet<String>,
    radio_session_id: u64,
    radio_continuation: Option<String>,
    autoplay_fetch_in_flight: bool,
    autoplay_consecutive_empty: u8,
    pending_radio_advance: Option<bool>,
    pending_video_link_gen: Option<u64>,
    show_eq: bool,
    show_sidebar: bool,
    show_queue: bool,
    last_tier: theme::LayoutTier,
    last_queue_auto_open: bool,
    last_main_size: [f32; 2],
    last_main_maximized: bool,
    last_main_fullscreen: bool,
    was_maximized_before_mini: bool,
    was_fullscreen_before_mini: bool,
    pending_mini_resize: Option<([f32; 2], u8)>,
    mini_mode: bool,
    mini_show_eq: bool,
    mini_show_pl: bool,
    shade_mode: bool,
    window_hidden: bool,
    was_visible: bool,
    force_quit: bool,
    wordmark_texture: Option<egui::TextureHandle>,
}

impl YtFastApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        ui::apply_theme(&cc.egui_ctx);
        let wordmark_texture = crate::assets::load_wordmark_texture(&cc.egui_ctx);
        let platform = PlatformHost::init(cc);
        let backend = Backend::start(cc.egui_ctx.clone(), platform.main_hwnd())
            .expect("failed to start ytfast backend");
        let settings = backend.initial_settings.clone();
        let library = backend.initial_library.clone();

        let mut queue = PlayQueue::default();
        queue.repeat = settings.repeat;
        queue.autoplay = settings.autoplay;

        let snapshot = PlaybackSnapshot {
            volume: settings.volume,
            muted: settings.muted,
            ..Default::default()
        };

        Self {
            backend,
            platform,
            settings,
            library,
            queue,
            snapshot,
            active_view: ActiveView::Search,
            search_input: String::new(),
            new_playlist_name: String::new(),
            new_eq_preset_name: String::new(),
            search_title: "Search YouTube or paste a video / playlist link".to_owned(),
            search_tracks: Vec::new(),
            imported_playlist: None,
            active_local_playlist_tracks: Vec::new(),
            loading_search: false,
            status_notice: None,
            ytdlp_status: YtDlpStatus::Checking,
            ytdlp_up_to_date: false,
            generation: 0,
            expired_retry_video_id: None,
            session_played_ids: HashSet::new(),
            radio_session_id: 0,
            radio_continuation: None,
            autoplay_fetch_in_flight: false,
            autoplay_consecutive_empty: 0,
            pending_radio_advance: None,
            pending_video_link_gen: None,
            show_eq: false,
            show_sidebar: true,
            show_queue: true,
            last_tier: theme::LayoutTier::Standard,
            last_queue_auto_open: true,
            last_main_size: theme::MAIN_DEFAULT_SIZE,
            last_main_maximized: false,
            last_main_fullscreen: false,
            was_maximized_before_mini: false,
            was_fullscreen_before_mini: false,
            pending_mini_resize: None,
            mini_mode: false,
            mini_show_eq: false,
            mini_show_pl: false,
            shade_mode: false,
            window_hidden: false,
            was_visible: true,
            force_quit: false,
            wordmark_texture,
        }
    }

    fn persist_settings(&self) {
        self.backend
            .send(BackendCommand::SaveSettings(self.settings.clone()));
    }

    fn set_info_notice(&mut self, msg: impl Into<String>) {
        self.status_notice = Some(StatusNotice {
            message: msg.into(),
            is_success: true,
            expires_at: Some(Instant::now() + Duration::from_secs(5)),
        });
    }

    fn set_error_notice(&mut self, msg: impl Into<String>) {
        self.status_notice = Some(StatusNotice {
            message: msg.into(),
            is_success: false,
            expires_at: None,
        });
    }

    fn drain_platform_events(&mut self, ctx: &egui::Context, actions: &mut Vec<UiAction>) {
        for ev in self.platform.poll_events() {
            match ev {
                PlatformEvent::ShowWindow => {
                    self.window_hidden = false;
                    restore_from_tray_native(self.platform.main_hwnd());
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
                PlatformEvent::TogglePlayPause => actions.push(UiAction::TogglePlayPause),
                PlatformEvent::Play => {
                    if self.snapshot.phase != PlaybackPhase::Playing {
                        actions.push(UiAction::TogglePlayPause);
                    }
                }
                PlatformEvent::Pause => {
                    if self.snapshot.phase == PlaybackPhase::Playing {
                        actions.push(UiAction::TogglePlayPause);
                    }
                }
                PlatformEvent::Stop => actions.push(UiAction::Stop),
                PlatformEvent::NextTrack => actions.push(UiAction::NextTrack),
                PlatformEvent::PreviousTrack => actions.push(UiAction::PreviousTrack),
                PlatformEvent::VolumeDelta(delta) => {
                    let next = (self.snapshot.volume + delta).clamp(0.0, 1.0);
                    actions.push(UiAction::SetVolume(next));
                }
                PlatformEvent::ToggleMiniMode => {
                    if self.window_hidden {
                        self.window_hidden = false;
                        restore_from_tray_native(self.platform.main_hwnd());
                        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                    }
                    actions.push(UiAction::ToggleMiniMode);
                }
                PlatformEvent::Quit => {
                    self.force_quit = true;
                    if self.window_hidden {
                        let dirs = ytfast_core::AppDirs::resolve();
                        let _ = self.settings.save_atomic(&dirs.settings_path());
                        self.platform.shutdown();
                        std::process::exit(0);
                    } else {
                        self.persist_settings();
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                }
            }
        }
    }

    fn drain_backend_events(&mut self) {
        for event in self.backend.poll_events() {
            match event {
                BackendEvent::SearchResults { query, tracks } => {
                    self.loading_search = false;
                    self.search_title = format!("Search: \"{query}\"");
                    self.search_tracks = tracks;
                    self.imported_playlist = None;
                    self.active_view = ActiveView::Search;
                    self.status_notice = None;
                }
                BackendEvent::PlaylistLoaded {
                    title,
                    source_url,
                    tracks,
                } => {
                    self.loading_search = false;
                    self.pending_video_link_gen = None;
                    self.search_title = format!("Playlist: {title}");
                    self.imported_playlist = Some((title, source_url));
                    self.active_view = ActiveView::Search;
                    self.reset_radio_session();
                    if let Some(first) = self.queue.replace_with_list(tracks.clone(), 0) {
                        self.start_playback(first, None, false);
                    }
                    self.search_tracks = tracks;
                    self.status_notice = None;
                }
                BackendEvent::TrackMetadata { generation, track } => {
                    if generation == self.generation {
                        self.session_played_ids.insert(track.id.clone());
                        if self.pending_video_link_gen == Some(generation) {
                            self.pending_video_link_gen = None;
                            self.loading_search = false;
                            self.queue.play_single(track.clone());
                        } else if self.queue.current().map(|t| t.id.as_str())
                            != Some(track.id.as_str())
                        {
                            self.queue.play_now(track.clone());
                        }
                        self.backend.send(BackendCommand::RecordPlay(track));
                        self.maybe_fetch_autoplay(false);
                        self.prefetch_upcoming();
                    }
                }
                BackendEvent::RadioMixLoaded {
                    session_id,
                    seed_duration_secs,
                    used_continuation,
                    batch,
                } => {
                    if session_id != self.radio_session_id {
                        continue;
                    }
                    self.autoplay_fetch_in_flight = false;
                    if !self.queue.autoplay {
                        self.pending_radio_advance = None;
                        continue;
                    }

                    let mut excluded_ids = self.session_played_ids.clone();
                    excluded_ids.extend(self.queue.all_queued_ids());
                    for hist in &self.library.history {
                        excluded_ids.insert(hist.id.clone());
                    }
                    let config = AutoplayFilterConfig {
                        excluded_ids,
                        seed_duration_secs: seed_duration_secs
                            .or_else(|| self.queue.seed_track().and_then(|t| t.duration_secs)),
                        tail_channels: self.queue.tail_channels(MAX_CONSECUTIVE_SAME_CHANNEL),
                    };
                    let filtered = filter_radio_candidates(batch.tracks, &config);
                    let added = self.queue.extend_upcoming(filtered);
                    self.radio_continuation = batch.continuation;

                    if added > 0 {
                        self.autoplay_consecutive_empty = 0;
                        self.prefetch_upcoming();
                        if let Some(manual) = self.pending_radio_advance.take()
                            && let Some(next) = self.queue.advance(manual)
                        {
                            self.start_playback(next, None, false);
                        }
                    } else {
                        self.radio_continuation = None;
                        self.autoplay_consecutive_empty =
                            self.autoplay_consecutive_empty.saturating_add(1);
                        if used_continuation && self.autoplay_consecutive_empty == 1 {
                            self.maybe_fetch_autoplay(false);
                        } else {
                            self.pending_radio_advance = None;
                        }
                    }
                }
                BackendEvent::RadioMixFailed {
                    session_id,
                    explicit,
                    error,
                } => {
                    if session_id != self.radio_session_id {
                        continue;
                    }
                    self.autoplay_fetch_in_flight = false;
                    self.radio_continuation = None;
                    self.autoplay_consecutive_empty =
                        self.autoplay_consecutive_empty.saturating_add(1);
                    self.pending_radio_advance = None;
                    if explicit {
                        self.set_error_notice(format!("Could not load Radio Mix: {error}"));
                    }
                }
                BackendEvent::LibraryUpdated(snapshot) => {
                    if let ActiveView::LocalPlaylist(id) = self.active_view {
                        if !snapshot.playlists.iter().any(|p| p.id == id) {
                            self.active_view = ActiveView::Search;
                            self.active_local_playlist_tracks.clear();
                        }
                    }
                    self.library = snapshot;
                }
                BackendEvent::LocalPlaylistTracks {
                    playlist_id,
                    tracks,
                } => {
                    if self.active_view == ActiveView::LocalPlaylist(playlist_id) {
                        self.active_local_playlist_tracks = tracks;
                    }
                }
                BackendEvent::YtDlpStatus(status) => {
                    if matches!(self.ytdlp_status, YtDlpStatus::Updating)
                        && matches!(status, YtDlpStatus::Installed { .. })
                    {
                        self.ytdlp_up_to_date = true;
                        self.status_notice = None;
                    }
                    self.ytdlp_status = status;
                }
                BackendEvent::Audio(audio_ev) => match audio_ev {
                    AudioEvent::Snapshot(snap) => {
                        self.snapshot = snap;
                        if self.snapshot.phase == PlaybackPhase::Playing
                            && self.snapshot.position_secs >= 2.0
                        {
                            self.expired_retry_video_id = None;
                        }
                    }
                    AudioEvent::PrefetchHint { generation } => {
                        if generation == self.generation {
                            self.snapshot = self.backend.latest_audio_snapshot();
                            self.maybe_fetch_autoplay(false);
                            self.prefetch_upcoming();
                        }
                    }
                    AudioEvent::TrackFinished { generation, .. } => {
                        if generation == self.generation {
                            if let Some(next) = self.queue.advance(false) {
                                self.start_playback(next, None, false);
                            } else if self.queue.autoplay {
                                self.snapshot.phase = PlaybackPhase::Stopped;
                                self.pending_radio_advance = Some(false);
                                self.maybe_fetch_autoplay(false);
                            }
                        }
                    }
                    AudioEvent::StreamExpired {
                        generation,
                        video_id,
                        position_secs,
                    } => {
                        if generation == self.generation
                            && let Some(curr) = self.queue.current().cloned()
                            && curr.id == video_id
                        {
                            if self.expired_retry_video_id.as_deref()
                                == Some(video_id.as_str())
                                && position_secs < 1.0
                            {
                                self.snapshot.phase = PlaybackPhase::Stopped;
                                self.set_error_notice("Stream returned 403 after refresh.");
                            } else {
                                self.expired_retry_video_id = Some(video_id);
                                self.set_error_notice("Stream URL expired, refreshing...");
                                self.start_playback(curr, Some(position_secs), true);
                            }
                        }
                    }
                    AudioEvent::Error {
                        generation,
                        message,
                    } => {
                        if generation == self.generation {
                            self.set_error_notice(message);
                        }
                    }
                },
                BackendEvent::Error(msg) => {
                    self.loading_search = false;
                    self.pending_video_link_gen = None;
                    self.set_error_notice(msg);
                }
            }
        }
        self.platform.sync_media(self.queue.current(), &self.snapshot);
    }

    fn start_playback(&mut self, track: Track, start_secs: Option<f64>, force_refresh: bool) {
        self.start_playback_inner(track, start_secs, force_refresh, false);
    }

    fn start_playback_inner(
        &mut self,
        track: Track,
        start_secs: Option<f64>,
        force_refresh: bool,
        explicit_radio: bool,
    ) {
        self.generation += 1;
        self.snapshot.phase = PlaybackPhase::Loading;
        self.snapshot.position_secs = start_secs.unwrap_or(0.0);
        self.snapshot.duration_secs = track.duration_secs.map(|d| d as f64);
        self.status_notice = None;
        if !force_refresh {
            self.expired_retry_video_id = None;
        }
        self.pending_radio_advance = None;
        self.pending_video_link_gen = None;
        self.autoplay_consecutive_empty = 0;
        self.session_played_ids.insert(track.id.clone());

        self.backend.send(BackendCommand::PlayTrack {
            generation: self.generation,
            track,
            start_secs,
            force_refresh,
        });
        self.maybe_fetch_autoplay(explicit_radio);
        self.platform.sync_media(self.queue.current(), &self.snapshot);
    }

    fn reset_radio_session(&mut self) {
        self.radio_session_id = self.radio_session_id.wrapping_add(1);
        self.radio_continuation = None;
        self.autoplay_fetch_in_flight = false;
        self.autoplay_consecutive_empty = 0;
        self.pending_radio_advance = None;
    }

    fn maybe_fetch_autoplay(&mut self, explicit: bool) {
        if !self.queue.autoplay || self.autoplay_fetch_in_flight {
            return;
        }
        if !explicit && self.queue.upcoming().len() > AUTOPLAY_LOW_WATER_TRACKS {
            return;
        }
        if !explicit && self.autoplay_consecutive_empty >= 2 {
            return;
        }
        let Some(seed) = self.queue.seed_track().cloned() else {
            return;
        };
        self.autoplay_fetch_in_flight = true;
        self.backend.send(BackendCommand::FetchRadioMix {
            session_id: self.radio_session_id,
            seed_id: seed.id,
            seed_duration_secs: seed.duration_secs,
            continuation: self.radio_continuation.clone(),
            explicit,
        });
    }

    fn prefetch_upcoming(&mut self) {
        let ids: Vec<String> = self
            .queue
            .peek_upcoming(2)
            .into_iter()
            .map(|t| t.id.clone())
            .collect();
        self.backend.send(BackendCommand::PrefetchBatch(ids));
    }

    fn apply_actions(&mut self, ctx: &egui::Context, actions: Vec<UiAction>) {
        for action in actions {
            match action {
                UiAction::SelectView(view) => {
                    if let ActiveView::LocalPlaylist(id) = view {
                        self.backend.send(BackendCommand::LoadLocalPlaylist(id));
                    } else if view == ActiveView::Search {
                        let search_id = egui::Id::new(TOP_SEARCH_INPUT_ID);
                        ctx.memory_mut(|mem| mem.request_focus(search_id));
                        if let Some(mut state) = egui::TextEdit::load_state(ctx, search_id) {
                            let len = self.search_input.chars().count();
                            let range = egui::text::CCursorRange::two(
                                egui::text::CCursor::new(0),
                                egui::text::CCursor::new(len),
                            );
                            state.cursor.set_char_range(Some(range));
                            state.store(ctx, search_id);
                        }
                        ctx.request_repaint();
                    }
                    self.active_view = view;
                }
                UiAction::SubmitQuery(raw) => {
                    let q = raw.trim().to_owned();
                    if q.is_empty() {
                        continue;
                    }
                    self.status_notice = None;
                    self.active_view = ActiveView::Search;
                    if let Some(link) = parse_youtube_link(&q) {
                        self.loading_search = true;
                        self.generation += 1;
                        if matches!(link, ytfast_core::YouTubeLink::Video { .. }) {
                            self.reset_radio_session();
                            self.pending_video_link_gen = Some(self.generation);
                        } else {
                            self.pending_video_link_gen = None;
                        }
                        self.backend.send(BackendCommand::OpenLink {
                            generation: self.generation,
                            link,
                        });
                    } else {
                        self.loading_search = true;
                        self.pending_video_link_gen = None;
                        self.backend.send(BackendCommand::Search(q));
                    }
                }
                UiAction::PlayFromList { tracks, index } => {
                    self.reset_radio_session();
                    if let Some(first) = self.queue.replace_with_list(tracks, index) {
                        self.start_playback(first, None, false);
                    }
                }
                UiAction::PlaySeedTrack(track) => {
                    self.reset_radio_session();
                    let seed = self.queue.play_single(track);
                    self.start_playback(seed, None, false);
                }
                UiAction::StartRadio(track) => {
                    let seed = self.queue.start_radio(track);
                    if !self.settings.autoplay {
                        self.settings.autoplay = true;
                        self.persist_settings();
                    }
                    self.reset_radio_session();
                    let title = seed.title.clone();
                    self.start_playback_inner(seed, None, false, true);
                    self.set_info_notice(format!("Starting Radio Mix from \"{title}\""));
                }
                UiAction::PlayNext(track) => {
                    self.queue.play_next(track);
                    if self.queue.current().is_some() {
                        self.prefetch_upcoming();
                    }
                }
                UiAction::Enqueue(track) => {
                    self.queue.enqueue(track);
                    if self.queue.current().is_some() {
                        self.prefetch_upcoming();
                    }
                }
                UiAction::JumpToQueue(idx) => {
                    if let Some(track) = self.queue.jump_to_upcoming(idx) {
                        self.start_playback(track, None, false);
                    }
                }
                UiAction::RemoveFromQueue(idx) => {
                    self.queue.remove_upcoming(idx);
                    if self.queue.current().is_some() {
                        self.maybe_fetch_autoplay(false);
                        self.prefetch_upcoming();
                    }
                }
                UiAction::ClearQueue => {
                    self.queue.clear_upcoming();
                    self.reset_radio_session();
                    if self.queue.current().is_some() {
                        self.prefetch_upcoming();
                    }
                }
                UiAction::ToggleLike(track) => {
                    // Optimistic heart toggle before SQLite write completes.
                    if self.library.liked_ids.contains(&track.id) {
                        self.library.liked_ids.remove(&track.id);
                    } else {
                        self.library.liked_ids.insert(track.id.clone());
                    }
                    self.backend.send(BackendCommand::ToggleLike(track));
                }
                UiAction::CreatePlaylist(name) => {
                    self.backend.send(BackendCommand::CreatePlaylist {
                        name,
                        source_url: None,
                        tracks: Vec::new(),
                    });
                }
                UiAction::SaveImportedPlaylist => {
                    if let Some((title, source_url)) = self.imported_playlist.take() {
                        self.backend.send(BackendCommand::CreatePlaylist {
                            name: title,
                            source_url: Some(source_url),
                            tracks: self.search_tracks.clone(),
                        });
                        self.set_info_notice("Saved playlist to local library.");
                    }
                }
                UiAction::DeletePlaylist(id) => {
                    self.backend.send(BackendCommand::DeletePlaylist(id));
                }
                UiAction::AddTrackToPlaylist { playlist_id, track } => {
                    self.backend.send(BackendCommand::AddTrackToPlaylist {
                        playlist_id,
                        track,
                    });
                }
                UiAction::RemoveTrackFromPlaylist { playlist_id, index } => {
                    self.backend.send(BackendCommand::RemoveTrackFromPlaylist {
                        playlist_id,
                        index,
                    });
                }
                UiAction::TogglePlayPause => match self.snapshot.phase {
                    PlaybackPhase::Playing => {
                        self.snapshot.phase = PlaybackPhase::Paused;
                        self.backend.send(BackendCommand::Audio(AudioCommand::Pause));
                    }
                    PlaybackPhase::Paused => {
                        self.snapshot.phase = PlaybackPhase::Playing;
                        self.backend
                            .send(BackendCommand::Audio(AudioCommand::Resume));
                    }
                    PlaybackPhase::Stopped => {
                        if let Some(track) = self.queue.current().cloned() {
                            self.start_playback(track, None, false);
                        }
                    }
                    PlaybackPhase::Loading => {}
                },
                UiAction::Stop => {
                    self.pending_radio_advance = None;
                    self.snapshot.phase = PlaybackPhase::Stopped;
                    self.snapshot.position_secs = 0.0;
                    self.backend.send(BackendCommand::Audio(AudioCommand::Stop));
                }
                UiAction::NextTrack => {
                    if let Some(next) = self.queue.advance(true) {
                        self.start_playback(next, None, false);
                    } else if self.queue.autoplay {
                        self.pending_radio_advance = Some(true);
                        self.set_info_notice("Loading next Radio track...");
                        self.maybe_fetch_autoplay(true);
                    }
                }
                UiAction::PreviousTrack => {
                    self.pending_radio_advance = None;
                    if self.snapshot.position_secs > 3.0 {
                        self.backend
                            .send(BackendCommand::Audio(AudioCommand::Seek(0.0)));
                    } else if let Some(prev) = self.queue.previous() {
                        self.start_playback(prev, None, false);
                    }
                }
                UiAction::Seek(pos) => {
                    self.snapshot.position_secs = pos;
                    self.backend
                        .send(BackendCommand::Audio(AudioCommand::Seek(pos)));
                }
                UiAction::SetVolume(vol) => {
                    let clamped = vol.clamp(0.0, 1.0);
                    self.snapshot.volume = clamped;
                    self.settings.volume = clamped;
                    self.backend
                        .send(BackendCommand::Audio(AudioCommand::SetVolume(clamped)));
                    self.persist_settings();
                }
                UiAction::ToggleMute => {
                    self.snapshot.muted = !self.snapshot.muted;
                    self.settings.muted = self.snapshot.muted;
                    self.backend
                        .send(BackendCommand::Audio(AudioCommand::SetMuted(
                            self.snapshot.muted,
                        )));
                    self.persist_settings();
                }
                UiAction::CycleRepeat => {
                    self.queue.repeat = self.queue.repeat.cycle();
                    self.settings.repeat = self.queue.repeat;
                    self.persist_settings();
                }
                UiAction::ToggleAutoplay => {
                    self.queue.autoplay = !self.queue.autoplay;
                    self.settings.autoplay = self.queue.autoplay;
                    self.persist_settings();
                    self.autoplay_consecutive_empty = 0;
                    if self.queue.autoplay {
                        self.maybe_fetch_autoplay(false);
                    } else {
                        self.radio_continuation = None;
                        self.pending_radio_advance = None;
                    }
                }
                UiAction::ToggleCloseToTray => {
                    self.settings.close_to_tray = !self.settings.close_to_tray;
                    self.persist_settings();
                }
                UiAction::UpdateEq(eq) => {
                    self.settings.eq = eq.clamped();
                    self.backend
                        .send(BackendCommand::Audio(AudioCommand::SetEq(self.settings.eq)));
                    self.persist_settings();
                }
                UiAction::ApplyEqPreset(preset) => {
                    self.settings.eq.apply_preset(preset);
                    self.backend
                        .send(BackendCommand::Audio(AudioCommand::SetEq(self.settings.eq)));
                    self.persist_settings();
                }
                UiAction::SaveCustomEqPreset(name) => {
                    let eq = self.settings.eq.clamped();
                    if let Some(existing) = self
                        .settings
                        .custom_eq_presets
                        .iter_mut()
                        .find(|p| p.name.eq_ignore_ascii_case(&name))
                    {
                        existing.eq = eq;
                    } else {
                        self.settings
                            .custom_eq_presets
                            .push(CustomEqPreset { name, eq });
                    }
                    self.persist_settings();
                }
                UiAction::ApplyCustomEqPreset(idx) => {
                    if let Some(preset) = self.settings.custom_eq_presets.get(idx) {
                        self.settings.eq = preset.eq.clamped();
                        self.backend
                            .send(BackendCommand::Audio(AudioCommand::SetEq(self.settings.eq)));
                        self.persist_settings();
                    }
                }
                UiAction::DeleteCustomEqPreset(idx) => {
                    if idx < self.settings.custom_eq_presets.len() {
                        self.settings.custom_eq_presets.remove(idx);
                        self.persist_settings();
                    }
                }
                UiAction::CycleVisualizerMode => {
                    self.settings.visualizer_mode = self.settings.visualizer_mode.cycle();
                    self.persist_settings();
                }
                UiAction::ToggleEqPanel => self.show_eq = !self.show_eq,
                UiAction::ToggleSidebar => {
                    self.show_sidebar = !self.show_sidebar;
                    if self.show_sidebar && self.last_tier == theme::LayoutTier::Compact {
                        self.show_queue = false;
                    }
                }
                UiAction::ToggleQueue => {
                    self.show_queue = !self.show_queue;
                    if self.show_queue && self.last_tier == theme::LayoutTier::Compact {
                        self.show_sidebar = false;
                    }
                }
                UiAction::ToggleMiniMode => {
                    if !self.mini_mode {
                        let (is_max, is_fs, is_min) = ctx.input(|i| {
                            let vp = i.viewport();
                            (
                                vp.maximized.unwrap_or(false),
                                vp.fullscreen.unwrap_or(false),
                                vp.minimized.unwrap_or(false),
                            )
                        });
                        self.was_maximized_before_mini = if is_min {
                            self.last_main_maximized
                        } else {
                            is_max
                        };
                        self.was_fullscreen_before_mini = if is_min {
                            self.last_main_fullscreen
                        } else {
                            is_fs
                        };
                    }
                    self.mini_mode = !self.mini_mode;
                    if !self.mini_mode {
                        self.shade_mode = false;
                    }
                    self.sync_window_chrome(ctx);
                }
                UiAction::ToggleMiniEq => {
                    self.mini_show_eq = !self.mini_show_eq;
                    self.sync_window_chrome(ctx);
                }
                UiAction::ToggleMiniPl => {
                    self.mini_show_pl = !self.mini_show_pl;
                    self.sync_window_chrome(ctx);
                }
                UiAction::ToggleShadeMode => {
                    self.shade_mode = !self.shade_mode;
                    self.sync_window_chrome(ctx);
                }
                UiAction::ToggleAlwaysOnTop => {
                    self.settings.always_on_top = !self.settings.always_on_top;
                    self.persist_settings();
                    self.sync_window_chrome(ctx);
                }
                UiAction::UpdateYtDlp => {
                    if !matches!(self.ytdlp_status, YtDlpStatus::Updating) {
                        self.status_notice = None;
                        self.ytdlp_status = YtDlpStatus::Updating;
                        self.backend.send(BackendCommand::UpdateYtDlp);
                    }
                }
            }
        }
        self.platform.sync_media(self.queue.current(), &self.snapshot);
    }

    fn sync_window_chrome(&mut self, ctx: &egui::Context) {
        if self.mini_mode {
            let size = ui::mini_player::window_size(
                self.shade_mode,
                self.mini_show_eq,
                self.mini_show_pl,
            );
            let target = Vec2::from(size);
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Decorations(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::MinInnerSize(target));
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(target));
            ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(
                if self.settings.always_on_top {
                    egui::WindowLevel::AlwaysOnTop
                } else {
                    egui::WindowLevel::Normal
                },
            ));
            let needs_followup = ctx.input(|i| {
                let vp = i.viewport();
                let bad_state =
                    vp.maximized.unwrap_or(false) || vp.fullscreen.unwrap_or(false);
                let bad_size = vp.inner_rect.is_none_or(|r| {
                    (r.width() - size[0]).abs() > 2.0 || (r.height() - size[1]).abs() > 2.0
                });
                bad_state || bad_size
            });
            if needs_followup {
                self.pending_mini_resize = Some((size, 3));
                ctx.request_repaint();
            } else {
                self.pending_mini_resize = None;
            }
        } else {
            self.pending_mini_resize = None;
            ctx.send_viewport_cmd(egui::ViewportCommand::Decorations(true));
            ctx.send_viewport_cmd(egui::ViewportCommand::MinInnerSize(Vec2::from(
                theme::MAIN_MIN_SIZE,
            )));
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(Vec2::from(
                self.last_main_size,
            )));
            ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(
                egui::WindowLevel::Normal,
            ));
            if self.was_fullscreen_before_mini {
                ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(true));
            } else if self.was_maximized_before_mini {
                ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(true));
            }
            self.was_fullscreen_before_mini = false;
            self.was_maximized_before_mini = false;
        }
    }

    fn handle_shortcuts(&self, ctx: &egui::Context, actions: &mut Vec<UiAction>) {
        if ctx.wants_keyboard_input() {
            return;
        }
        ctx.input(|i| {
            if i.key_pressed(Key::Space) {
                actions.push(UiAction::TogglePlayPause);
            }
            if i.modifiers == Modifiers::COMMAND && i.key_pressed(Key::M) {
                actions.push(UiAction::ToggleMiniMode);
            }
            if i.modifiers == Modifiers::COMMAND && i.key_pressed(Key::ArrowRight) {
                actions.push(UiAction::NextTrack);
            }
            if i.modifiers == Modifiers::COMMAND && i.key_pressed(Key::ArrowLeft) {
                actions.push(UiAction::PreviousTrack);
            }
        });
    }

    fn draw_main_window(&mut self, ctx: &egui::Context, actions: &mut Vec<UiAction>) {
        let screen = ctx.screen_rect();
        let tier = theme::LayoutTier::from_width(screen.width());
        let queue_auto = screen.width() >= theme::BREAKPOINT_QUEUE_AUTO;
        let compact_height = screen.height() < theme::COMPACT_HEIGHT_THRESHOLD;

        if tier != self.last_tier {
            match tier {
                theme::LayoutTier::Compact => {
                    self.show_sidebar = false;
                    self.show_queue = false;
                }
                theme::LayoutTier::Standard => {
                    self.show_sidebar = true;
                    self.show_queue = queue_auto;
                }
                theme::LayoutTier::Wide => {
                    self.show_sidebar = true;
                    self.show_queue = true;
                }
            }
            self.last_tier = tier;
            self.last_queue_auto_open = queue_auto;
        } else if tier == theme::LayoutTier::Standard && queue_auto != self.last_queue_auto_open {
            self.show_queue = queue_auto;
            self.last_queue_auto_open = queue_auto;
        }

        // Top search / link bar
        egui::TopBottomPanel::top("top_bar")
            .frame(
                theme::panel_frame(theme::BG_SURFACE)
                    .inner_margin(Margin::symmetric(theme::SPACE_LG as i8, 10)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = theme::SPACE_SM;

                    if theme::icon_button(
                        ui,
                        Icon::Sidebar,
                        theme::TOPBAR_ICON_SIZE,
                        if self.show_sidebar {
                            IconBtnStyle::GhostAccent
                        } else {
                            IconBtnStyle::Ghost
                        },
                        "Toggle library sidebar",
                    )
                    .clicked()
                    {
                        actions.push(UiAction::ToggleSidebar);
                    }

                    if let Some(tex) = &self.wordmark_texture {
                        let tex_size = tex.size_vec2();
                        let display_w = if tex_size.y > 0.0 {
                            theme::TOPBAR_WORDMARK_HEIGHT * (tex_size.x / tex_size.y)
                        } else {
                            theme::TOPBAR_WORDMARK_HEIGHT
                        };
                        let display_size = Vec2::new(display_w, theme::TOPBAR_WORDMARK_HEIGHT);
                        ui.add(
                            egui::Image::from_texture((tex.id(), display_size))
                                .fit_to_exact_size(display_size)
                                .sense(Sense::empty()),
                        );
                    } else {
                        // Calm flat wordmark + accent dot fallback
                        theme::status_dot(ui, theme::ACCENT, 7.0);
                        ui.label(
                            RichText::new("ytfast")
                                .size(16.0)
                                .color(theme::TEXT_PRIMARY),
                        );
                    }
                    ui.add_space(theme::SPACE_SM);

                    let right_controls_w = if tier == theme::LayoutTier::Compact {
                        theme::TOPBAR_ICON_SIZE * 3.0 + theme::SPACE_SM * 3.0
                    } else {
                        theme::TOPBAR_SEARCH_BTN_WIDTH
                            + theme::TOPBAR_ICON_SIZE * 2.0
                            + theme::SPACE_SM * 3.0
                    };
                    let input_w =
                        (ui.available_width() - right_controls_w).max(theme::SEARCH_INPUT_MIN_WIDTH);
                    let resp = ui.add_sized(
                        [input_w, theme::TOPBAR_ICON_SIZE],
                        egui::TextEdit::singleline(&mut self.search_input)
                            .id(egui::Id::new(TOP_SEARCH_INPUT_ID))
                            .hint_text("Search YouTube or paste a link")
                            .vertical_align(Align::Center)
                            .margin(Margin::symmetric(10, 5)),
                    );
                    if resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                        actions.push(UiAction::SubmitQuery(self.search_input.clone()));
                    }

                    let search_clicked = if tier == theme::LayoutTier::Compact {
                        theme::icon_button(
                            ui,
                            Icon::Search,
                            theme::TOPBAR_ICON_SIZE,
                            IconBtnStyle::Secondary,
                            "Search",
                        )
                        .clicked()
                    } else {
                        theme::secondary_button(ui, "Search").clicked()
                    };
                    if search_clicked {
                        actions.push(UiAction::SubmitQuery(self.search_input.clone()));
                    }

                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = theme::SPACE_SM;

                        if theme::icon_button(
                            ui,
                            Icon::MiniMode,
                            theme::TOPBAR_ICON_SIZE,
                            IconBtnStyle::Secondary,
                            "Switch to Winamp mini-player (Ctrl+M)",
                        )
                        .clicked()
                        {
                            actions.push(UiAction::ToggleMiniMode);
                        }

                        if theme::icon_button(
                            ui,
                            Icon::Queue,
                            theme::TOPBAR_ICON_SIZE,
                            if self.show_queue {
                                IconBtnStyle::GhostAccent
                            } else {
                                IconBtnStyle::Ghost
                            },
                            "Toggle queue panel",
                        )
                        .clicked()
                        {
                            actions.push(UiAction::ToggleQueue);
                        }
                    });
                });

                if matches!(self.ytdlp_status, YtDlpStatus::Missing) {
                    ui.add_space(theme::SPACE_SM);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(theme::SPACE_SM, theme::SPACE_XS);
                        theme::status_dot(ui, theme::WARNING, 6.0);
                        ui.label(
                            RichText::new("yt-dlp is required to resolve YouTube audio streams")
                                .size(theme::TYPE_SMALL)
                                .color(theme::TEXT_SECONDARY),
                        );
                        if theme::secondary_button(ui, "Download yt-dlp")
                            .on_hover_text("Download official yt-dlp (SHA-256 verified)")
                            .clicked()
                        {
                            actions.push(UiAction::UpdateYtDlp);
                        }
                    });
                }
                let mut dismiss_notice = false;
                if let Some(notice) = &self.status_notice {
                    if let Some(exp) = notice.expires_at {
                        let now = Instant::now();
                        if exp <= now {
                            dismiss_notice = true;
                        } else {
                            ctx.request_repaint_after(exp - now);
                        }
                    }
                    if !dismiss_notice {
                        ui.add_space(theme::SPACE_XS);
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing =
                                Vec2::new(theme::SPACE_SM, theme::SPACE_XS);
                            let dot_color = if notice.is_success {
                                theme::SUCCESS
                            } else {
                                theme::WARNING
                            };
                            theme::status_dot(ui, dot_color, 6.0);
                            ui.label(
                                RichText::new(&notice.message)
                                    .size(theme::TYPE_SMALL)
                                    .color(theme::TEXT_SECONDARY),
                            );
                            if theme::icon_button(
                                ui,
                                Icon::Close,
                                20.0,
                                IconBtnStyle::Ghost,
                                "Dismiss",
                            )
                            .clicked()
                            {
                                dismiss_notice = true;
                            }
                        });
                    }
                }
                if dismiss_notice {
                    self.status_notice = None;
                }
            });

        // Bottom player bar (+ optional 10-band EQ drawer)
        egui::TopBottomPanel::bottom("player_bar")
            .frame(
                theme::panel_frame(theme::BG_SURFACE)
                    .inner_margin(Margin::symmetric(theme::SPACE_LG as i8, theme::SPACE_MD as i8)),
            )
            .show(ctx, |ui| {
                if self.show_eq {
                    ui::eq_panel::draw(
                        ui,
                        self.settings.eq,
                        &self.settings.custom_eq_presets,
                        &mut self.new_eq_preset_name,
                        compact_height,
                        actions,
                    );
                    ui.add_space(theme::SPACE_SM);
                    ui.separator();
                    ui.add_space(theme::SPACE_SM);
                }

                let current = self.queue.current();
                let avail_rect = ui.available_rect_before_wrap();
                let (full_rect, _) = ui.allocate_exact_size(
                    Vec2::new(avail_rect.width(), theme::PLAYER_BAR_HEIGHT),
                    Sense::hover(),
                );
                let total_w = full_rect.width();
                let compact_bar = total_w < theme::PLAYER_COMPACT_WIDTH;
                let gap = if compact_bar {
                    theme::SPACE_MD
                } else {
                    theme::SPACE_LG
                };
                let vol_w = if compact_bar {
                    theme::PLAYER_VOLUME_WIDTH_COMPACT
                } else {
                    theme::PLAYER_VOLUME_WIDTH
                };
                let right_min = theme::PLAYER_ICON_SIZE * 2.0 + theme::SPACE_SM * 2.0 + vol_w;
                let side_w = if compact_bar {
                    let max_side =
                        ((total_w - theme::PLAYER_CENTER_MIN_WIDTH - gap * 2.0) * 0.5)
                            .max(right_min);
                    (total_w * 0.25).clamp(right_min, max_side)
                } else {
                    (total_w * 0.28)
                        .clamp(theme::PLAYER_SIDE_MIN_WIDTH, theme::PLAYER_SIDE_MAX_WIDTH)
                };

                let left_rect = Rect::from_min_max(
                    full_rect.min,
                    Pos2::new(full_rect.left() + side_w, full_rect.max.y),
                );
                let right_rect = Rect::from_min_max(
                    Pos2::new(full_rect.right() - side_w, full_rect.min.y),
                    full_rect.max,
                );
                let center_rect = Rect::from_min_max(
                    Pos2::new((left_rect.right() + gap).min(right_rect.left()), full_rect.min.y),
                    Pos2::new((right_rect.left() - gap).max(left_rect.right()), full_rect.max.y),
                );

                // Left Zone: Favorite + Track Title / Artist (strictly clipped to side_w)
                ui.allocate_new_ui(
                    egui::UiBuilder::new()
                        .max_rect(left_rect)
                        .layout(egui::Layout::left_to_right(Align::Center)),
                    |ui| {
                        ui.set_clip_rect(left_rect.intersect(ui.clip_rect()));
                        ui.spacing_mut().item_spacing.x = theme::SPACE_SM;
                        if let Some(track) = current {
                            let liked = self.library.liked_ids.contains(&track.id);
                            if theme::icon_button(
                                ui,
                                if liked {
                                    Icon::HeartFilled
                                } else {
                                    Icon::Heart
                                },
                                theme::PLAYER_ICON_SIZE,
                                if liked {
                                    IconBtnStyle::GhostAccent
                                } else {
                                    IconBtnStyle::Ghost
                                },
                                if liked { "Unlike" } else { "Like" },
                            )
                            .clicked()
                            {
                                actions.push(UiAction::ToggleLike(track.clone()));
                            }
                            let text_w = ui.available_width().max(1.0);
                            ui.vertical(|ui| {
                                ui.set_width(text_w);
                                ui.set_max_width(text_w);
                                ui.spacing_mut().item_spacing.y = 2.0;
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&track.title)
                                            .size(theme::TYPE_BODY)
                                            .color(theme::TEXT_PRIMARY),
                                    )
                                    .truncate(),
                                )
                                .on_hover_text(&track.title);
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&track.channel)
                                            .size(theme::TYPE_SMALL)
                                            .color(theme::TEXT_MUTED),
                                    )
                                    .truncate(),
                                )
                                .on_hover_text(&track.channel);
                            });
                        } else {
                            ui.label(
                                RichText::new("Nothing playing")
                                    .size(theme::TYPE_SMALL)
                                    .color(theme::TEXT_MUTED),
                            );
                        }
                    },
                );

                // Center Zone: Transport Controls + Scrubber (mathematically dead-center)
                ui.allocate_new_ui(
                    egui::UiBuilder::new()
                        .max_rect(center_rect)
                        .layout(egui::Layout::top_down(Align::Center)),
                    |ui| {
                        ui.set_clip_rect(center_rect.intersect(ui.clip_rect()));
                        ui.spacing_mut().item_spacing.y = 4.0;

                        // Top row: Centered transport buttons
                        let transport_w =
                            theme::PLAYER_ICON_SIZE * 4.0 + 36.0 + theme::SPACE_SM * 4.0;
                        ui.allocate_ui_with_layout(
                            Vec2::new(transport_w, 36.0),
                            egui::Layout::left_to_right(Align::Center),
                            |ui| {
                                ui.spacing_mut().item_spacing.x = theme::SPACE_SM;

                                let radio_style = if self.queue.autoplay {
                                    IconBtnStyle::GhostAccent
                                } else {
                                    IconBtnStyle::Ghost
                                };
                                let radio_tip = if self.queue.autoplay {
                                    "Autoplay Radio: On"
                                } else {
                                    "Autoplay Radio: Off"
                                };
                                if theme::icon_button(
                                    ui,
                                    Icon::Radio,
                                    theme::PLAYER_ICON_SIZE,
                                    radio_style,
                                    radio_tip,
                                )
                                .clicked()
                                {
                                    actions.push(UiAction::ToggleAutoplay);
                                }

                                if theme::icon_button(
                                    ui,
                                    Icon::Prev,
                                    theme::PLAYER_ICON_SIZE,
                                    IconBtnStyle::Ghost,
                                    "Previous (Ctrl+Left)",
                                )
                                .clicked()
                                {
                                    actions.push(UiAction::PreviousTrack);
                                }

                                let play_icon = match self.snapshot.phase {
                                    PlaybackPhase::Playing => Icon::Pause,
                                    _ => Icon::Play,
                                };
                                let play_tip = match self.snapshot.phase {
                                    PlaybackPhase::Playing => "Pause (Space)",
                                    PlaybackPhase::Loading => "Loading...",
                                    _ => "Play (Space)",
                                };
                                if theme::icon_button(
                                    ui,
                                    play_icon,
                                    36.0,
                                    IconBtnStyle::PrimaryCircle,
                                    play_tip,
                                )
                                .clicked()
                                {
                                    actions.push(UiAction::TogglePlayPause);
                                }

                                if theme::icon_button(
                                    ui,
                                    Icon::Next,
                                    theme::PLAYER_ICON_SIZE,
                                    IconBtnStyle::Ghost,
                                    "Next (Ctrl+Right)",
                                )
                                .clicked()
                                {
                                    actions.push(UiAction::NextTrack);
                                }

                                let repeat_icon = match self.queue.repeat {
                                    RepeatMode::One => Icon::RepeatOne,
                                    _ => Icon::Repeat,
                                };
                                let repeat_style = if self.queue.repeat == RepeatMode::Off {
                                    IconBtnStyle::Ghost
                                } else {
                                    IconBtnStyle::GhostAccent
                                };
                                let repeat_tip = format!("Repeat: {}", self.queue.repeat.label());
                                if theme::icon_button(
                                    ui,
                                    repeat_icon,
                                    theme::PLAYER_ICON_SIZE,
                                    repeat_style,
                                    &repeat_tip,
                                )
                                .clicked()
                                {
                                    actions.push(UiAction::CycleRepeat);
                                }
                            },
                        );

                        // Bottom row: Scrubber + tabular mono timecodes centered in center_rect
                        let total = self
                            .snapshot
                            .duration_secs
                            .or_else(|| current.and_then(|t| t.duration_secs.map(|d| d as f64)))
                            .unwrap_or(1.0)
                            .max(1.0);
                        let pos = self.snapshot.position_secs.clamp(0.0, total);
                        let time_w = theme::PLAYER_TIMECODE_WIDTH;
                        let scrubber_row_w = center_rect
                            .width()
                            .clamp(160.0, theme::PLAYER_CENTER_MAX_WIDTH);
                        let scrubber_w =
                            (scrubber_row_w - time_w * 2.0 - theme::SPACE_SM * 2.0).max(60.0);

                        ui.allocate_ui_with_layout(
                            Vec2::new(scrubber_row_w, 18.0),
                            egui::Layout::left_to_right(Align::Center),
                            |ui| {
                                ui.spacing_mut().item_spacing.x = theme::SPACE_SM;
                                ui.add_sized(
                                    [time_w, 16.0],
                                    egui::Label::new(
                                        RichText::new(format_time(pos as u64))
                                            .font(FontId::monospace(11.0))
                                            .color(theme::TEXT_MUTED),
                                    ),
                                );
                                if let Some(target) = theme::scrubber(
                                    ui,
                                    ui.id().with("main_seek"),
                                    self.snapshot.position_secs,
                                    total,
                                    scrubber_w,
                                ) {
                                    actions.push(UiAction::Seek(target));
                                }
                                ui.add_sized(
                                    [time_w, 16.0],
                                    egui::Label::new(
                                        RichText::new(format_time(total as u64))
                                            .font(FontId::monospace(11.0))
                                            .color(theme::TEXT_MUTED),
                                    ),
                                );
                            },
                        );
                    },
                );

                // Right Zone: EQ + Mute + Volume Slider (anchored flush to right edge)
                ui.allocate_new_ui(
                    egui::UiBuilder::new()
                        .max_rect(right_rect)
                        .layout(egui::Layout::right_to_left(Align::Center)),
                    |ui| {
                        ui.set_clip_rect(right_rect.intersect(ui.clip_rect()));
                        ui.spacing_mut().item_spacing.x = theme::SPACE_SM;

                        let mut vol = self.snapshot.volume;
                        if theme::volume_slider(
                            ui,
                            ui.id().with("main_vol"),
                            &mut vol,
                            self.snapshot.muted,
                            vol_w,
                        ) {
                            actions.push(UiAction::SetVolume(vol));
                        }

                        let vol_icon = if self.snapshot.muted || self.snapshot.volume <= 0.001 {
                            Icon::VolumeMute
                        } else {
                            Icon::Volume
                        };
                        if theme::icon_button(
                            ui,
                            vol_icon,
                            theme::PLAYER_ICON_SIZE,
                            if self.snapshot.muted {
                                IconBtnStyle::GhostAccent
                            } else {
                                IconBtnStyle::Ghost
                            },
                            if self.snapshot.muted { "Unmute" } else { "Mute" },
                        )
                        .clicked()
                        {
                            actions.push(UiAction::ToggleMute);
                        }

                        let eq_active = self.show_eq || self.settings.eq.enabled;
                        if theme::icon_button(
                            ui,
                            Icon::Sliders,
                            theme::PLAYER_ICON_SIZE,
                            if eq_active {
                                IconBtnStyle::GhostAccent
                            } else {
                                IconBtnStyle::Ghost
                            },
                            if self.settings.eq.enabled {
                                "Equalizer (active)"
                            } else {
                                "Toggle 10-band equalizer"
                            },
                        )
                        .clicked()
                        {
                            actions.push(UiAction::ToggleEqPanel);
                        }
                    },
                );
            });

        // Left panel: Library & Local Playlists
        if self.show_sidebar {
            let (sb_default, sb_min) = if tier == theme::LayoutTier::Compact {
                (theme::SIDEBAR_COMPACT_WIDTH, theme::SIDEBAR_COMPACT_WIDTH)
            } else {
                (theme::SIDEBAR_DEFAULT_WIDTH, theme::SIDEBAR_MIN_WIDTH)
            };
            egui::SidePanel::left("library_sidebar")
                .frame(ui::theme::panel_frame(ui::theme::BG_DEEP))
                .resizable(true)
                .default_width(sb_default)
                .min_width(sb_min)
                .max_width(theme::SIDEBAR_MAX_WIDTH)
                .show(ctx, |ui| {
                    ui::sidebar::draw(
                        ui,
                        &self.active_view,
                        &self.library,
                        &mut self.new_playlist_name,
                        self.settings.close_to_tray,
                        &self.ytdlp_status,
                        self.ytdlp_up_to_date,
                        actions,
                    );
                });
        }

        // Right panel: Queue + Autoplay
        if self.show_queue {
            egui::SidePanel::right("queue_panel")
                .frame(theme::panel_frame(theme::BG_DEEP))
                .resizable(true)
                .default_width(theme::QUEUE_DEFAULT_WIDTH)
                .min_width(theme::QUEUE_MIN_WIDTH)
                .max_width(theme::QUEUE_MAX_WIDTH)
                .show(ctx, |ui| {
                    ui.spacing_mut().item_spacing.y = theme::SPACE_SM;

                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = theme::SPACE_XS;
                        ui.label(
                            RichText::new("Up next")
                                .size(theme::TYPE_SUBHEADING)
                                .color(theme::TEXT_PRIMARY),
                        );
                        ui.label(
                            RichText::new(self.queue.upcoming().len().to_string())
                                .font(FontId::monospace(theme::TYPE_MONO))
                                .color(theme::TEXT_MUTED),
                        );

                        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = theme::SPACE_XS;
                            if !self.queue.upcoming().is_empty()
                                && theme::ghost_button(ui, "Clear", false).clicked()
                            {
                                actions.push(UiAction::ClearQueue);
                            }
                            if theme::chip_button(ui, "Autoplay", self.queue.autoplay)
                                .on_hover_text(
                                    "Autoplay Radio Mix when queue drops to 3 or fewer tracks",
                                )
                                .clicked()
                            {
                                actions.push(UiAction::ToggleAutoplay);
                            }
                        });
                    });

                    ui.separator();

                    ScrollArea::vertical()
                        .id_salt("queue_scroll")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = theme::SPACE_XS;
                            if self.queue.upcoming().is_empty() {
                                ui.add_space(theme::SPACE_SM);
                                if self.autoplay_fetch_in_flight {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = theme::SPACE_SM;
                                        ui.spinner();
                                        ui.label(
                                            RichText::new("Loading Radio Mix...")
                                                .size(theme::TYPE_SMALL)
                                                .color(theme::TEXT_MUTED),
                                        );
                                    });
                                } else {
                                    ui.label(
                                        RichText::new("Queue is empty")
                                            .size(theme::TYPE_SMALL)
                                            .color(theme::TEXT_MUTED),
                                    );
                                }
                                return;
                            }
                            for (idx, track) in self.queue.upcoming().iter().enumerate() {
                                let (clicked_row, clicked_remove) = queue_row(ui, idx, track);
                                if clicked_remove {
                                    actions.push(UiAction::RemoveFromQueue(idx));
                                } else if clicked_row {
                                    actions.push(UiAction::JumpToQueue(idx));
                                }
                            }
                        });
                });
        }

        // Central panel: Search / Liked / History / Local Playlist (zero-clone slice borrow)
        let (heading, count, tracks, local_pl_id): (&str, Option<usize>, &[Track], Option<i64>) =
            match self.active_view {
                ActiveView::Search => {
                    let c = if self.search_tracks.is_empty() {
                        None
                    } else {
                        Some(self.search_tracks.len())
                    };
                    (self.search_title.as_str(), c, &self.search_tracks, None)
                }
                ActiveView::Liked => (
                    "Liked songs",
                    Some(self.library.liked.len()),
                    &self.library.liked,
                    None,
                ),
                ActiveView::History => (
                    "Recent history",
                    Some(self.library.history.len()),
                    &self.library.history,
                    None,
                ),
                ActiveView::LocalPlaylist(id) => {
                    let name = self
                        .library
                        .playlists
                        .iter()
                        .find(|p| p.id == id)
                        .map(|p| p.name.as_str())
                        .unwrap_or("Playlist");
                    (
                        name,
                        Some(self.active_local_playlist_tracks.len()),
                        &self.active_local_playlist_tracks,
                        Some(id),
                    )
                }
            };

        let h_margin = match tier {
            theme::LayoutTier::Compact => theme::SPACE_MD,
            theme::LayoutTier::Standard => theme::SPACE_LG,
            theme::LayoutTier::Wide => theme::SPACE_XL,
        };

        egui::CentralPanel::default()
            .frame(
                theme::panel_frame(theme::BG_BASE)
                    .inner_margin(Margin::symmetric(h_margin as i8, theme::SPACE_LG as i8)),
            )
            .show(ctx, |ui| {
                let avail_w = ui.available_width();
                let avail_h = ui.available_height();
                let content_w = avail_w.min(theme::CENTRAL_MAX_CONTENT_WIDTH);
                let side_pad = ((avail_w - content_w) * 0.5).max(0.0);

                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    if side_pad > 0.5 {
                        ui.add_space(side_pad);
                    }
                    ui.allocate_ui_with_layout(
                        Vec2::new(content_w, avail_h),
                        egui::Layout::top_down(Align::LEFT),
                        |ui| {
                            ui.spacing_mut().item_spacing.y = theme::SPACE_MD;

                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = theme::SPACE_SM;
                                let save_w = if self.active_view == ActiveView::Search
                                    && self.imported_playlist.is_some()
                                {
                                    132.0
                                } else {
                                    0.0
                                };
                                let badge_w = if count.is_some() { 40.0 } else { 0.0 };
                                let spinner_w =
                                    if self.loading_search && self.active_view == ActiveView::Search
                                    {
                                        24.0
                                    } else {
                                        0.0
                                    };
                                let heading_w = (ui.available_width() - save_w - badge_w - spinner_w)
                                    .max(80.0);

                                ui.scope(|ui| {
                                    ui.set_max_width(heading_w);
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(heading)
                                                .size(theme::TYPE_HEADING)
                                                .color(theme::TEXT_PRIMARY),
                                        )
                                        .truncate(),
                                    )
                                    .on_hover_text(heading);
                                });

                                if let Some(n) = count {
                                    ui.label(
                                        RichText::new(format!("{n}"))
                                            .font(FontId::monospace(theme::TYPE_MONO))
                                            .color(theme::TEXT_MUTED),
                                    );
                                }
                                if self.loading_search && self.active_view == ActiveView::Search {
                                    ui.spinner();
                                }
                                if self.active_view == ActiveView::Search
                                    && self.imported_playlist.is_some()
                                {
                                    ui.with_layout(
                                        egui::Layout::right_to_left(Align::Center),
                                        |ui| {
                                            if theme::primary_button(ui, "Save to library")
                                                .on_hover_text(
                                                    "Save this YouTube playlist to your local SQLite library",
                                                )
                                                .clicked()
                                            {
                                                actions.push(UiAction::SaveImportedPlaylist);
                                            }
                                        },
                                    );
                                }
                            });

                            ui.separator();

                            ScrollArea::vertical()
                                .id_salt("tracks_scroll")
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    ui.spacing_mut().item_spacing.y = theme::SPACE_XS;

                                    if tracks.is_empty() && !self.loading_search {
                                        ui.add_space(theme::SPACE_XL);
                                        match self.active_view {
                                            ActiveView::Search => {
                                                ui.label(
                                                    RichText::new(
                                                        "Search for a track above or paste any YouTube video or playlist link",
                                                    )
                                                    .size(theme::TYPE_BODY)
                                                    .color(theme::TEXT_SECONDARY),
                                                );
                                                ui.add_space(theme::SPACE_SM);
                                                ui.horizontal_wrapped(|ui| {
                                                    ui.spacing_mut().item_spacing.x = 6.0;
                                                    ui.label(
                                                        RichText::new("Global shortcuts")
                                                            .size(theme::TYPE_SMALL)
                                                            .color(theme::TEXT_MUTED),
                                                    );
                                                    theme::keycap(ui, "Ctrl+Alt+Space");
                                                    ui.label(
                                                        RichText::new("Play")
                                                            .size(theme::TYPE_SMALL)
                                                            .color(theme::TEXT_MUTED),
                                                    );
                                                    theme::keycap(ui, "Ctrl+Alt+←/→");
                                                    ui.label(
                                                        RichText::new("Skip")
                                                            .size(theme::TYPE_SMALL)
                                                            .color(theme::TEXT_MUTED),
                                                    );
                                                    theme::keycap(ui, "Ctrl+Alt+↑/↓");
                                                    ui.label(
                                                        RichText::new("Volume")
                                                            .size(theme::TYPE_SMALL)
                                                            .color(theme::TEXT_MUTED),
                                                    );
                                                });
                                            }
                                            ActiveView::Liked => {
                                                ui.label(
                                                    RichText::new(
                                                        "No liked songs yet — click the heart on any track to save it here",
                                                    )
                                                    .size(theme::TYPE_BODY)
                                                    .color(theme::TEXT_MUTED),
                                                );
                                            }
                                            ActiveView::History => {
                                                ui.label(
                                                    RichText::new("Tracks you play will appear here")
                                                        .size(theme::TYPE_BODY)
                                                        .color(theme::TEXT_MUTED),
                                                );
                                            }
                                            ActiveView::LocalPlaylist(_) => {
                                                ui.label(
                                                    RichText::new(
                                                        "This playlist is empty — add tracks from Search or Liked songs",
                                                    )
                                                    .size(theme::TYPE_BODY)
                                                    .color(theme::TEXT_MUTED),
                                                );
                                            }
                                        }
                                        return;
                                    }

                                    let current_id = self.queue.current().map(|t| t.id.as_str());
                                    let play_as_single_seed = self.active_view == ActiveView::Search
                                        && self.imported_playlist.is_none();
                                    for (idx, track) in tracks.iter().enumerate() {
                                        let is_playing = current_id == Some(track.id.as_str());
                                        let is_liked = self.library.liked_ids.contains(&track.id);
                                        draw_track_row(
                                            ui,
                                            idx,
                                            track,
                                            tracks,
                                            play_as_single_seed,
                                            is_playing,
                                            is_liked,
                                            local_pl_id,
                                            &self.library.playlists,
                                            actions,
                                        );
                                    }
                                });
                        },
                    );
                });
            });
    }
}

impl eframe::App for YtFastApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Intercept window close (X) and minimize to System Tray (no SW_HIDE -> 0% CPU/GPU).
        if !self.window_hidden
            && ctx.input(|i| i.viewport().close_requested())
            && self.settings.close_to_tray
            && self.platform.has_tray()
            && !self.force_quit
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
            hide_to_tray_native(self.platform.main_hwnd());
            self.window_hidden = true;
            self.pending_mini_resize = None;
            self.backend.set_ui_visible(false);
            self.backend.set_visualizer_active(false);
        }

        self.drain_backend_events();

        let mut actions = Vec::new();
        self.drain_platform_events(ctx, &mut actions);

        let minimized = ctx.input(|i| i.viewport().minimized.unwrap_or(false));
        let ui_visible = !self.window_hidden && !minimized;
        if ui_visible && !self.was_visible {
            // Pull fresh audio progress immediately when restored from tray or taskbar.
            self.snapshot = self.backend.latest_audio_snapshot();
        }
        self.was_visible = ui_visible;

        if ui_visible {
            self.handle_shortcuts(ctx, &mut actions);

            if self.mini_mode {
                if let Some((target_size, retries_left)) = self.pending_mini_resize {
                    let settled = ctx.input(|i| {
                        let vp = i.viewport();
                        !vp.maximized.unwrap_or(false)
                            && !vp.fullscreen.unwrap_or(false)
                            && vp.inner_rect.is_some_and(|r| {
                                (r.width() - target_size[0]).abs() <= 2.0
                                    && (r.height() - target_size[1]).abs() <= 2.0
                            })
                    });
                    if settled || retries_left == 0 {
                        self.pending_mini_resize = None;
                    } else {
                        let target = Vec2::from(target_size);
                        ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
                        ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(false));
                        ctx.send_viewport_cmd(egui::ViewportCommand::MinInnerSize(target));
                        ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(target));
                        self.pending_mini_resize = Some((target_size, retries_left - 1));
                        ctx.request_repaint();
                    }
                }
                let vis = self.backend.spectrum().snapshot();
                ui::mini_player::draw(
                    ctx,
                    self.queue.current(),
                    self.queue.upcoming(),
                    &self.snapshot,
                    vis,
                    self.settings.visualizer_mode,
                    self.settings.eq,
                    self.shade_mode,
                    self.settings.always_on_top,
                    self.mini_show_eq,
                    self.mini_show_pl,
                    &mut actions,
                );
            } else {
                self.pending_mini_resize = None;
                let (inner_rect, is_max, is_fs) = ctx.input(|i| {
                    let vp = i.viewport();
                    (
                        vp.inner_rect,
                        vp.maximized.unwrap_or(false),
                        vp.fullscreen.unwrap_or(false),
                    )
                });
                self.last_main_maximized = is_max;
                self.last_main_fullscreen = is_fs;
                if !is_max
                    && !is_fs
                    && let Some(rect) = inner_rect
                    && rect.width() >= theme::MAIN_MIN_SIZE[0]
                    && rect.height() >= theme::MAIN_MIN_SIZE[1]
                {
                    self.last_main_size = [rect.width(), rect.height()];
                }
                self.draw_main_window(ctx, &mut actions);
            }
        }

        if !actions.is_empty() {
            self.apply_actions(ctx, actions);
        }

        // Sync visibility & visualizer flags after actions so audio/FFT gating takes effect immediately.
        let ui_visible = !self.window_hidden && !minimized;
        let vis_active = ui_visible
            && self.mini_mode
            && self.settings.visualizer_mode != VisualizerMode::Off
            && self.snapshot.phase == PlaybackPhase::Playing;
        self.backend.set_ui_visible(ui_visible);
        self.backend.set_visualizer_active(vis_active);

        // Repaint at ~30 FPS strictly when the mini-player visualizer is visible and playing.
        // Hidden/minimized windows do 0 repaints/sec (0% GPU); main window uses ~4 FPS snapshots.
        if vis_active {
            ctx.request_repaint_after(Duration::from_millis(33));
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        tracing::info!("on_exit called, shutting down platform handles");
        self.persist_settings();
        self.platform.shutdown();
    }
}

/// Compact 46px hoverable queue row with click-to-jump and hover-revealed remove button.
fn queue_row(ui: &mut Ui, idx: usize, track: &Track) -> (bool, bool) {
    let width = ui.available_width();
    let (rect, row_resp) = ui.allocate_exact_size(Vec2::new(width, 46.0), Sense::click());

    let rem_rect = Rect::from_center_size(
        Pos2::new(rect.right() - 16.0, rect.center().y),
        Vec2::splat(22.0),
    );
    let pointer_in_row = ui.rect_contains_pointer(rect);
    let rem_id = ui.id().with(("queue_rem", idx));

    let rem_resp = if pointer_in_row {
        Some(
            ui.interact(rem_rect, rem_id, Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text("Remove from queue"),
        )
    } else {
        None
    };

    let rem_hovered = rem_resp.as_ref().is_some_and(|r| r.hovered());
    let rem_clicked = rem_resp.as_ref().is_some_and(|r| r.clicked());
    let row_resp = row_resp.on_hover_cursor(CursorIcon::PointingHand);
    let row_clicked = row_resp.clicked() && !rem_clicked;

    if ui.is_rect_visible(rect) {
        let hover_t = ui
            .ctx()
            .animate_bool(row_resp.id.with("hover"), pointer_in_row);
        let rem_hover_t = ui.ctx().animate_bool(rem_id.with("hover"), rem_hovered);
        let painter = ui.painter();

        if hover_t > 0.01 {
            let bg = theme::lerp_color(Color32::TRANSPARENT, theme::BG_HOVER, hover_t * 0.65);
            painter.rect_filled(rect, CornerRadius::same(theme::RADIUS_MD), bg);
        }

        // Leading slot: quiet queue index at rest, play icon on hover.
        let lead_center = Pos2::new(rect.left() + 16.0, rect.center().y);
        if hover_t > 0.35 {
            theme::paint_icon(
                painter,
                Rect::from_center_size(lead_center, Vec2::splat(11.0)),
                Icon::Play,
                theme::TEXT_PRIMARY,
            );
        } else {
            painter.text(
                lead_center,
                Align2::CENTER_CENTER,
                format!("{:02}", idx + 1),
                FontId::monospace(10.5),
                theme::TEXT_MUTED,
            );
        }

        // Right slot: hover-revealed close button.
        let right_reserved = if hover_t > 0.35 {
            if rem_hover_t > 0.01 {
                let bg =
                    theme::lerp_color(Color32::TRANSPARENT, theme::DANGER_SUBTLE, rem_hover_t);
                painter.rect_filled(rem_rect, CornerRadius::same(theme::RADIUS_SM), bg);
            }
            let x_col = theme::lerp_color(theme::TEXT_MUTED, theme::DANGER, rem_hover_t);
            theme::paint_icon(
                painter,
                Rect::from_center_size(rem_rect.center(), Vec2::splat(10.0)),
                Icon::Close,
                x_col,
            );
            32.0
        } else {
            10.0
        };

        let text_left = rect.left() + 30.0;
        let max_w = (rect.right() - right_reserved - text_left).max(20.0);
        theme::paint_truncated_text(
            painter,
            Pos2::new(text_left, rect.center().y - 8.0),
            Align::Center,
            &track.title,
            FontId::proportional(13.0),
            theme::TEXT_PRIMARY,
            max_w,
        );
        theme::paint_truncated_text(
            painter,
            Pos2::new(text_left, rect.center().y + 9.0),
            Align::Center,
            &format!("{} · {}", track.channel, track.display_duration()),
            FontId::proportional(11.0),
            theme::TEXT_MUTED,
            max_w,
        );
    }

    (row_clicked, rem_clicked)
}

/// Studio-clean track row with no separator clutter, subtle active accent bar,
/// tabular index/duration, and calm action controls.
#[allow(clippy::too_many_arguments)]
fn draw_track_row(
    ui: &mut Ui,
    idx: usize,
    track: &Track,
    tracks: &[Track],
    play_as_single_seed: bool,
    is_playing: bool,
    is_liked: bool,
    local_pl_id: Option<i64>,
    playlists: &[PlaylistSummary],
    actions: &mut Vec<UiAction>,
) {
    let row_id = ui.id().with(("track_row", idx, &track.id));
    let prev_hovered = ui.ctx().data(|d| d.get_temp::<bool>(row_id).unwrap_or(false));
    let hover_t = ui.ctx().animate_bool(row_id.with("anim"), prev_hovered);

    let bg = if is_playing {
        theme::BG_RAISED
    } else if hover_t > 0.01 {
        theme::lerp_color(Color32::TRANSPARENT, theme::BG_SURFACE, hover_t)
    } else {
        Color32::TRANSPARENT
    };

    let stroke = if is_playing {
        Stroke::new(1.0_f32, theme::BORDER_SUBTLE)
    } else {
        Stroke::NONE
    };

    let resp = egui::Frame::new()
        .fill(bg)
        .stroke(stroke)
        .corner_radius(CornerRadius::same(theme::RADIUS_MD))
        .inner_margin(Margin::symmetric(10, 6))
        .show(ui, |ui| {
            let compact_row = ui.available_width() < theme::TRACK_ROW_COMPACT_WIDTH;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = theme::SPACE_SM;

                // Index or Play button column (fixed 28px)
                let (idx_rect, idx_resp) =
                    ui.allocate_exact_size(Vec2::splat(28.0), Sense::click());
                let idx_resp = idx_resp
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_text("Play track");
                let show_play = is_playing || prev_hovered || idx_resp.hovered();
                if show_play {
                    let icon_col = if is_playing {
                        theme::ACCENT
                    } else {
                        theme::TEXT_PRIMARY
                    };
                    theme::paint_icon(
                        ui.painter(),
                        Rect::from_center_size(idx_rect.center(), Vec2::splat(13.0)),
                        Icon::Play,
                        icon_col,
                    );
                } else {
                    ui.painter().text(
                        idx_rect.center(),
                        Align2::CENTER_CENTER,
                        format!("{:02}", idx + 1),
                        FontId::monospace(theme::TYPE_MONO),
                        theme::TEXT_MUTED,
                    );
                }
                if idx_resp.clicked() {
                    if play_as_single_seed {
                        actions.push(UiAction::PlaySeedTrack(track.clone()));
                    } else {
                        actions.push(UiAction::PlayFromList {
                            tracks: tracks.to_vec(),
                            index: idx,
                        });
                    }
                }

                // Like heart button
                if theme::icon_button(
                    ui,
                    if is_liked {
                        Icon::HeartFilled
                    } else {
                        Icon::Heart
                    },
                    26.0,
                    if is_liked {
                        IconBtnStyle::GhostAccent
                    } else {
                        IconBtnStyle::Ghost
                    },
                    if is_liked { "Unlike" } else { "Like" },
                )
                .clicked()
                {
                    actions.push(UiAction::ToggleLike(track.clone()));
                }

                // Right-aligned metadata & actions
                let right_w = if compact_row {
                    theme::TRACK_DURATION_WIDTH + 24.0 + theme::SPACE_SM * 2.0
                } else {
                    theme::TRACK_DURATION_WIDTH
                        + 56.0
                        + 64.0
                        + 28.0
                        + if playlists.is_empty() { 0.0 } else { 48.0 }
                        + if local_pl_id.is_some() { 28.0 } else { 0.0 }
                        + 24.0
                };
                let title_w = (ui.available_width() - right_w).max(60.0);

                ui.allocate_ui_with_layout(
                    Vec2::new(title_w, 36.0),
                    egui::Layout::top_down(Align::LEFT),
                    |ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        let title_resp = ui
                            .add(
                                egui::Label::new(
                                    RichText::new(&track.title)
                                        .size(theme::TYPE_BODY)
                                        .color(theme::TEXT_PRIMARY),
                                )
                                .truncate()
                                .sense(Sense::click()),
                            )
                            .on_hover_cursor(CursorIcon::PointingHand)
                            .on_hover_text(&track.title);
                        if title_resp.double_clicked() {
                            if play_as_single_seed {
                                actions.push(UiAction::PlaySeedTrack(track.clone()));
                            } else {
                                actions.push(UiAction::PlayFromList {
                                    tracks: tracks.to_vec(),
                                    index: idx,
                                });
                            }
                        }
                        title_resp.context_menu(|ui| {
                            if ui.button("Start Radio").clicked() {
                                actions.push(UiAction::StartRadio(track.clone()));
                                ui.close_menu();
                            }
                            if ui.button("Play next").clicked() {
                                actions.push(UiAction::PlayNext(track.clone()));
                                ui.close_menu();
                            }
                            if ui.button("Add to queue").clicked() {
                                actions.push(UiAction::Enqueue(track.clone()));
                                ui.close_menu();
                            }
                        });
                        ui.add(
                            egui::Label::new(
                                RichText::new(&track.channel)
                                    .size(theme::TYPE_SMALL)
                                    .color(theme::TEXT_MUTED),
                            )
                            .truncate(),
                        );
                    },
                );

                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;

                    // Tabular mono duration pinned to right edge
                    ui.add_sized(
                        [theme::TRACK_DURATION_WIDTH, 20.0],
                        egui::Label::new(
                            RichText::new(track.display_duration())
                                .font(FontId::monospace(theme::TYPE_MONO))
                                .color(theme::TEXT_MUTED),
                        ),
                    );

                    if compact_row {
                        let more_resp = theme::icon_button(
                            ui,
                            Icon::More,
                            24.0,
                            IconBtnStyle::Ghost,
                            "Track actions",
                        );
                        let popup_id = row_id.with("more_popup");
                        if more_resp.clicked() {
                            ui.memory_mut(|m| m.toggle_popup(popup_id));
                        }
                        egui::popup_below_widget(
                            ui,
                            popup_id,
                            &more_resp,
                            PopupCloseBehavior::CloseOnClickOutside,
                            |ui| {
                                ui.set_min_width(150.0);
                                if ui.button("Start Radio").clicked() {
                                    actions.push(UiAction::StartRadio(track.clone()));
                                    ui.memory_mut(|m| m.close_popup());
                                }
                                if ui.button("Play next").clicked() {
                                    actions.push(UiAction::PlayNext(track.clone()));
                                    ui.memory_mut(|m| m.close_popup());
                                }
                                if ui.button("Add to queue").clicked() {
                                    actions.push(UiAction::Enqueue(track.clone()));
                                    ui.memory_mut(|m| m.close_popup());
                                }
                                if !playlists.is_empty() {
                                    ui.menu_button("Add to playlist", |ui| {
                                        for pl in playlists {
                                            if ui.button(&pl.name).clicked() {
                                                actions.push(UiAction::AddTrackToPlaylist {
                                                    playlist_id: pl.id,
                                                    track: track.clone(),
                                                });
                                                ui.close_menu();
                                                ui.memory_mut(|m| m.close_popup());
                                            }
                                        }
                                    });
                                }
                                if let Some(pl_id) = local_pl_id
                                    && ui.button("Remove from playlist").clicked()
                                {
                                    actions.push(UiAction::RemoveTrackFromPlaylist {
                                        playlist_id: pl_id,
                                        index: idx,
                                    });
                                    ui.memory_mut(|m| m.close_popup());
                                }
                            },
                        );
                    } else {
                        if let Some(pl_id) = local_pl_id
                            && theme::icon_button(
                                ui,
                                Icon::Close,
                                24.0,
                                IconBtnStyle::Ghost,
                                "Remove from playlist",
                            )
                            .clicked()
                        {
                            actions.push(UiAction::RemoveTrackFromPlaylist {
                                playlist_id: pl_id,
                                index: idx,
                            });
                        }

                        if !playlists.is_empty() {
                            ui.menu_button(
                                RichText::new("+PL")
                                    .size(theme::TYPE_SMALL)
                                    .color(theme::TEXT_SECONDARY),
                                |ui| {
                                    for pl in playlists {
                                        if ui.button(&pl.name).clicked() {
                                            actions.push(UiAction::AddTrackToPlaylist {
                                                playlist_id: pl.id,
                                                track: track.clone(),
                                            });
                                            ui.close_menu();
                                        }
                                    }
                                },
                            );
                        }

                        if theme::ghost_button(ui, "Queue", false)
                            .on_hover_text("Add to end of queue")
                            .clicked()
                        {
                            actions.push(UiAction::Enqueue(track.clone()));
                        }

                        if theme::ghost_button(ui, "Next", false)
                            .on_hover_text("Play next")
                            .clicked()
                        {
                            actions.push(UiAction::PlayNext(track.clone()));
                        }

                        if theme::icon_button(
                            ui,
                            Icon::Radio,
                            24.0,
                            IconBtnStyle::Ghost,
                            "Start Radio Mix",
                        )
                        .clicked()
                        {
                            actions.push(UiAction::StartRadio(track.clone()));
                        }
                    }
                });
            });
        })
        .response;

    // Subtle 2.5px leading accent indicator bar on the currently playing track.
    if is_playing && ui.is_rect_visible(resp.rect) {
        let bar = Rect::from_min_max(
            Pos2::new(resp.rect.left() + 2.0, resp.rect.top() + 10.0),
            Pos2::new(resp.rect.left() + 4.5, resp.rect.bottom() - 10.0),
        );
        ui.painter().rect_filled(bar, 2.0, theme::ACCENT);
    }

    let now_hovered = ui.rect_contains_pointer(resp.rect);
    ui.ctx().data_mut(|d| d.insert_temp(row_id, now_hovered));
}
