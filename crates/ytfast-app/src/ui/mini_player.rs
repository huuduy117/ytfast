use std::collections::VecDeque;

use egui::{
    Align, Align2, Color32, CornerRadius, CursorIcon, FontId, Frame, Margin, Pos2, Rect, RichText,
    ScrollArea, Sense, Stroke, StrokeKind, Ui, Vec2,
};
use ytfast_audio::{SPECTRUM_BARS, VisSnapshot, WAVE_SAMPLES};
use ytfast_core::{
    EqSettings, PlaybackPhase, PlaybackSnapshot, Track, VisualizerMode, model::format_time,
};

use crate::ui::theme::{self, Icon, IconBtnStyle};
use crate::ui::{UiAction, eq_panel};

pub use crate::ui::theme::{
    MINI_BASE_HEIGHT, MINI_EQ_HEIGHT, MINI_PL_HEIGHT, MINI_SHADE_HEIGHT, MINI_WIDTH,
};

pub fn window_size(shade: bool, show_eq: bool, show_pl: bool) -> [f32; 2] {
    if shade {
        return [MINI_WIDTH, MINI_SHADE_HEIGHT];
    }
    let mut h = MINI_BASE_HEIGHT;
    if show_eq {
        h += MINI_EQ_HEIGHT;
    }
    if show_pl {
        h += MINI_PL_HEIGHT;
    }
    [MINI_WIDTH, h]
}

#[allow(clippy::too_many_arguments)]
pub fn draw(
    ctx: &egui::Context,
    track: Option<&Track>,
    upcoming: &VecDeque<Track>,
    snapshot: &PlaybackSnapshot,
    vis: VisSnapshot,
    vis_mode: VisualizerMode,
    eq: EqSettings,
    shade_mode: bool,
    always_on_top: bool,
    show_eq: bool,
    show_pl: bool,
    actions: &mut Vec<UiAction>,
) {
    let chassis = Frame::new()
        .fill(theme::led::CHASSIS)
        .stroke(Stroke::new(1.0_f32, theme::BORDER_HOVER))
        .inner_margin(Margin::same(theme::SPACE_SM as i8));

    egui::CentralPanel::default().frame(chassis).show(ctx, |ui| {
        ui.spacing_mut().item_spacing.y = theme::SPACE_XS;

        // --- Hardware Title Bar (drag only on non-button area to move window) ---
        let mut buttons_left = f32::INFINITY;
        let mut vis_rect: Option<Rect> = None;
        let title_bar = ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;

            let led_status = match snapshot.phase {
                PlaybackPhase::Playing => theme::led::PHOSPHOR,
                PlaybackPhase::Loading => theme::WARNING,
                PlaybackPhase::Paused | PlaybackPhase::Stopped => theme::TEXT_MUTED,
            };
            theme::status_dot(ui, led_status, 6.0);

            ui.label(
                RichText::new("ytfast")
                    .font(FontId::monospace(11.0))
                    .color(theme::TEXT_PRIMARY),
            );

            if shade_mode {
                if vis_mode != VisualizerMode::Off {
                    vis_rect = Some(draw_visualizer(
                        ui,
                        vis,
                        vis_mode,
                        Vec2::new(48.0, 18.0),
                        actions,
                    ));
                }
                let title = track.map(|t| t.title.as_str()).unwrap_or("Ready");
                let right_btns_w =
                    theme::MINI_TITLE_BTN_SIZE.x * 5.0 + theme::MINI_TITLE_BTN_GAP * 4.0 + 8.0;
                let text_w = (ui.available_width() - right_btns_w).max(48.0);
                ui.add_sized(
                    [text_w, 18.0],
                    egui::Label::new(
                        RichText::new(title)
                            .font(FontId::monospace(10.5))
                            .color(theme::led::PHOSPHOR_SOFT),
                    )
                    .truncate(),
                );
            }

            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = theme::MINI_TITLE_BTN_GAP;

                let expand_resp = theme::icon_button_sized(
                    ui,
                    Icon::Expand,
                    theme::MINI_TITLE_BTN_SIZE,
                    IconBtnStyle::Ghost,
                    "Return to main window (Ctrl+M)",
                );
                buttons_left = buttons_left.min(expand_resp.rect.left());
                if expand_resp.clicked() {
                    actions.push(UiAction::ToggleMiniMode);
                }

                let shade_style = if shade_mode {
                    IconBtnStyle::GhostLed
                } else {
                    IconBtnStyle::Ghost
                };
                let shade_resp = theme::icon_button_sized(
                    ui,
                    Icon::Collapse,
                    theme::MINI_TITLE_BTN_SIZE,
                    shade_style,
                    if shade_mode {
                        "Expand mini-player"
                    } else {
                        "Shade mode"
                    },
                );
                buttons_left = buttons_left.min(shade_resp.rect.left());
                if shade_resp.clicked() {
                    actions.push(UiAction::ToggleShadeMode);
                }

                let pin_style = if always_on_top {
                    IconBtnStyle::GhostLed
                } else {
                    IconBtnStyle::Ghost
                };
                let pin_resp = theme::icon_button_sized(
                    ui,
                    Icon::Pin,
                    theme::MINI_TITLE_BTN_SIZE,
                    pin_style,
                    "Always on top",
                );
                buttons_left = buttons_left.min(pin_resp.rect.left());
                if pin_resp.clicked() {
                    actions.push(UiAction::ToggleAlwaysOnTop);
                }

                if shade_mode {
                    let next_resp = theme::icon_button_sized(
                        ui,
                        Icon::Next,
                        theme::MINI_TITLE_BTN_SIZE,
                        IconBtnStyle::Ghost,
                        "Next",
                    );
                    buttons_left = buttons_left.min(next_resp.rect.left());
                    if next_resp.clicked() {
                        actions.push(UiAction::NextTrack);
                    }

                    let play_icon = if snapshot.phase == PlaybackPhase::Playing {
                        Icon::Pause
                    } else {
                        Icon::Play
                    };
                    let play_resp = theme::icon_button_sized(
                        ui,
                        play_icon,
                        theme::MINI_TITLE_BTN_SIZE,
                        IconBtnStyle::GhostLed,
                        "Play / Pause",
                    );
                    buttons_left = buttons_left.min(play_resp.rect.left());
                    if play_resp.clicked() {
                        actions.push(UiAction::TogglePlayPause);
                    }
                }
            });
        });

        let bar_rect = title_bar.response.rect;
        let drag_right = (buttons_left - theme::SPACE_XS).clamp(bar_rect.left(), bar_rect.right());
        let drag_slices: [Option<Rect>; 2] = if let Some(vr) = vis_rect {
            [
                Some(Rect::from_min_max(
                    bar_rect.min,
                    Pos2::new(vr.left().min(drag_right), bar_rect.max.y),
                )),
                Some(Rect::from_min_max(
                    Pos2::new(vr.right().min(drag_right), bar_rect.min.y),
                    Pos2::new(drag_right, bar_rect.max.y),
                )),
            ]
        } else {
            [
                Some(Rect::from_min_max(
                    bar_rect.min,
                    Pos2::new(drag_right, bar_rect.max.y),
                )),
                None,
            ]
        };
        for (i, slice) in drag_slices.into_iter().flatten().enumerate() {
            if slice.width() > 4.0 {
                let drag_resp = ui
                    .interact(slice, ui.id().with(("winamp_drag", i)), Sense::drag())
                    .on_hover_cursor(CursorIcon::Grab);
                if drag_resp.drag_started() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                }
            }
        }

        if shade_mode {
            return;
        }

        let total = snapshot
            .duration_secs
            .or_else(|| track.and_then(|t| t.duration_secs.map(|d| d as f64)))
            .unwrap_or(1.0)
            .max(1.0);

        ui.add_space(2.0);

        // --- Recessed LED Display (Timecode, Clickable Visualizer, Marquee, Volume) ---
        theme::led_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = theme::SPACE_SM;

                // Left readout: elapsed / total time + live visualizer
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        let time_str = format_time(snapshot.position_secs.max(0.0) as u64);
                        ui.label(
                            RichText::new(format!("{time_str:>5}"))
                                .font(FontId::monospace(17.0))
                                .color(theme::led::PHOSPHOR),
                        );
                        if track.is_some() {
                            ui.label(
                                RichText::new(format!("/{}", format_time(total as u64)))
                                    .font(FontId::monospace(9.5))
                                    .color(theme::led::DIM),
                            );
                        }
                    });
                    draw_visualizer(ui, vis, vis_mode, Vec2::new(104.0, 28.0), actions);
                });

                // Right readout: marquee title, codec/vis status, inline volume
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;

                    let raw_title = match track {
                        Some(t) => format!("{} — {}", t.channel, t.title),
                        None => "Ready · Ctrl+M for main window".to_owned(),
                    };
                    let shown = marquee_slice(&raw_title, 26, ctx.input(|i| i.time));
                    ui.add(
                        egui::Label::new(
                            RichText::new(shown)
                                .font(FontId::monospace(11.0))
                                .color(theme::led::PHOSPHOR),
                        )
                        .truncate(),
                    );

                    let phase_str = match snapshot.phase {
                        PlaybackPhase::Playing => format!("PLAY · AAC · {}", vis_mode.label()),
                        PlaybackPhase::Paused => "PAUSED".to_owned(),
                        PlaybackPhase::Loading => "BUFFERING".to_owned(),
                        PlaybackPhase::Stopped => "STOPPED".to_owned(),
                    };
                    ui.add(
                        egui::Label::new(
                            RichText::new(phase_str)
                                .font(FontId::monospace(9.5))
                                .color(theme::led::DIM),
                        )
                        .truncate(),
                    );

                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let vol_icon = if snapshot.muted || snapshot.volume <= 0.001 {
                            Icon::VolumeMute
                        } else {
                            Icon::Volume
                        };
                        if theme::icon_button(
                            ui,
                            vol_icon,
                            18.0,
                            if snapshot.muted {
                                IconBtnStyle::GhostAccent
                            } else {
                                IconBtnStyle::Ghost
                            },
                            if snapshot.muted { "Unmute" } else { "Mute" },
                        )
                        .clicked()
                        {
                            actions.push(UiAction::ToggleMute);
                        }

                        let mut vol = snapshot.volume;
                        let vol_w = (ui.available_width() - 4.0).max(60.0);
                        if theme::volume_slider(
                            ui,
                            ui.id().with("mini_vol"),
                            &mut vol,
                            snapshot.muted,
                            vol_w,
                        ) {
                            actions.push(UiAction::SetVolume(vol));
                        }
                    });
                });
            });
        });

        // --- Scrubber (4px rail, animated thumb, zero drag snap-back) ---
        if let Some(target) = theme::scrubber(
            ui,
            ui.id().with("mini_seek"),
            snapshot.position_secs,
            total,
            ui.available_width(),
        ) {
            actions.push(UiAction::Seek(target));
        }

        // --- Transport Controls + Inline EQ / PL Drawer Toggles ---
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;

            if theme::icon_button(ui, Icon::Prev, 26.0, IconBtnStyle::Ghost, "Previous").clicked() {
                actions.push(UiAction::PreviousTrack);
            }

            let play_icon = if snapshot.phase == PlaybackPhase::Playing {
                Icon::Pause
            } else {
                Icon::Play
            };
            if theme::icon_button(
                ui,
                play_icon,
                30.0,
                IconBtnStyle::PrimaryCircle,
                "Play / Pause",
            )
            .clicked()
            {
                actions.push(UiAction::TogglePlayPause);
            }

            if theme::icon_button(ui, Icon::Stop, 26.0, IconBtnStyle::Ghost, "Stop").clicked() {
                actions.push(UiAction::Stop);
            }

            if theme::icon_button(ui, Icon::Next, 26.0, IconBtnStyle::Ghost, "Next").clicked() {
                actions.push(UiAction::NextTrack);
            }

            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;

                if mini_deck_toggle(ui, "PL", show_pl, !upcoming.is_empty())
                    .on_hover_text("Toggle queue drawer")
                    .clicked()
                {
                    actions.push(UiAction::ToggleMiniPl);
                }
                if mini_deck_toggle(ui, "EQ", show_eq, eq.enabled)
                    .on_hover_text("Toggle inline equalizer")
                    .clicked()
                {
                    actions.push(UiAction::ToggleMiniEq);
                }
            });
        });

        // --- Stacked Inline Equalizer Drawer ---
        if show_eq {
            ui.add_space(2.0);
            theme::recessed_frame()
                .inner_margin(Margin::same(6))
                .show(ui, |ui| {
                    eq_panel::draw_mini(ui, eq, actions);
                });
        }

        // --- Stacked Inline Queue Drawer ---
        if show_pl {
            ui.add_space(2.0);
            theme::led_frame()
                .inner_margin(Margin::same(6))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("Queue")
                                .font(FontId::monospace(10.0))
                                .color(theme::led::DIM),
                        );
                        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                            ui.label(
                                RichText::new(format!("{} tracks", upcoming.len()))
                                    .font(FontId::monospace(9.5))
                                    .color(theme::led::DIM),
                            );
                        });
                    });
                    ui.add_space(2.0);
                    ScrollArea::vertical()
                        .id_salt("mini_pl_scroll")
                        .max_height(96.0)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            if upcoming.is_empty() {
                                ui.label(
                                    RichText::new("Queue is empty")
                                        .font(FontId::monospace(10.0))
                                        .color(theme::led::DIM),
                                );
                                return;
                            }
                            for (idx, item) in upcoming.iter().enumerate() {
                                if mini_queue_row(ui, idx, &item.title, &item.display_duration())
                                    .clicked()
                                {
                                    actions.push(UiAction::JumpToQueue(idx));
                                }
                            }
                        });
                });
        }
    });
}

fn mini_deck_toggle(ui: &mut Ui, label: &str, open: bool, active_dot: bool) -> egui::Response {
    let size = Vec2::new(40.0, 24.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);

    if ui.is_rect_visible(rect) {
        let hov = ui.ctx().animate_bool(resp.id, resp.hovered());
        let painter = ui.painter();

        let bg = if open {
            theme::led::BG
        } else {
            theme::lerp_color(theme::BG_RAISED, theme::BG_HOVER, hov)
        };
        let border = if open {
            theme::led::PHOSPHOR.linear_multiply(0.6)
        } else {
            theme::lerp_color(theme::BORDER_SUBTLE, theme::BORDER_HOVER, hov)
        };
        let fg = if open {
            theme::led::PHOSPHOR
        } else {
            theme::lerp_color(theme::TEXT_SECONDARY, theme::TEXT_PRIMARY, hov)
        };

        painter.rect_filled(rect, CornerRadius::same(theme::RADIUS_SM), bg);
        painter.rect_stroke(
            rect,
            CornerRadius::same(theme::RADIUS_SM),
            Stroke::new(1.0_f32, border),
            StrokeKind::Inside,
        );

        let dot_x = rect.left() + 8.0;
        let dot_color = if active_dot {
            theme::led::PHOSPHOR
        } else {
            theme::BORDER_HOVER
        };
        painter.circle_filled(Pos2::new(dot_x, rect.center().y), 2.5, dot_color);

        painter.text(
            Pos2::new(rect.left() + 14.0, rect.center().y),
            Align2::LEFT_CENTER,
            label,
            FontId::monospace(10.0),
            fg,
        );
    }

    resp
}

fn mini_queue_row(ui: &mut Ui, idx: usize, title: &str, duration: &str) -> egui::Response {
    let width = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 20.0), Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);

    if ui.is_rect_visible(rect) {
        let hov = ui.ctx().animate_bool(resp.id, resp.hovered());
        let painter = ui.painter();

        if hov > 0.01 {
            let bg = theme::lerp_color(Color32::TRANSPARENT, theme::led::BORDER, hov);
            painter.rect_filled(rect, CornerRadius::same(theme::RADIUS_SM), bg);
        }

        let fg = theme::lerp_color(theme::led::PHOSPHOR_SOFT, theme::led::PHOSPHOR, hov);
        let font = FontId::monospace(10.0);

        let dur_galley = painter.layout_no_wrap(duration.to_owned(), font.clone(), theme::led::DIM);
        let dur_w = dur_galley.size().x + 10.0;
        painter.text(
            Pos2::new(rect.right() - 4.0, rect.center().y),
            Align2::RIGHT_CENTER,
            duration,
            font.clone(),
            theme::led::DIM,
        );

        let text_left = rect.left() + 4.0;
        let max_w = (rect.right() - dur_w - text_left).max(16.0);
        theme::paint_truncated_text(
            painter,
            Pos2::new(text_left, rect.center().y),
            Align::Center,
            &format!("{:02}. {title}", idx + 1),
            font,
            fg,
            max_w,
        );
    }

    resp
}

fn draw_visualizer(
    ui: &mut Ui,
    vis: VisSnapshot,
    mode: VisualizerMode,
    size: Vec2,
    actions: &mut Vec<UiAction>,
) -> Rect {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let resp = resp
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text("Click to switch: Spectrum / Oscilloscope / Off");
    if resp.clicked() {
        actions.push(UiAction::CycleVisualizerMode);
    }

    let hov = ui.ctx().animate_bool(resp.id, resp.hovered());
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(2), theme::led::SCREEN_WELL);
    let border_col = theme::lerp_color(
        theme::led::BORDER,
        theme::led::PHOSPHOR.linear_multiply(0.55),
        hov,
    );
    painter.rect_stroke(
        rect,
        CornerRadius::same(2),
        Stroke::new(1.0_f32, border_col),
        StrokeKind::Inside,
    );

    let inner = rect.shrink(1.5);

    match mode {
        VisualizerMode::Off => {
            painter.text(
                inner.center(),
                Align2::CENTER_CENTER,
                "VIS OFF",
                FontId::monospace(8.5),
                theme::led::DIM,
            );
        }
        VisualizerMode::Spectrum => {
            let gap = 1.5_f32;
            let bar_w =
                ((inner.width() - gap * (SPECTRUM_BARS as f32 - 1.0)) / SPECTRUM_BARS as f32)
                    .max(1.5);
            for i in 0..SPECTRUM_BARS {
                let level = vis.bars[i].clamp(0.0, 1.0);
                let peak = vis.peaks[i].clamp(0.0, 1.0);
                let h = (level * (inner.height() - 1.0)).max(1.0);
                let x = inner.left() + i as f32 * (bar_w + gap);
                let bar_rect = Rect::from_min_max(
                    Pos2::new(x, inner.bottom() - h),
                    Pos2::new(x + bar_w, inner.bottom()),
                );
                let color = if level > 0.82 {
                    theme::led::PEAK_CLIP
                } else if level > 0.55 {
                    theme::led::PEAK_WARN
                } else {
                    theme::led::PHOSPHOR
                };
                painter.rect_filled(bar_rect, 0.5, color);

                if peak > 0.04 {
                    let peak_y = (inner.bottom() - peak * (inner.height() - 1.0)).max(inner.top());
                    let cap = Rect::from_min_max(
                        Pos2::new(x, peak_y),
                        Pos2::new(x + bar_w, (peak_y + 1.5).min(inner.bottom())),
                    );
                    painter.rect_filled(cap, 0.0, theme::led::PEAK_CAP);
                }
            }
        }
        VisualizerMode::Oscilloscope => {
            let mid_y = inner.center().y;
            let amp = inner.height() * 0.44;
            let step = inner.width() / (WAVE_SAMPLES as f32 - 1.0);
            let mut prev = Pos2::new(inner.left(), mid_y - vis.wave[0].clamp(-1.0, 1.0) * amp);
            let stroke = Stroke::new(1.25_f32, theme::led::PHOSPHOR);
            for (i, &sample) in vis.wave.iter().enumerate().take(WAVE_SAMPLES).skip(1) {
                let pt = Pos2::new(
                    inner.left() + i as f32 * step,
                    mid_y - sample.clamp(-1.0, 1.0) * amp,
                );
                painter.line_segment([prev, pt], stroke);
                prev = pt;
            }
        }
    }

    rect
}

fn marquee_slice(text: &str, max_chars: usize, time_secs: f64) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= max_chars {
        return text.to_owned();
    }
    let spacer = "   ·   ";
    let mut looped = chars;
    looped.extend(spacer.chars());
    let offset = ((time_secs * 4.0) as usize) % looped.len();
    (0..max_chars)
        .map(|i| looped[(offset + i) % looped.len()])
        .collect()
}
