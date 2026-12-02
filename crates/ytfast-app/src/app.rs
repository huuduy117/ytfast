use std::time::Duration;

use egui::{Color32, Key, Modifiers, RichText, ScrollArea, Slider, Vec2};
use ytfast_audio::{AudioCommand, AudioEvent};
use ytfast_core::{
    CustomEqPreset, LibrarySnapshot, PlayQueue, PlaybackPhase, PlaybackSnapshot, Settings, Track,
    VisualizerMode, model::format_time, parse_youtube_link,
};
use ytfast_youtube::YtDlpStatus;

use crate::backend::{Backend, BackendCommand, BackendEvent};
use crate::platform::{PlatformEvent, PlatformHost, show_window_native};
use crate::ui::{self, ACCENT, ActiveView, BG_SURFACE, TEXT_MUTED, UiAction, WINAMP_GREEN};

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
    prefetched_id: Option<String>,
    autoplay_seeded_for: Option<String>,
    show_eq: bool,
    mini_mode: bool,
    mini_show_eq: bool,
    mini_show_pl: bool,
    shade_mode: bool,
    window_hidden: bool,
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
            prefetched_id: None,
            autoplay_seeded_for: None,
            show_eq: false,
            mini_mode: false,
            mini_show_eq: false,
            mini_show_pl: false,
            shade_mode: false,
            window_hidden: false,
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
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                    show_window_native(self.platform.main_hwnd());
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
                        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                        show_window_native(self.platform.main_hwnd());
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
                    }
                }
                BackendEvent::RelatedLoaded { seed_id, tracks } => {
                    if self.queue.autoplay
                        && self.queue.current().map(|t| t.id.as_str()) == Some(seed_id.as_str())
                    {
                        self.queue.append_autoplay_tracks(tracks);
                        self.maybe_prefetch_next();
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
                        self.maybe_prefetch_next();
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
                        if generation == self.generation {
                            if let Some(curr) = self.queue.current().cloned() {
                                if curr.id == video_id {
                                    self.status_notice =
                                        Some("Stream URL expired, refreshing...".to_owned());
                                    self.start_playback(curr, Some(position_secs), true);
                                }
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
        self.prefetched_id = None;

        let track_id = track.id.clone();
        self.backend.send(BackendCommand::PlayTrack {
            generation: self.generation,
            track,
            start_secs,
            force_refresh,
        });
        self.maybe_fetch_autoplay(&track_id);
        self.maybe_prefetch_next();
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

    fn maybe_prefetch_next(&mut self) {
        let Some(next) = self.queue.peek_next() else {
            return;
        };
        if self.prefetched_id.as_deref() == Some(next.id.as_str()) {
            return;
        }
        let should_prefetch = match self.snapshot.duration_secs {
            Some(dur) if dur > 0.0 => (dur - self.snapshot.position_secs) <= 25.0,
            _ => self.snapshot.position_secs >= 10.0,
        };
        if should_prefetch {
            self.prefetched_id = Some(next.id.clone());
            self.backend.send(BackendCommand::Prefetch(next.id.clone()));
        }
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
                UiAction::PlayNext(track) => self.queue.play_next(track),
                UiAction::Enqueue(track) => self.queue.enqueue(track),
                UiAction::JumpToQueue(idx) => {
                    if let Some(track) = self.queue.jump_to_upcoming(idx) {
                        self.start_playback(track, None, false);
                    }
                }
                UiAction::RemoveFromQueue(idx) => {
                    self.queue.remove_upcoming(idx);
                }
                UiAction::ClearQueue => self.queue.clear_upcoming(),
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
            .frame(egui::Frame::new().fill(BG_SURFACE).inner_margin(10.0))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("ytfast").strong().size(17.0).color(ACCENT));
                    ui.add_space(8.0);

                    let resp = ui.add_sized(
                        [ui.available_width() - 250.0, 28.0],
                        egui::TextEdit::singleline(&mut self.search_input)
                            .hint_text("Search YouTube or paste a video / playlist URL..."),
                    );
                    if resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                        actions.push(UiAction::SubmitQuery(self.search_input.clone()));
                    }
                    if ui.button("Search / Play").clicked() {
                        actions.push(UiAction::SubmitQuery(self.search_input.clone()));
                    }
                    if ui
                        .button("Winamp Mini")
                        .on_hover_text("Switch to Winamp-style Mini-Player (Ctrl+M)")
                        .clicked()
                    {
                        actions.push(UiAction::ToggleMiniMode);
                    }
                });
                if matches!(self.ytdlp_status, YtDlpStatus::Missing) {
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("yt-dlp is required to resolve YouTube audio streams.")
                                .color(Color32::from_rgb(255, 190, 120)),
                        );
                        if ui.small_button("Download yt-dlp (SHA-256 verified)").clicked() {
                            actions.push(UiAction::UpdateYtDlp);
                        }
                    });
                }
                if let Some(err) = &self.status_notice {
                    ui.add_space(4.0);
                    ui.label(RichText::new(err).color(Color32::from_rgb(255, 160, 120)));
                }
            });

        // Bottom player bar (+ optional 10-band EQ drawer)
        egui::TopBottomPanel::bottom("player_bar")
            .frame(egui::Frame::new().fill(BG_SURFACE).inner_margin(10.0))
            .show(ctx, |ui| {
                if self.show_eq {
                    ui::eq_panel::draw(
                        ui,
                        self.settings.eq,
                        &self.settings.custom_eq_presets,
                        &mut self.new_eq_preset_name,
                        actions,
                    );
                    ui.separator();
                }

                let current = self.queue.current().cloned();
                ui.horizontal(|ui| {
                    // Left: track title & channel + Like button
                    ui.allocate_ui(Vec2::new(280.0, 42.0), |ui| {
                        ui.horizontal(|ui| {
                            if let Some(track) = &current {
                                let liked = self.library.liked_ids.contains(&track.id);
                                let heart = if liked {
                                    RichText::new("♥").color(ACCENT)
                                } else {
                                    RichText::new("♡").color(TEXT_MUTED)
                                };
                                if ui.small_button(heart).on_hover_text("Like / Unlike").clicked() {
                                    actions.push(UiAction::ToggleLike(track.clone()));
                                }
                                ui.vertical(|ui| {
                                    ui.add(
                                        egui::Label::new(RichText::new(&track.title).strong())
                                            .truncate(),
                                    );
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&track.channel)
                                                .size(11.5)
                                                .color(TEXT_MUTED),
                                        )
                                        .truncate(),
                                    );
                                });
                            } else {
                                ui.label(RichText::new("Nothing playing").color(TEXT_MUTED));
                            }
                        });
                    });

                    // Center: transport + seek
                    ui.vertical_centered(|ui| {
                        ui.horizontal(|ui| {
                            if ui.button("|<").clicked() {
                                actions.push(UiAction::PreviousTrack);
                            }
                            let play_text = match self.snapshot.phase {
                                PlaybackPhase::Playing => "Pause",
                                PlaybackPhase::Loading => "...",
                                _ => "Play",
                            };
                            if ui.button(play_text).clicked() {
                                actions.push(UiAction::TogglePlayPause);
                            }
                            if ui.button(">|").clicked() {
                                actions.push(UiAction::NextTrack);
                            }
                            if ui
                                .small_button(format!("Repeat: {}", self.queue.repeat.label()))
                                .clicked()
                            {
                                actions.push(UiAction::CycleRepeat);
                            }
                        });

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
                        let mut pos = self.snapshot.position_secs.clamp(0.0, total);
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format_time(pos as u64))
                                    .monospace()
                                    .size(11.0)
                                    .color(TEXT_MUTED),
                            );
                            let resp = ui.add_sized(
                                [320.0, 16.0],
                                Slider::new(&mut pos, 0.0..=total)
                                    .show_value(false)
                                    .trailing_fill(true),
                            );
                            if resp.drag_stopped() || (resp.changed() && !resp.dragged()) {
                                actions.push(UiAction::Seek(pos));
                            }
                            ui.label(
                                RichText::new(format_time(total as u64))
                                    .monospace()
                                    .size(11.0)
                                    .color(TEXT_MUTED),
                            );
                        });
                    });

                    // Right: EQ & Volume
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let mut vol = self.snapshot.volume;
                        if ui
                            .add_sized(
                                [90.0, 18.0],
                                Slider::new(&mut vol, 0.0..=1.0).show_value(false),
                            )
                            .changed()
                        {
                            actions.push(UiAction::SetVolume(vol));
                        }
                        let mute_lbl = if self.snapshot.muted { "Muted" } else { "Vol" };
                        if ui.small_button(mute_lbl).clicked() {
                            actions.push(UiAction::ToggleMute);
                        }
                        let eq_lbl = if self.settings.eq.enabled {
                            RichText::new("EQ ON").color(WINAMP_GREEN)
                        } else {
                            RichText::new("EQ")
                        };
                        if ui.button(eq_lbl).clicked() {
                            actions.push(UiAction::ToggleEqPanel);
                        }
                    });
                });
            });

        // Left panel: Library & Local Playlists
        egui::SidePanel::left("library_sidebar")
            .resizable(true)
            .default_width(215.0)
            .min_width(180.0)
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
            .resizable(true)
            .default_width(265.0)
            .min_width(210.0)
            .show(ctx, |ui| {
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.heading("Up Next");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("Clear").clicked() {
                            actions.push(UiAction::ClearQueue);
                        }
                        let mut autoplay = self.queue.autoplay;
                        if ui.checkbox(&mut autoplay, "Autoplay").changed() {
                            actions.push(UiAction::ToggleAutoplay);
                        }
                    });
                });
                ui.separator();

                ScrollArea::vertical().id_salt("queue_scroll").show(ui, |ui| {
                    if self.queue.upcoming().is_empty() {
                        ui.label(RichText::new("Queue is empty").color(TEXT_MUTED));
                    }
                    for (idx, track) in self.queue.upcoming().iter().enumerate() {
                        ui.horizontal(|ui| {
                            if ui.small_button(">").on_hover_text("Play now").clicked() {
                                actions.push(UiAction::JumpToQueue(idx));
                            }
                            ui.vertical(|ui| {
                                ui.add(egui::Label::new(&track.title).truncate());
                                ui.label(
                                    RichText::new(format!(
                                        "{} · {}",
                                        track.channel,
                                        track.display_duration()
                                    ))
                                    .size(10.5)
                                    .color(TEXT_MUTED),
                                );
                            });
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui.small_button("x").clicked() {
                                        actions.push(UiAction::RemoveFromQueue(idx));
                                    }
                                },
                            );
                        });
                        ui.separator();
                    }
                });
            });

        // Central panel: Search / Liked / History / Local Playlist
        let (heading, tracks, local_pl_id): (String, Vec<Track>, Option<i64>) =
            match self.active_view {
                ActiveView::Search => (self.search_title.clone(), self.search_tracks.clone(), None),
                ActiveView::Liked => (
                    format!("Liked Songs ({})", self.library.liked.len()),
                    self.library.liked.clone(),
                    None,
                ),
                ActiveView::History => (
                    format!("Recent History ({})", self.library.history.len()),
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
                        format!("{name} ({})", self.active_local_playlist_tracks.len()),
                        self.active_local_playlist_tracks.clone(),
                        Some(id),
                    )
                }
            };

        egui::CentralPanel::default().show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.heading(&heading);
                if self.loading_search && self.active_view == ActiveView::Search {
                    ui.spinner();
                }
                if self.active_view == ActiveView::Search && self.imported_playlist.is_some() {
                    if ui
                        .button("Save to Library")
                        .on_hover_text("Save this YouTube playlist to your local SQLite library")
                        .clicked()
                    {
                        actions.push(UiAction::SaveImportedPlaylist);
                    }
                }
            });
            ui.separator();

            ScrollArea::vertical()
                .id_salt("tracks_scroll")
                .show(ui, |ui| {
                    if tracks.is_empty() && !self.loading_search {
                        ui.add_space(24.0);
                        let empty_msg = match self.active_view {
                            ActiveView::Search => {
                                "Type a song name above or paste any YouTube / YouTube Music URL.\n\
                                 Global gaming hotkeys: Ctrl+Alt + Space (Play/Pause), Left/Right (Skip), Up/Down (Volume)."
                            }
                            ActiveView::Liked => "No liked songs yet. Click ♡ on any track.",
                            ActiveView::History => "Songs you play will appear here automatically.",
                            ActiveView::LocalPlaylist(_) => {
                                "This playlist is empty. Click +PL on any search result to add songs."
                            }
                        };
                        ui.label(RichText::new(empty_msg).color(TEXT_MUTED));
                        return;
                    }

                    let current_id = self.queue.current().map(|t| t.id.as_str());
                    for (idx, track) in tracks.iter().enumerate() {
                        let is_playing = current_id == Some(track.id.as_str());
                        let is_liked = self.library.liked_ids.contains(&track.id);
                        ui.horizontal(|ui| {
                            if ui.button(if is_playing { "*" } else { ">" }).clicked() {
                                actions.push(UiAction::PlayFromList {
                                    tracks: tracks.clone(),
                                    index: idx,
                                });
                            }
                            let heart = if is_liked {
                                RichText::new("♥").color(ACCENT)
                            } else {
                                RichText::new("♡").color(TEXT_MUTED)
                            };
                            if ui.small_button(heart).clicked() {
                                actions.push(UiAction::ToggleLike(track.clone()));
                            }
                            ui.vertical(|ui| {
                                let title = if is_playing {
                                    RichText::new(&track.title).strong().color(WINAMP_GREEN)
                                } else {
                                    RichText::new(&track.title).strong()
                                };
                                ui.add(egui::Label::new(title).truncate());
                                ui.label(
                                    RichText::new(format!(
                                        "{} · {}",
                                        track.channel,
                                        track.display_duration()
                                    ))
                                    .size(11.0)
                                    .color(TEXT_MUTED),
                                );
                            });
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if let Some(pl_id) = local_pl_id {
                                        if ui
                                            .small_button("x")
                                            .on_hover_text("Remove from playlist")
                                            .clicked()
                                        {
                                            actions.push(UiAction::RemoveTrackFromPlaylist {
                                                playlist_id: pl_id,
                                                index: idx,
                                            });
                                        }
                                    }
                                    if !self.library.playlists.is_empty() {
                                        ui.menu_button("+PL", |ui| {
                                            for pl in &self.library.playlists {
                                                if ui.button(&pl.name).clicked() {
                                                    actions.push(UiAction::AddTrackToPlaylist {
                                                        playlist_id: pl.id,
                                                        track: track.clone(),
                                                    });
                                                    ui.close_menu();
                                                }
                                            }
                                        });
                                    }
                                    if ui
                                        .small_button("+Q")
                                        .on_hover_text("Add to end of queue")
                                        .clicked()
                                    {
                                        actions.push(UiAction::Enqueue(track.clone()));
                                    }
                                    if ui
                                        .small_button("Next")
                                        .on_hover_text("Play next")
                                        .clicked()
                                    {
                                        actions.push(UiAction::PlayNext(track.clone()));
                                    }
                                },
                            );
                        });
                        ui.separator();
                    }
                });
        });
    }
}

impl eframe::App for YtFastApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Intercept window close (X) and hide to System Tray for 0% GPU while gaming.
        if ctx.input(|i| i.viewport().close_requested())
            && self.settings.close_to_tray
            && self.platform.has_tray()
            && !self.force_quit
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            self.window_hidden = true;
        }

        self.drain_backend_events();

        let mut actions = Vec::new();
        self.drain_platform_events(ctx, &mut actions);
        if !self.window_hidden {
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
                // Repaint ~30fps only while actively playing and visualizer is enabled.
                if self.snapshot.phase == PlaybackPhase::Playing
                    && self.settings.visualizer_mode != VisualizerMode::Off
                {
                    ctx.request_repaint_after(Duration::from_millis(33));
                }
            } else {
                self.draw_main_window(ctx, &mut actions);
            }
        }

        if !actions.is_empty() {
            self.apply_actions(ctx, actions);
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        tracing::info!("on_exit called, shutting down platform handles");
        self.persist_settings();
        self.platform.shutdown();
    }
}
