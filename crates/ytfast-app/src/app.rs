use std::time::Duration;

use egui::{
    Align, Align2, Color32, CornerRadius, CursorIcon, FontId, Key, Margin, Modifiers, Pos2, Rect,
    RichText, ScrollArea, Sense, Stroke, Ui, Vec2,
};
use ytfast_audio::{AudioCommand, AudioEvent};
use ytfast_core::{
    CustomEqPreset, LibrarySnapshot, PlayQueue, PlaybackPhase, PlaybackSnapshot, PlaylistSummary,
    RepeatMode, Settings, Track, VisualizerMode, model::format_time, parse_youtube_link,
};
use ytfast_youtube::YtDlpStatus;

use crate::backend::{Backend, BackendCommand, BackendEvent};
use crate::platform::{
    PlatformEvent, PlatformHost, hide_to_tray_native, restore_from_tray_native,
};
use crate::ui::theme::{self, Icon, IconBtnStyle};
use crate::ui::{self, ActiveView, UiAction};

const MAIN_WINDOW_SIZE: [f32; 2] = [1140.0, 680.0];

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
    status_notice: Option<String>,
    ytdlp_status: YtDlpStatus,
    generation: u64,
    expired_retry_video_id: Option<String>,
    autoplay_seeded_for: Option<String>,
    show_eq: bool,
    mini_mode: bool,
    mini_show_eq: bool,
    mini_show_pl: bool,
    shade_mode: bool,
    window_hidden: bool,
    was_visible: bool,
    force_quit: bool,
}

impl YtFastApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        ui::apply_theme(&cc.egui_ctx);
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
            generation: 0,
            expired_retry_video_id: None,
            autoplay_seeded_for: None,
            show_eq: false,
            mini_mode: false,
            mini_show_eq: false,
            mini_show_pl: false,
            shade_mode: false,
            window_hidden: false,
            was_visible: true,
            force_quit: false,
        }
    }

    fn persist_settings(&self) {
        self.backend
            .send(BackendCommand::SaveSettings(self.settings.clone()));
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
                    self.search_title = format!("Search: \"{query}\" ({} tracks)", tracks.len());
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
                    self.search_title = format!("Playlist: {title} ({} tracks)", tracks.len());
                    self.imported_playlist = Some((title, source_url));
                    self.active_view = ActiveView::Search;
                    if let Some(first) = self.queue.replace_with_list(tracks.clone(), 0) {
                        self.start_playback(first, None, false);
                    }
                    self.search_tracks = tracks;
                    self.status_notice = None;
                }
                BackendEvent::TrackMetadata { generation, track } => {
                    if generation == self.generation {
                        if self.queue.current().map(|t| t.id.as_str()) != Some(track.id.as_str()) {
                            self.queue.play_now(track.clone());
                        }
                        self.backend.send(BackendCommand::RecordPlay(track.clone()));
                        self.maybe_fetch_autoplay(&track.id);
                        self.prefetch_upcoming();
                    }
                }
                BackendEvent::RelatedLoaded { seed_id, tracks } => {
                    if self.queue.autoplay
                        && self.queue.current().map(|t| t.id.as_str()) == Some(seed_id.as_str())
                    {
                        self.queue.append_autoplay_tracks(tracks);
                        self.prefetch_upcoming();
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
                    if matches!(status, YtDlpStatus::Installed { managed: true, .. })
                        && matches!(self.ytdlp_status, YtDlpStatus::Updating)
                    {
                        self.status_notice =
                            Some("yt-dlp downloaded and SHA-256 verified.".to_owned());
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
                            self.prefetch_upcoming();
                        }
                    }
                    AudioEvent::TrackFinished { generation, .. } => {
                        if generation == self.generation {
                            if let Some(next) = self.queue.advance(false) {
                                self.start_playback(next, None, false);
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
                                self.status_notice =
                                    Some("Stream returned 403 after refresh.".to_owned());
                            } else {
                                self.expired_retry_video_id = Some(video_id);
                                self.status_notice =
                                    Some("Stream URL expired, refreshing...".to_owned());
                                self.start_playback(curr, Some(position_secs), true);
                            }
                        }
                    }
                    AudioEvent::Error {
                        generation,
                        message,
                    } => {
                        if generation == self.generation {
                            self.status_notice = Some(message);
                        }
                    }
                },
                BackendEvent::Error(msg) => {
                    self.loading_search = false;
                    self.status_notice = Some(msg);
                }
            }
        }
        self.platform.sync_media(self.queue.current(), &self.snapshot);
    }

    fn start_playback(&mut self, track: Track, start_secs: Option<f64>, force_refresh: bool) {
        self.generation += 1;
        self.snapshot.phase = PlaybackPhase::Loading;
        self.snapshot.position_secs = start_secs.unwrap_or(0.0);
        self.snapshot.duration_secs = track.duration_secs.map(|d| d as f64);
        self.status_notice = None;
        if !force_refresh {
            self.expired_retry_video_id = None;
        }

        let track_id = track.id.clone();
        self.backend.send(BackendCommand::PlayTrack {
            generation: self.generation,
            track,
            start_secs,
            force_refresh,
        });
        self.maybe_fetch_autoplay(&track_id);
        self.platform.sync_media(self.queue.current(), &self.snapshot);
    }

    fn maybe_fetch_autoplay(&mut self, current_id: &str) {
        if !self.queue.autoplay || !self.queue.upcoming().is_empty() {
            return;
        }
        if self.autoplay_seeded_for.as_deref() == Some(current_id) {
            return;
        }
        self.autoplay_seeded_for = Some(current_id.to_owned());
        self.backend
            .send(BackendCommand::FetchRelated(current_id.to_owned()));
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
                        self.backend.send(BackendCommand::OpenLink {
                            generation: self.generation,
                            link,
                        });
                    } else {
                        self.loading_search = true;
                        self.backend.send(BackendCommand::Search(q));
                    }
                }
                UiAction::PlayFromList { tracks, index } => {
                    if let Some(first) = self.queue.replace_with_list(tracks, index) {
                        self.start_playback(first, None, false);
                    }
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
                        self.prefetch_upcoming();
                    }
                }
                UiAction::ClearQueue => {
                    self.queue.clear_upcoming();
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
                        self.status_notice = Some("Saved playlist to local library.".to_owned());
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
                    self.snapshot.phase = PlaybackPhase::Stopped;
                    self.snapshot.position_secs = 0.0;
                    self.backend.send(BackendCommand::Audio(AudioCommand::Stop));
                }
                UiAction::NextTrack => {
                    if let Some(next) = self.queue.advance(true) {
                        self.start_playback(next, None, false);
                    }
                }
                UiAction::PreviousTrack => {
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
                    if self.queue.autoplay {
                        if let Some(id) = self.queue.current().map(|t| t.id.clone()) {
                            self.maybe_fetch_autoplay(&id);
                        }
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
                UiAction::ToggleMiniMode => {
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
                        self.backend.send(BackendCommand::UpdateYtDlp);
                    }
                }
            }
        }
        self.platform.sync_media(self.queue.current(), &self.snapshot);
    }

    fn sync_window_chrome(&self, ctx: &egui::Context) {
        if self.mini_mode {
            let size = ui::mini_player::window_size(
                self.shade_mode,
                self.mini_show_eq,
                self.mini_show_pl,
            );
            ctx.send_viewport_cmd(egui::ViewportCommand::Decorations(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(Vec2::from(size)));
            ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(
                if self.settings.always_on_top {
                    egui::WindowLevel::AlwaysOnTop
                } else {
                    egui::WindowLevel::Normal
                },
            ));
        } else {
            ctx.send_viewport_cmd(egui::ViewportCommand::Decorations(true));
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(Vec2::from(
                MAIN_WINDOW_SIZE,
            )));
            ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(
                egui::WindowLevel::Normal,
            ));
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
        // Top search / link bar
        egui::TopBottomPanel::top("top_bar")
            .frame(
                theme::panel_frame(theme::BG_SURFACE)
                    .inner_margin(Margin::symmetric(theme::SPACE_LG as i8, 10)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = theme::SPACE_SM;

                    // Calm flat wordmark + accent dot
                    theme::status_dot(ui, theme::ACCENT, 7.0);
                    ui.label(
                        RichText::new("ytfast")
                            .size(16.0)
                            .color(theme::TEXT_PRIMARY),
                    );
                    ui.add_space(theme::SPACE_MD);

                    let right_controls_w = 186.0;
                    let input_w = (ui.available_width() - right_controls_w).max(160.0);
                    let resp = ui.add_sized(
                        [input_w, 30.0],
                        egui::TextEdit::singleline(&mut self.search_input)
                            .hint_text("Search YouTube or paste a link")
                            .vertical_align(Align::Center)
                            .margin(Margin::symmetric(10, 5)),
                    );
                    if resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                        actions.push(UiAction::SubmitQuery(self.search_input.clone()));
                    }

                    if theme::secondary_button(ui, "Search").clicked() {
                        actions.push(UiAction::SubmitQuery(self.search_input.clone()));
                    }

                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        if theme::icon_button(
                            ui,
                            Icon::MiniMode,
                            30.0,
                            IconBtnStyle::Secondary,
                            "Switch to Winamp mini-player (Ctrl+M)",
                        )
                        .clicked()
                        {
                            actions.push(UiAction::ToggleMiniMode);
                        }
                    });
                });

                if matches!(self.ytdlp_status, YtDlpStatus::Missing) {
                    ui.add_space(theme::SPACE_SM);
                    ui.horizontal(|ui| {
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
                if let Some(err) = &self.status_notice {
                    ui.add_space(theme::SPACE_XS);
                    ui.horizontal(|ui| {
                        theme::status_dot(ui, theme::WARNING, 6.0);
                        ui.label(
                            RichText::new(err)
                                .size(theme::TYPE_SMALL)
                                .color(theme::TEXT_SECONDARY),
                        );
                    });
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
                        actions,
                    );
                    ui.add_space(theme::SPACE_SM);
                    ui.separator();
                    ui.add_space(theme::SPACE_SM);
                }

                let current = self.queue.current().cloned();
                let avail_w = ui.available_width();
                let side_w = (avail_w * 0.27).clamp(180.0, 290.0);
                let center_w = (avail_w - side_w * 2.0 - theme::SPACE_LG * 2.0).max(220.0);

                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = theme::SPACE_LG;

                    // Left: Now playing track + Like icon
                    ui.allocate_ui_with_layout(
                        Vec2::new(side_w, 54.0),
                        egui::Layout::left_to_right(Align::Center),
                        |ui| {
                            ui.spacing_mut().item_spacing.x = theme::SPACE_SM;
                            if let Some(track) = &current {
                                let liked = self.library.liked_ids.contains(&track.id);
                                if theme::icon_button(
                                    ui,
                                    if liked {
                                        Icon::HeartFilled
                                    } else {
                                        Icon::Heart
                                    },
                                    28.0,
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
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = 2.0;
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&track.title)
                                                .size(theme::TYPE_BODY)
                                                .color(theme::TEXT_PRIMARY),
                                        )
                                        .truncate(),
                                    );
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&track.channel)
                                                .size(theme::TYPE_SMALL)
                                                .color(theme::TEXT_MUTED),
                                        )
                                        .truncate(),
                                    );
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

                    // Center: Prominent Play/Pause transport + full-width scrubber
                    ui.allocate_ui_with_layout(
                        Vec2::new(center_w, 54.0),
                        egui::Layout::top_down(Align::Center),
                        |ui| {
                            ui.spacing_mut().item_spacing.y = 4.0;

                            // Centered transport buttons
                            let transport_w = 28.0 + 36.0 + 28.0 + 28.0 + theme::SPACE_SM * 3.0;
                            ui.allocate_ui_with_layout(
                                Vec2::new(transport_w, 36.0),
                                egui::Layout::left_to_right(Align::Center),
                                |ui| {
                                    ui.spacing_mut().item_spacing.x = theme::SPACE_SM;

                                    if theme::icon_button(
                                        ui,
                                        Icon::Prev,
                                        28.0,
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
                                        28.0,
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
                                    let repeat_tip =
                                        format!("Repeat: {}", self.queue.repeat.label());
                                    if theme::icon_button(
                                        ui,
                                        repeat_icon,
                                        28.0,
                                        repeat_style,
                                        &repeat_tip,
                                    )
                                    .clicked()
                                    {
                                        actions.push(UiAction::CycleRepeat);
                                    }
                                },
                            );

                            // Scrubber + tabular mono timecodes
                            let total = self
                                .snapshot
                                .duration_secs
                                .or_else(|| {
                                    current
                                        .as_ref()
                                        .and_then(|t| t.duration_secs.map(|d| d as f64))
                                })
                                .unwrap_or(1.0)
                                .max(1.0);
                            let pos = self.snapshot.position_secs.clamp(0.0, total);
                            let time_w = 40.0;
                            let scrubber_w =
                                (center_w - time_w * 2.0 - theme::SPACE_SM * 2.0).max(80.0);

                            ui.horizontal(|ui| {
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
                            });
                        },
                    );

                    // Right: EQ toggle + Mute icon + Sleek volume slider
                    ui.allocate_ui_with_layout(
                        Vec2::new(side_w, 54.0),
                        egui::Layout::right_to_left(Align::Center),
                        |ui| {
                            ui.spacing_mut().item_spacing.x = theme::SPACE_SM;

                            let mut vol = self.snapshot.volume;
                            if theme::volume_slider(
                                ui,
                                ui.id().with("main_vol"),
                                &mut vol,
                                self.snapshot.muted,
                                92.0,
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
                                28.0,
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
                                28.0,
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
            });

        // Left panel: Library & Local Playlists
        egui::SidePanel::left("library_sidebar")
            .frame(ui::theme::panel_frame(ui::theme::BG_DEEP))
            .resizable(true)
            .default_width(ui::theme::SIDEBAR_DEFAULT_WIDTH)
            .min_width(ui::theme::SIDEBAR_MIN_WIDTH)
            .max_width(320.0)
            .show(ctx, |ui| {
                ui::sidebar::draw(
                    ui,
                    &self.active_view,
                    &self.library,
                    &mut self.new_playlist_name,
                    self.settings.close_to_tray,
                    &self.ytdlp_status,
                    actions,
                );
            });

        // Right panel: Queue + Autoplay
        egui::SidePanel::right("queue_panel")
            .frame(theme::panel_frame(theme::BG_DEEP))
            .resizable(true)
            .default_width(theme::QUEUE_DEFAULT_WIDTH)
            .min_width(theme::QUEUE_MIN_WIDTH)
            .max_width(360.0)
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = theme::SPACE_SM;

                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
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
                            .on_hover_text("Automatically queue related tracks")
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
                            ui.label(
                                RichText::new("Queue is empty")
                                    .size(theme::TYPE_SMALL)
                                    .color(theme::TEXT_MUTED),
                            );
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

        // Central panel: Search / Liked / History / Local Playlist
        let (heading, count, tracks, local_pl_id): (String, Option<usize>, Vec<Track>, Option<i64>) =
            match self.active_view {
                ActiveView::Search => {
                    let c = if self.search_tracks.is_empty() {
                        None
                    } else {
                        Some(self.search_tracks.len())
                    };
                    (self.search_title.clone(), c, self.search_tracks.clone(), None)
                }
                ActiveView::Liked => (
                    "Liked songs".to_owned(),
                    Some(self.library.liked.len()),
                    self.library.liked.clone(),
                    None,
                ),
                ActiveView::History => (
                    "Recent history".to_owned(),
                    Some(self.library.history.len()),
                    self.library.history.clone(),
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
                        name.to_owned(),
                        Some(self.active_local_playlist_tracks.len()),
                        self.active_local_playlist_tracks.clone(),
                        Some(id),
                    )
                }
            };

        egui::CentralPanel::default()
            .frame(
                theme::panel_frame(theme::BG_BASE)
                    .inner_margin(Margin::symmetric(theme::SPACE_XL as i8, theme::SPACE_LG as i8)),
            )
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = theme::SPACE_MD;

                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = theme::SPACE_SM;
                    ui.label(
                        RichText::new(&heading)
                            .size(theme::TYPE_HEADING)
                            .color(theme::TEXT_PRIMARY),
                    );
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
                    if self.active_view == ActiveView::Search && self.imported_playlist.is_some() {
                        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                            if theme::primary_button(ui, "Save to library")
                                .on_hover_text(
                                    "Save this YouTube playlist to your local SQLite library",
                                )
                                .clicked()
                            {
                                actions.push(UiAction::SaveImportedPlaylist);
                            }
                        });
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
                        for (idx, track) in tracks.iter().enumerate() {
                            let is_playing = current_id == Some(track.id.as_str());
                            let is_liked = self.library.liked_ids.contains(&track.id);
                            draw_track_row(
                                ui,
                                idx,
                                track,
                                &tracks,
                                is_playing,
                                is_liked,
                                local_pl_id,
                                &self.library.playlists,
                                actions,
                            );
                        }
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
        let clip = Rect::from_min_max(
            Pos2::new(text_left, rect.top()),
            Pos2::new(text_left + max_w, rect.bottom()),
        );
        let clipped = painter.with_clip_rect(clip);
        clipped.text(
            Pos2::new(text_left, rect.center().y - 8.0),
            Align2::LEFT_CENTER,
            &track.title,
            FontId::proportional(13.0),
            theme::TEXT_PRIMARY,
        );
        clipped.text(
            Pos2::new(text_left, rect.center().y + 9.0),
            Align2::LEFT_CENTER,
            format!("{} · {}", track.channel, track.display_duration()),
            FontId::proportional(11.0),
            theme::TEXT_MUTED,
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
                    actions.push(UiAction::PlayFromList {
                        tracks: tracks.to_vec(),
                        index: idx,
                    });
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
                let right_w = 196.0
                    + if playlists.is_empty() { 0.0 } else { 44.0 }
                    + if local_pl_id.is_some() { 30.0 } else { 0.0 };
                let title_w = (ui.available_width() - right_w).max(120.0);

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
                            .on_hover_cursor(CursorIcon::PointingHand);
                        if title_resp.double_clicked() {
                            actions.push(UiAction::PlayFromList {
                                tracks: tracks.to_vec(),
                                index: idx,
                            });
                        }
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
                        [46.0, 20.0],
                        egui::Label::new(
                            RichText::new(track.display_duration())
                                .font(FontId::monospace(theme::TYPE_MONO))
                                .color(theme::TEXT_MUTED),
                        ),
                    );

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
