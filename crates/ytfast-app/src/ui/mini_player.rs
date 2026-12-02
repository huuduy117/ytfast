use std::collections::VecDeque;

use egui::{
    Color32, CornerRadius, FontId, Pos2, Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind,
    Vec2,
};
use ytfast_audio::{SPECTRUM_BARS, VisSnapshot, WAVE_SAMPLES};
use ytfast_core::{
    EqSettings, PlaybackPhase, PlaybackSnapshot, Track, VisualizerMode, model::format_time,
};

use crate::ui::{UiAction, WINAMP_GREEN, eq_panel};

const BEZEL_BG: Color32 = Color32::from_rgb(26, 30, 40);
const SCREEN_BG: Color32 = Color32::from_rgb(8, 12, 10);
const BORDER_LIGHT: Color32 = Color32::from_rgb(68, 76, 94);

pub const MINI_WIDTH: f32 = 348.0;
pub const MINI_BASE_HEIGHT: f32 = 156.0;
pub const MINI_EQ_HEIGHT: f32 = 122.0;
pub const MINI_PL_HEIGHT: f32 = 132.0;
pub const MINI_SHADE_HEIGHT: f32 = 40.0;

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
    let frame = egui::Frame::new()
        .fill(BEZEL_BG)
        .stroke(Stroke::new(1.5_f32, BORDER_LIGHT))
        .inner_margin(egui::Margin::same(6));

    egui::CentralPanel::default().frame(frame).show(ctx, |ui| {
        // Classic Winamp title bar (drag anywhere on the bar to move window).
        let title_bar = ui.horizontal(|ui| {
            ui.label(
                RichText::new("YTFAST")
                    .font(FontId::monospace(11.0))
                    .strong()
                    .color(WINAMP_GREEN),
            );
            if shade_mode {
                if vis_mode != VisualizerMode::Off {
                    draw_visualizer(ui, vis, vis_mode, Vec2::new(50.0, 16.0), actions);
                }
                let title = track.map(|t| t.title.as_str()).unwrap_or("Ready");
                ui.add_sized(
                    [110.0, 16.0],
                    egui::Label::new(
                        RichText::new(title)
                            .font(FontId::monospace(10.0))
                            .color(Color32::from_rgb(190, 240, 200)),
                    )
                    .truncate(),
                );
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .small_button("[]")
                    .on_hover_text("Return to main window (Ctrl+M)")
                    .clicked()
                {
                    actions.push(UiAction::ToggleMiniMode);
                }
                if ui
                    .small_button(if shade_mode { "v" } else { "_" })
                    .on_hover_text("Toggle Shade Mode")
                    .clicked()
                {
                    actions.push(UiAction::ToggleShadeMode);
                }
                let pin_text = if always_on_top { "PIN*" } else { "PIN" };
                if ui
                    .small_button(RichText::new(pin_text).color(if always_on_top {
                        WINAMP_GREEN
                    } else {
                        Color32::GRAY
                    }))
                    .on_hover_text("Always on top")
                    .clicked()
                {
                    actions.push(UiAction::ToggleAlwaysOnTop);
                }
                if shade_mode {
                    if ui.small_button(">|").clicked() {
                        actions.push(UiAction::NextTrack);
                    }
                    let play_lbl = if snapshot.phase == PlaybackPhase::Playing {
                        "||"
                    } else {
                        ">"
                    };
                    if ui.small_button(play_lbl).clicked() {
                        actions.push(UiAction::TogglePlayPause);
                    }
                }
            });
        });

        let drag_resp = ui.interact(
            title_bar.response.rect,
            ui.id().with("winamp_drag"),
            Sense::drag(),
        );
        if drag_resp.drag_started() {
            ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }

        if shade_mode {
            return;
        }

        ui.add_space(4.0);

        // LED Display: Time + Clickable Spectrum/Oscilloscope + Scrolling Title.
        egui::Frame::new()
            .fill(SCREEN_BG)
            .stroke(Stroke::new(1.0_f32, Color32::from_rgb(35, 50, 40)))
            .corner_radius(CornerRadius::same(3))
            .inner_margin(egui::Margin::same(6))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        let time_str = format_time(snapshot.position_secs.max(0.0) as u64);
                        ui.label(
                            RichText::new(format!("{time_str:>5}"))
                                .font(FontId::monospace(18.0))
                                .strong()
                                .color(WINAMP_GREEN),
                        );
                        draw_visualizer(ui, vis, vis_mode, Vec2::new(98.0, 28.0), actions);
                    });

                    ui.add_space(6.0);

                    ui.vertical(|ui| {
                        let raw_title = match track {
                            Some(t) => format!("{} - {}", t.channel, t.title),
                            None => "ytfast - Ready (Ctrl+M for full window)".to_owned(),
                        };
                        let shown = marquee_slice(&raw_title, 26, ctx.input(|i| i.time));
                        ui.label(
                            RichText::new(shown)
                                .font(FontId::monospace(11.5))
                                .color(WINAMP_GREEN),
                        );

                        let phase_str = match snapshot.phase {
                            PlaybackPhase::Playing => format!("PLAY  AAC  {}", vis_mode.label()),
                            PlaybackPhase::Paused => "PAUSED".to_owned(),
                            PlaybackPhase::Loading => "BUFFERING...".to_owned(),
                            PlaybackPhase::Stopped => "STOPPED".to_owned(),
                        };
                        ui.label(
                            RichText::new(phase_str)
                                .font(FontId::monospace(9.5))
                                .color(Color32::from_rgb(110, 180, 125)),
                        );

                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("VOL")
                                    .font(FontId::monospace(9.0))
                                    .color(Color32::GRAY),
                            );
                            let mut vol = snapshot.volume;
                            if ui
                                .add(egui::Slider::new(&mut vol, 0.0..=1.0).show_value(false))
                                .changed()
                            {
                                actions.push(UiAction::SetVolume(vol));
                            }
                        });
                    });
                });
            });

        ui.add_space(4.0);

        // Seek bar
        let total = snapshot
            .duration_secs
            .or_else(|| track.and_then(|t| t.duration_secs.map(|d| d as f64)))
            .unwrap_or(1.0)
            .max(1.0);
        let mut pos = snapshot.position_secs.clamp(0.0, total);
        let seek_resp = ui.add(
            egui::Slider::new(&mut pos, 0.0..=total)
                .show_value(false)
                .trailing_fill(true),
        );
        if seek_resp.drag_stopped() || (seek_resp.changed() && !seek_resp.dragged()) {
            actions.push(UiAction::Seek(pos));
        }

        ui.add_space(2.0);

        // Classic Winamp Transport Row + inline EQ & PL toggles
        ui.horizontal(|ui| {
            if ui.button("|<").on_hover_text("Previous").clicked() {
                actions.push(UiAction::PreviousTrack);
            }
            let play_btn = if snapshot.phase == PlaybackPhase::Playing {
                "||"
            } else {
                ">"
            };
            if ui.button(play_btn).on_hover_text("Play / Pause").clicked() {
                actions.push(UiAction::TogglePlayPause);
            }
            if ui.button("[]").on_hover_text("Stop").clicked() {
                actions.push(UiAction::Stop);
            }
            if ui.button(">|").on_hover_text("Next").clicked() {
                actions.push(UiAction::NextTrack);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let pl_color = if show_pl { WINAMP_GREEN } else { Color32::GRAY };
                if ui
                    .button(RichText::new("PL").color(pl_color))
                    .on_hover_text("Toggle Mini Playlist / Queue")
                    .clicked()
                {
                    actions.push(UiAction::ToggleMiniPl);
                }
                let eq_color = if show_eq || eq.enabled {
                    WINAMP_GREEN
                } else {
                    Color32::GRAY
                };
                if ui
                    .button(RichText::new("EQ").color(eq_color))
                    .on_hover_text("Toggle inline Winamp Equalizer")
                    .clicked()
                {
                    actions.push(UiAction::ToggleMiniEq);
                }
            });
        });

        // Stacked inline Winamp Equalizer drawer
        if show_eq {
            ui.add_space(4.0);
            egui::Frame::new()
                .fill(Color32::from_rgb(18, 21, 28))
                .stroke(Stroke::new(1.0_f32, BORDER_LIGHT))
                .corner_radius(CornerRadius::same(3))
                .inner_margin(egui::Margin::same(5))
                .show(ui, |ui| {
                    eq_panel::draw_mini(ui, eq, actions);
                });
        }

        // Stacked inline Winamp Playlist / Queue drawer
        if show_pl {
            ui.add_space(4.0);
            egui::Frame::new()
                .fill(SCREEN_BG)
                .stroke(Stroke::new(1.0_f32, Color32::from_rgb(35, 50, 40)))
                .corner_radius(CornerRadius::same(3))
                .inner_margin(egui::Margin::same(5))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(format!("WINAMP QUEUE ({})", upcoming.len()))
                            .font(FontId::monospace(9.5))
                            .color(Color32::from_rgb(110, 180, 125)),
                    );
                    ScrollArea::vertical()
                        .id_salt("mini_pl_scroll")
                        .max_height(98.0)
                        .show(ui, |ui| {
                            if upcoming.is_empty() {
                                ui.label(
                                    RichText::new("(queue empty)")
                                        .font(FontId::monospace(10.0))
                                        .color(Color32::GRAY),
                                );
                            }
                            for (idx, item) in upcoming.iter().enumerate() {
                                let line = format!(
                                    "{:02}. {} ({})",
                                    idx + 1,
                                    item.title,
                                    item.display_duration()
                                );
                                if ui
                                    .selectable_label(
                                        false,
                                        RichText::new(line)
                                            .font(FontId::monospace(10.0))
                                            .color(WINAMP_GREEN),
                                    )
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

fn draw_visualizer(
    ui: &mut egui::Ui,
    vis: VisSnapshot,
    mode: VisualizerMode,
    size: Vec2,
    actions: &mut Vec<UiAction>,
) {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    if resp
        .on_hover_text("Click to switch: Spectrum / Oscilloscope / Off")
        .clicked()
    {
        actions.push(UiAction::CycleVisualizerMode);
    }

    let painter = ui.painter();
    painter.rect_filled(rect, 2.0, Color32::from_rgb(4, 8, 6));

    match mode {
        VisualizerMode::Off => {
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                "VIS OFF",
                FontId::monospace(8.5),
                Color32::from_rgb(65, 85, 70),
            );
        }
        VisualizerMode::Spectrum => {
            let gap = 1.5_f32;
            let bar_w =
                ((rect.width() - gap * (SPECTRUM_BARS as f32 - 1.0)) / SPECTRUM_BARS as f32)
                    .max(1.5);
            for i in 0..SPECTRUM_BARS {
                let level = vis.bars[i].clamp(0.0, 1.0);
                let peak = vis.peaks[i].clamp(0.0, 1.0);
                let h = (level * (rect.height() - 2.0)).max(1.0);
                let x = rect.left() + i as f32 * (bar_w + gap);
                let bar_rect = Rect::from_min_max(
                    Pos2::new(x, rect.bottom() - h),
                    Pos2::new(x + bar_w, rect.bottom()),
                );
                let color = if level > 0.82 {
                    Color32::from_rgb(235, 70, 60)
                } else if level > 0.55 {
                    Color32::from_rgb(235, 210, 60)
                } else {
                    WINAMP_GREEN
                };
                painter.rect_filled(bar_rect, 0.5, color);
                painter.rect_stroke(
                    bar_rect,
                    0.5,
                    Stroke::new(0.5_f32, Color32::from_rgba_unmultiplied(0, 0, 0, 80)),
                    StrokeKind::Inside,
                );

                // Classic Winamp falling peak-hold dot
                if peak > 0.04 {
                    let peak_y = (rect.bottom() - peak * (rect.height() - 2.0)).max(rect.top());
                    let cap = Rect::from_min_max(
                        Pos2::new(x, peak_y),
                        Pos2::new(x + bar_w, (peak_y + 1.8).min(rect.bottom())),
                    );
                    painter.rect_filled(cap, 0.0, Color32::from_rgb(220, 245, 225));
                }
            }
        }
        VisualizerMode::Oscilloscope => {
            let mid_y = rect.center().y;
            let amp = rect.height() * 0.45;
            let step = rect.width() / (WAVE_SAMPLES as f32 - 1.0);
            let mut prev = Pos2::new(rect.left(), mid_y - vis.wave[0].clamp(-1.0, 1.0) * amp);
            let stroke = Stroke::new(1.2_f32, WINAMP_GREEN);
            for i in 1..WAVE_SAMPLES {
                let pt = Pos2::new(
                    rect.left() + i as f32 * step,
                    mid_y - vis.wave[i].clamp(-1.0, 1.0) * amp,
                );
                painter.line_segment([prev, pt], stroke);
                prev = pt;
            }
        }
    }
}

fn marquee_slice(text: &str, max_chars: usize, time_secs: f64) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= max_chars {
        return text.to_owned();
    }
    let spacer = "   ***   ";
    let mut looped = chars;
    looped.extend(spacer.chars());
    let offset = ((time_secs * 4.0) as usize) % looped.len();
    (0..max_chars)
        .map(|i| looped[(offset + i) % looped.len()])
        .collect()
}
