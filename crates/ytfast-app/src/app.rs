use std::time::Duration;

use egui::{Color32, Key, Modifiers, RichText, ScrollArea, Slider, Vec2};
use ytfast_audio::{AudioCommand, AudioEvent};
use ytfast_core::{
    EqSettings, PlayQueue, PlaybackPhase, PlaybackSnapshot, Track, model::format_time,
    parse_youtube_link,
};

use crate::backend::{Backend, BackendCommand, BackendEvent};
use crate::ui::{self, ACCENT, BG_SURFACE, TEXT_MUTED, UiAction, WINAMP_GREEN};

const MAIN_WINDOW_SIZE: [f32; 2] = [1020.0, 660.0];

pub struct YtFastApp {
    backend: Backend,
    queue: PlayQueue,
    snapshot: PlaybackSnapshot,
    eq: EqSettings,
    search_input: String,
    active_list_title: String,
    displayed_tracks: Vec<Track>,
    loading_search: bool,
    status_notice: Option<String>,
    generation: u64,
    prefetched_id: Option<String>,
    autoplay_seeded_for: Option<String>,
    show_eq: bool,
    mini_mode: bool,
    shade_mode: bool,
    always_on_top: bool,
}

impl YtFastApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        ui::apply_theme(&cc.egui_ctx);
        let backend = Backend::start(cc.egui_ctx.clone()).expect("failed to start ytfast backend");

        Self {
            backend,
            queue: PlayQueue::default(),
            snapshot: PlaybackSnapshot {
                volume: 0.8,
                ..Default::default()
            },
            eq: EqSettings::default(),
            search_input: String::new(),
            active_list_title: "Search YouTube or paste a video / playlist link".to_owned(),
            displayed_tracks: Vec::new(),
            loading_search: false,
            status_notice: None,
            generation: 0,
            prefetched_id: None,
            autoplay_seeded_for: None,
            show_eq: false,
            mini_mode: false,
            shade_mode: false,
            always_on_top: false,
        }
    }

    fn drain_backend_events(&mut self) {
        for event in self.backend.poll_events() {
            match event {
                BackendEvent::SearchResults { query, tracks } => {
                    self.loading_search = false;
                    self.active_list_title = format!("Search: \"{query}\" ({} tracks)", tracks.len());
                    self.displayed_tracks = tracks;
                    self.status_notice = None;
                }
                BackendEvent::PlaylistLoaded { title, tracks } => {
                    self.loading_search = false;
                    self.active_list_title = format!("Playlist: {title} ({} tracks)", tracks.len());
                    if let Some(first) = self.queue.replace_with_list(tracks.clone(), 0) {
                        self.start_playback(first, None, false);
                    }
                    self.displayed_tracks = tracks;
                    self.status_notice = None;
                }
                BackendEvent::TrackMetadata { generation, track } => {
                    if generation == self.generation {
                        if self.queue.current().map(|t| t.id.as_str()) != Some(track.id.as_str()) {
                            self.queue.play_now(track.clone());
                        }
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
                UiAction::SubmitQuery(raw) => {
                    let q = raw.trim().to_owned();
                    if q.is_empty() {
                        continue;
                    }
                    self.status_notice = None;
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
                }
                UiAction::Enqueue(track) => {
                    self.queue.enqueue(track);
                }
                UiAction::JumpToQueue(idx) => {
                    if let Some(track) = self.queue.jump_to_upcoming(idx) {
                        self.start_playback(track, None, false);
                    }
                }
                UiAction::RemoveFromQueue(idx) => {
                    self.queue.remove_upcoming(idx);
                }
                UiAction::ClearQueue => {
                    self.queue.clear_upcoming();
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
                    self.snapshot.volume = vol.clamp(0.0, 1.0);
                    self.backend
                        .send(BackendCommand::Audio(AudioCommand::SetVolume(
                            self.snapshot.volume,
                        )));
                }
                UiAction::ToggleMute => {
                    self.snapshot.muted = !self.snapshot.muted;
                    self.backend
                        .send(BackendCommand::Audio(AudioCommand::SetMuted(
                            self.snapshot.muted,
                        )));
                }
                UiAction::CycleRepeat => {
                    self.queue.repeat = self.queue.repeat.cycle();
                }
                UiAction::ToggleAutoplay => {
                    self.queue.autoplay = !self.queue.autoplay;
                    if self.queue.autoplay {
                        if let Some(id) = self.queue.current().map(|t| t.id.clone()) {
                            self.maybe_fetch_autoplay(&id);
                        }
                    }
                }
                UiAction::UpdateEq(settings) => {
                    self.eq = settings.clamped();
                    self.backend
                        .send(BackendCommand::Audio(AudioCommand::SetEq(self.eq)));
                }
                UiAction::ApplyEqPreset(preset) => {
                    self.eq.apply_preset(preset);
                    self.backend
                        .send(BackendCommand::Audio(AudioCommand::SetEq(self.eq)));
                }
                UiAction::ToggleEqPanel => {
                    self.show_eq = !self.show_eq;
                }
                UiAction::ToggleMiniMode => {
                    self.mini_mode = !self.mini_mode;
                    if !self.mini_mode {
                        self.shade_mode = false;
                    }
                    self.sync_window_chrome(ctx);
                }
                UiAction::ToggleShadeMode => {
                    self.shade_mode = !self.shade_mode;
                    self.sync_window_chrome(ctx);
                }
                UiAction::ToggleAlwaysOnTop => {
                    self.always_on_top = !self.always_on_top;
                    self.sync_window_chrome(ctx);
                }
            }
        }
    }

    fn sync_window_chrome(&self, ctx: &egui::Context) {
        if self.mini_mode {
            let size = if self.shade_mode {
                ui::mini_player::MINI_SHADE_SIZE
            } else {
                ui::mini_player::MINI_FULL_SIZE
            };
            ctx.send_viewport_cmd(egui::ViewportCommand::Decorations(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(Vec2::from(size)));
            ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(if self.always_on_top {
                egui::WindowLevel::AlwaysOnTop
            } else {
                egui::WindowLevel::Normal
            }));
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
                if let Some(err) = &self.status_notice {
                    ui.add_space(4.0);
                    ui.label(RichText::new(err).color(Color32::from_rgb(255, 130, 120)));
                }
            });

        // Bottom player bar (+ optional 10-band EQ drawer)
        egui::TopBottomPanel::bottom("player_bar")
            .frame(egui::Frame::new().fill(BG_SURFACE).inner_margin(10.0))
            .show(ctx, |ui| {
                if self.show_eq {
                    ui::eq_panel::draw(ui, self.eq, actions);
                    ui.separator();
                }

                let current = self.queue.current();
                ui.horizontal(|ui| {
                    // Left: track title & channel
                    ui.allocate_ui(Vec2::new(260.0, 40.0), |ui| {
                        ui.vertical(|ui| {
                            if let Some(track) = current {
                                ui.add(
                                    egui::Label::new(RichText::new(&track.title).strong())
                                        .truncate(),
                                );
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&track.channel).size(11.5).color(TEXT_MUTED),
                                    )
                                    .truncate(),
                                );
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
                            .or_else(|| current.and_then(|t| t.duration_secs.map(|d| d as f64)))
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
                            .add_sized([90.0, 18.0], Slider::new(&mut vol, 0.0..=1.0).show_value(false))
                            .changed()
                        {
                            actions.push(UiAction::SetVolume(vol));
                        }
                        let mute_lbl = if self.snapshot.muted { "Muted" } else { "Vol" };
                        if ui.small_button(mute_lbl).clicked() {
                            actions.push(UiAction::ToggleMute);
                        }
                        let eq_lbl = if self.eq.enabled {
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

        // Right panel: Queue + Autoplay
        egui::SidePanel::right("queue_panel")
            .resizable(true)
            .default_width(280.0)
            .min_width(220.0)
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

        // Central panel: Search results / Playlist tracks
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.heading(&self.active_list_title);
                if self.loading_search {
                    ui.spinner();
                }
            });
            ui.separator();

            ScrollArea::vertical()
                .id_salt("tracks_scroll")
                .show(ui, |ui| {
                    if self.displayed_tracks.is_empty() && !self.loading_search {
                        ui.add_space(24.0);
                        ui.label(
                            RichText::new(
                                "Type a song name above or paste any YouTube / YouTube Music URL.\n\
                                 Press Space to Play/Pause, Ctrl+M for the Winamp Mini-Player.",
                            )
                            .color(TEXT_MUTED),
                        );
                        return;
                    }

                    let current_id = self.queue.current().map(|t| t.id.as_str());
                    for (idx, track) in self.displayed_tracks.iter().enumerate() {
                        let is_playing = current_id == Some(track.id.as_str());
                        ui.horizontal(|ui| {
                            if ui.button(if is_playing { "*" } else { ">" }).clicked() {
                                actions.push(UiAction::PlayFromList {
                                    tracks: self.displayed_tracks.clone(),
                                    index: idx,
                                });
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
        self.drain_backend_events();

        let mut actions = Vec::new();
        self.handle_shortcuts(ctx, &mut actions);

        if self.mini_mode {
            let spectrum = self.backend.spectrum().snapshot();
            ui::mini_player::draw(
                ctx,
                self.queue.current(),
                &self.snapshot,
                spectrum,
                self.shade_mode,
                self.always_on_top,
                self.eq.enabled,
                &mut actions,
            );
            // Repaint smoothly (~30fps) only while actively playing in expanded Winamp mode.
            if !self.shade_mode && self.snapshot.phase == PlaybackPhase::Playing {
                ctx.request_repaint_after(Duration::from_millis(33));
            }
        } else {
            self.draw_main_window(ctx, &mut actions);
        }

        if !actions.is_empty() {
            self.apply_actions(ctx, actions);
        }
    }
}
