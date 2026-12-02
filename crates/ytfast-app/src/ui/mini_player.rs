use egui::{Color32, CornerRadius, FontId, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Vec2};
use ytfast_audio::SPECTRUM_BARS;
use ytfast_core::{PlaybackPhase, PlaybackSnapshot, Track, model::format_time};

use crate::ui::{UiAction, WINAMP_GREEN};

const BEZEL_BG: Color32 = Color32::from_rgb(28, 32, 42);
const SCREEN_BG: Color32 = Color32::from_rgb(8, 12, 10);
const BORDER_LIGHT: Color32 = Color32::from_rgb(68, 76, 94);

pub const MINI_FULL_SIZE: [f32; 2] = [344.0, 152.0];
pub const MINI_SHADE_SIZE: [f32; 2] = [344.0, 40.0];

#[allow(clippy::too_many_arguments)]
pub fn draw(
    ctx: &egui::Context,
    track: Option<&Track>,
    snapshot: &PlaybackSnapshot,
    spectrum: [f32; SPECTRUM_BARS],
    shade_mode: bool,
    always_on_top: bool,
    eq_enabled: bool,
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
                let title = track.map(|t| t.title.as_str()).unwrap_or("Ready");
                ui.add(
                    egui::Label::new(
                        RichText::new(title)
                            .font(FontId::monospace(10.5))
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

        // Allow dragging the undecorated mini-player by its top bar.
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

        // LED Display: Time + Live 16-bar Spectrum + Scrolling Title.
        egui::Frame::new()
            .fill(SCREEN_BG)
            .stroke(Stroke::new(1.0_f32, Color32::from_rgb(35, 50, 40)))
            .corner_radius(CornerRadius::same(3))
            .inner_margin(egui::Margin::same(6))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    // Left: LED Clock + Spectrum Analyzer
                    ui.vertical(|ui| {
                        let time_str = format_time(snapshot.position_secs.max(0.0) as u64);
                        ui.label(
                            RichText::new(format!("{time_str:>5}"))
                                .font(FontId::monospace(18.0))
                                .strong()
                                .color(WINAMP_GREEN),
                        );
                        draw_spectrum(ui, spectrum, Vec2::new(96.0, 26.0));
                    });

                    ui.add_space(6.0);

                    // Right: Scrolling title + status line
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
                            PlaybackPhase::Playing => "PLAYING  M4A/AAC",
                            PlaybackPhase::Paused => "PAUSED",
                            PlaybackPhase::Loading => "BUFFERING...",
                            PlaybackPhase::Stopped => "STOPPED",
                        };
                        ui.label(
                            RichText::new(phase_str)
                                .font(FontId::monospace(9.5))
                                .color(Color32::from_rgb(110, 180, 125)),
                        );

                        // Compact volume slider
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

        // Classic Winamp Transport Row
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
                let eq_color = if eq_enabled { WINAMP_GREEN } else { Color32::GRAY };
                if ui
                    .button(RichText::new("EQ").color(eq_color))
                    .on_hover_text("Open Equalizer in main window")
                    .clicked()
                {
                    actions.push(UiAction::ToggleMiniMode);
                    actions.push(UiAction::ToggleEqPanel);
                }
            });
        });
    });
}

fn draw_spectrum(ui: &mut egui::Ui, bars: [f32; SPECTRUM_BARS], size: Vec2) {
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, 2.0, Color32::from_rgb(4, 8, 6));

    let gap = 1.5_f32;
    let bar_w = ((rect.width() - gap * (SPECTRUM_BARS as f32 - 1.0)) / SPECTRUM_BARS as f32)
        .max(2.0);
    for (i, &level) in bars.iter().enumerate() {
        let h = (level.clamp(0.0, 1.0) * (rect.height() - 2.0)).max(1.5);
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
