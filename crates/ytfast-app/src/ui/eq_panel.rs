use egui::{
    Align, Align2, CornerRadius, CursorIcon, FontId, Frame, Id, Key, Margin, Pos2, Rect, RichText,
    Sense, Stroke, StrokeKind, Ui, Vec2,
};
use ytfast_core::{CustomEqPreset, EQ_RANGE_DB, EqPreset, EqSettings};

use crate::ui::UiAction;
use crate::ui::theme::{self, Icon};

const EQ_BAND_LABELS: [&str; 10] = [
    "60", "170", "310", "600", "1k", "3k", "6k", "12k", "14k", "16k",
];

pub fn draw(
    ui: &mut Ui,
    eq: EqSettings,
    custom_presets: &[CustomEqPreset],
    new_preset_name: &mut String,
    compact_height: bool,
    actions: &mut Vec<UiAction>,
) {
    let mut next = eq;
    let mut changed = false;

    ui.spacing_mut().item_spacing.y = theme::SPACE_SM;

    // --- Row 1: Header, Bypass/Mono toggles, Stereo Balance ---
    let wrap_header = ui.available_width() < theme::EQ_HEADER_WRAP_WIDTH;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = theme::SPACE_SM;

        let dot_color = if next.enabled {
            theme::ACCENT
        } else {
            theme::TEXT_MUTED
        };
        theme::status_dot(ui, dot_color, 7.0);

        ui.label(
            RichText::new("Equalizer")
                .size(theme::TYPE_SUBHEADING)
                .color(theme::TEXT_PRIMARY),
        );

        let enable_lbl = if next.enabled { "Active" } else { "Bypassed" };
        if theme::chip_button(ui, enable_lbl, next.enabled)
            .on_hover_text("Enable or bypass the 10-band equalizer")
            .clicked()
        {
            next.enabled = !next.enabled;
            changed = true;
        }

        if theme::chip_button(ui, "Mono", next.mono)
            .on_hover_text("Downmix stereo to mono (useful with one earbud)")
            .clicked()
        {
            next.mono = !next.mono;
            changed = true;
        }

        if !wrap_header {
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = theme::SPACE_SM;
                draw_balance_readout(ui, &mut next.balance, &mut changed);
                if balance_slider(ui, ui.id().with("eq_balance"), &mut next.balance, 88.0) {
                    changed = true;
                }
                ui.label(
                    RichText::new("Balance")
                        .size(theme::TYPE_SMALL)
                        .color(theme::TEXT_MUTED),
                );
            });
        }
    });

    if wrap_header {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = theme::SPACE_SM;
            ui.label(
                RichText::new("Balance")
                    .size(theme::TYPE_SMALL)
                    .color(theme::TEXT_MUTED),
            );
            if balance_slider(ui, ui.id().with("eq_balance"), &mut next.balance, 88.0) {
                changed = true;
            }
            draw_balance_readout(ui, &mut next.balance, &mut changed);
        });
    }

    // --- Row 2: Built-in & Custom Presets + Inline Save (height-bounded) ---
    egui::ScrollArea::vertical()
        .id_salt("eq_presets_scroll")
        .max_height(theme::EQ_PRESETS_MAX_HEIGHT)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);

                for preset in EqPreset::ALL {
                    let active = matches_builtin_preset(&next, preset);
                    if theme::chip_button(ui, preset.name(), active).clicked() {
                        actions.push(UiAction::ApplyEqPreset(preset));
                    }
                }

                for (idx, preset) in custom_presets.iter().enumerate() {
                    let active = matches_eq_gains(&next, preset.eq.preamp_db, &preset.eq.bands_db)
                        && next.enabled == preset.eq.enabled;
                    let (apply_clicked, del_clicked) =
                        custom_preset_pill(ui, idx, &preset.name, active);
                    if del_clicked {
                        actions.push(UiAction::DeleteCustomEqPreset(idx));
                    } else if apply_clicked {
                        actions.push(UiAction::ApplyCustomEqPreset(idx));
                    }
                }

                ui.add_space(theme::SPACE_XS);
                let resp = ui.add_sized(
                    [128.0, 24.0],
                    egui::TextEdit::singleline(new_preset_name)
                        .hint_text("Preset name")
                        .vertical_align(Align::Center)
                        .margin(Margin::symmetric(8, 2)),
                );
                let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                let save_clicked = theme::secondary_button(ui, "Save").clicked();
                if (save_clicked || enter) && !new_preset_name.trim().is_empty() {
                    actions.push(UiAction::SaveCustomEqPreset(
                        new_preset_name.trim().to_owned(),
                    ));
                    new_preset_name.clear();
                }
            });
        });

    // --- Row 3: Recessed 10-Band Fader Deck ---
    theme::recessed_frame()
        .inner_margin(Margin::symmetric(theme::SPACE_MD as i8, theme::SPACE_SM as i8))
        .show(ui, |ui| {
            let fader_h = if compact_height {
                theme::EQ_FADER_HEIGHT_COMPACT
            } else {
                theme::EQ_FADER_HEIGHT
            };
            let avail_w = ui.available_width();
            let fixed_overhead =
                theme::EQ_SCALE_WIDTH + theme::SPACE_SM + theme::EQ_DIVIDER_WIDTH;
            let col_w = ((avail_w - fixed_overhead) / 11.0)
                .clamp(theme::EQ_COL_MIN_WIDTH, theme::EQ_COL_MAX_WIDTH);
            let deck_w = fixed_overhead + col_w * 11.0;

            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;

                if avail_w > deck_w + 1.0 {
                    ui.add_space((avail_w - deck_w) * 0.5);
                }

                // dB scale column (+12 / 0 / -12) aligned with the fader travel.
                draw_db_scale(ui, fader_h);
                ui.add_space(theme::SPACE_SM);

                // Preamp fader column
                if fader_column(
                    ui,
                    ui.id().with("eq_preamp"),
                    "Pre",
                    &mut next.preamp_db,
                    next.enabled,
                    col_w,
                    fader_h,
                    false,
                    true,
                ) {
                    changed = true;
                }

                // Subtle vertical hairline separating Preamp from the 10 bands
                let (div_rect, _) = ui.allocate_exact_size(
                    Vec2::new(theme::EQ_DIVIDER_WIDTH, fader_h + 32.0),
                    Sense::hover(),
                );
                let div_x = div_rect.center().x;
                ui.painter().line_segment(
                    [
                        Pos2::new(div_x, div_rect.top() + 18.0),
                        Pos2::new(div_x, div_rect.bottom() - 18.0),
                    ],
                    Stroke::new(1.0_f32, theme::BORDER_SUBTLE),
                );

                // 10 frequency bands
                for (i, &freq) in EQ_BAND_LABELS.iter().enumerate() {
                    if fader_column(
                        ui,
                        ui.id().with(("eq_band", i)),
                        freq,
                        &mut next.bands_db[i],
                        next.enabled,
                        col_w,
                        fader_h,
                        false,
                        false,
                    ) {
                        changed = true;
                    }
                }
            });
        });

    if changed {
        actions.push(UiAction::UpdateEq(next.clamped()));
    }
}

/// Compact Winamp-style EQ deck embedded directly inside the Mini-Player.
/// Uses `theme::led` phosphor tokens strictly inside this hardware deck.
pub fn draw_mini(ui: &mut Ui, eq: EqSettings, actions: &mut Vec<UiAction>) {
    let mut next = eq;
    let mut changed = false;

    ui.spacing_mut().item_spacing.y = theme::SPACE_XS;

    // Compact LED header strip
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;

        if mini_led_toggle(ui, "ON", next.enabled)
            .on_hover_text("Toggle Equalizer")
            .clicked()
        {
            next.enabled = !next.enabled;
            changed = true;
        }

        if mini_led_toggle(ui, "MONO", next.mono)
            .on_hover_text("Toggle Mono Downmix")
            .clicked()
        {
            next.mono = !next.mono;
            changed = true;
        }

        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            for preset in [EqPreset::BassBoost, EqPreset::GamingClear, EqPreset::Flat] {
                let short = match preset {
                    EqPreset::Flat => "FLAT",
                    EqPreset::GamingClear => "GAME",
                    EqPreset::BassBoost => "BASS",
                    _ => "",
                };
                let active = matches_builtin_preset(&next, preset);
                if mini_led_toggle(ui, short, active).clicked() {
                    actions.push(UiAction::ApplyEqPreset(preset));
                }
            }
        });
    });

    // 11 centered compact bipolar faders (Pre + 10 bands)
    let avail_w = ui.available_width();
    let col_w = ((avail_w - 6.0) / 11.0).clamp(20.0, 29.0);
    let fader_h = 58.0;

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;

        if fader_column(
            ui,
            ui.id().with("mini_eq_preamp"),
            "P",
            &mut next.preamp_db,
            next.enabled,
            col_w,
            fader_h,
            true,
            true,
        ) {
            changed = true;
        }

        // Thin divider between Preamp and bands
        let (div_rect, _) =
            ui.allocate_exact_size(Vec2::new(6.0, fader_h + 14.0), Sense::hover());
        let div_x = div_rect.center().x;
        ui.painter().line_segment(
            [
                Pos2::new(div_x, div_rect.top() + 14.0),
                Pos2::new(div_x, div_rect.bottom() - 4.0),
            ],
            Stroke::new(1.0_f32, theme::led::BORDER),
        );

        for (i, &lbl) in EQ_BAND_LABELS.iter().enumerate() {
            if fader_column(
                ui,
                ui.id().with(("mini_eq_band", i)),
                lbl,
                &mut next.bands_db[i],
                next.enabled,
                col_w,
                fader_h,
                true,
                false,
            ) {
                changed = true;
            }
        }
    });

    if changed {
        actions.push(UiAction::UpdateEq(next.clamped()));
    }
}

// ---------------------------------------------------------------------------
// Internal EQ Helpers
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn fader_column(
    ui: &mut Ui,
    id: Id,
    label: &str,
    db: &mut f32,
    enabled: bool,
    col_w: f32,
    fader_h: f32,
    compact: bool,
    is_preamp: bool,
) -> bool {
    let mut changed = false;
    ui.allocate_ui_with_layout(
        Vec2::new(col_w, fader_h + if compact { 14.0 } else { 34.0 }),
        egui::Layout::top_down(Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;

            let label_color = if !enabled {
                theme::TEXT_MUTED
            } else if compact {
                if is_preamp {
                    theme::led::PHOSPHOR
                } else {
                    theme::led::PHOSPHOR_SOFT
                }
            } else if is_preamp {
                theme::TEXT_PRIMARY
            } else {
                theme::TEXT_SECONDARY
            };

            let label_font = if compact {
                FontId::monospace(8.5)
            } else {
                FontId::monospace(10.5)
            };

            ui.label(RichText::new(label).font(label_font).color(label_color));

            if theme::eq_fader(ui, id, db, EQ_RANGE_DB, enabled, fader_h, compact) {
                changed = true;
            }

            if !compact {
                let val_color = if !enabled || db.abs() < 0.1 {
                    theme::TEXT_MUTED
                } else {
                    theme::TEXT_SECONDARY
                };
                let val_text = if db.abs() < 0.05 {
                    "0".to_owned()
                } else {
                    format!("{:+.0}", *db)
                };
                ui.label(
                    RichText::new(val_text)
                        .font(FontId::monospace(10.5))
                        .color(val_color),
                );
            }
        },
    );
    changed
}

fn draw_balance_readout(ui: &mut Ui, balance: &mut f32, changed: &mut bool) {
    let bal_text = format_balance(*balance);
    let bal_offset = balance.abs() > 0.02;
    let bal_lbl = ui.add(
        egui::Label::new(
            RichText::new(bal_text)
                .font(FontId::monospace(theme::TYPE_MONO))
                .color(if bal_offset {
                    theme::TEXT_PRIMARY
                } else {
                    theme::TEXT_MUTED
                }),
        )
        .sense(Sense::click()),
    );
    if bal_offset {
        let bal_lbl = bal_lbl
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text("Click to center stereo balance");
        if bal_lbl.clicked() {
            *balance = 0.0;
            *changed = true;
        }
    }
}

fn draw_db_scale(ui: &mut Ui, fader_h: f32) {
    let total_h = fader_h + 34.0;
    let (rect, _) =
        ui.allocate_exact_size(Vec2::new(theme::EQ_SCALE_WIDTH, total_h), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let painter = ui.painter();
    let font = FontId::monospace(9.5);
    let top_y = rect.top() + 20.0;
    let bot_y = top_y + fader_h - 12.0;
    let mid_y = (top_y + bot_y) * 0.5;

    painter.text(
        Pos2::new(rect.right(), top_y),
        Align2::RIGHT_CENTER,
        "+12",
        font.clone(),
        theme::TEXT_MUTED,
    );
    painter.text(
        Pos2::new(rect.right(), mid_y),
        Align2::RIGHT_CENTER,
        "0",
        font.clone(),
        theme::TEXT_SECONDARY,
    );
    painter.text(
        Pos2::new(rect.right(), bot_y),
        Align2::RIGHT_CENTER,
        "-12",
        font,
        theme::TEXT_MUTED,
    );
}

/// Center-origin horizontal stereo balance slider (-1.0..=1.0). Double-click resets to 0.
fn balance_slider(ui: &mut Ui, id: Id, balance: &mut f32, width: f32) -> bool {
    let (rect, resp) =
        ui.allocate_exact_size(Vec2::new(width, 18.0), Sense::click_and_drag());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);

    let mut changed = false;
    if resp.double_clicked() {
        if balance.abs() > 0.001 {
            *balance = 0.0;
            changed = true;
        }
    } else if (resp.clicked() || resp.dragged())
        && let Some(pos) = resp.interact_pointer_pos()
    {
        let t = ((pos.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0);
        let raw = (t * 2.0 - 1.0).clamp(-1.0, 1.0);
        let next = if raw.abs() < 0.06 { 0.0 } else { raw };
        if (next - *balance).abs() > 0.005 {
            *balance = next;
            changed = true;
        }
    }

    if ui.is_rect_visible(rect) {
        let active_t = ui
            .ctx()
            .animate_bool(id.with("hover"), resp.hovered() || resp.dragged());
        let painter = ui.painter();
        let rail = Rect::from_center_size(rect.center(), Vec2::new(rect.width(), 4.0));
        let mid_x = rail.center().x;
        let knob_x = mid_x + balance.clamp(-1.0, 1.0) * (rail.width() * 0.5);

        painter.rect_filled(rail, CornerRadius::same(theme::RADIUS_PILL), theme::BG_RAISED);

        // Center notch
        painter.line_segment(
            [
                Pos2::new(mid_x, rail.top() - 3.0),
                Pos2::new(mid_x, rail.bottom() + 3.0),
            ],
            Stroke::new(1.0_f32, theme::BORDER_HOVER),
        );

        if (knob_x - mid_x).abs() > 0.5 {
            let filled = Rect::from_min_max(
                Pos2::new(knob_x.min(mid_x), rail.top()),
                Pos2::new(knob_x.max(mid_x), rail.bottom()),
            );
            painter.rect_filled(filled, CornerRadius::same(theme::RADIUS_PILL), theme::ACCENT);
        }

        let thumb_r = 4.5 + active_t * 1.0;
        let thumb_col = theme::lerp_color(theme::TEXT_SECONDARY, theme::PRIMARY_BTN_BG, active_t);
        painter.circle_filled(Pos2::new(knob_x, rail.center().y), thumb_r, thumb_col);
    }

    resp.on_hover_text("Stereo balance (double-click to center)");
    changed
}

/// Grouped custom preset chip with integrated delete icon button.
fn custom_preset_pill(ui: &mut Ui, idx: usize, name: &str, active: bool) -> (bool, bool) {
    let stroke_color = if active {
        theme::ACCENT
    } else {
        theme::BORDER_SUBTLE
    };
    let fill = if active {
        theme::BG_HOVER
    } else {
        theme::BG_RAISED
    };

    let mut apply_clicked = false;
    let mut del_clicked = false;

    Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1.0_f32, stroke_color))
        .corner_radius(CornerRadius::same(theme::RADIUS_MD))
        .inner_margin(Margin::symmetric(8, 2))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let lbl = ui
                    .add(
                        egui::Label::new(
                            RichText::new(name)
                                .size(theme::TYPE_SMALL)
                                .color(if active {
                                    theme::TEXT_PRIMARY
                                } else {
                                    theme::TEXT_SECONDARY
                                }),
                        )
                        .sense(Sense::click()),
                    )
                    .on_hover_cursor(CursorIcon::PointingHand);
                if lbl.clicked() {
                    apply_clicked = true;
                }

                let (x_rect, x_resp) =
                    ui.allocate_exact_size(Vec2::splat(16.0), Sense::click());
                let x_resp = x_resp
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_text("Delete custom preset");
                let x_hov = ui
                    .ctx()
                    .animate_bool(ui.id().with(("eq_custom_del", idx)), x_resp.hovered());
                let x_col = theme::lerp_color(theme::TEXT_MUTED, theme::DANGER, x_hov);
                theme::paint_icon(
                    ui.painter(),
                    Rect::from_center_size(x_rect.center(), Vec2::splat(9.0)),
                    Icon::Close,
                    x_col,
                );
                if x_resp.clicked() {
                    del_clicked = true;
                }
            });
        });

    (apply_clicked, del_clicked)
}

/// Compact mono toggle chip for the mini-player LED EQ header.
fn mini_led_toggle(ui: &mut Ui, label: &str, active: bool) -> egui::Response {
    let font = FontId::monospace(9.5);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font.clone(), theme::TEXT_SECONDARY);
    let size = Vec2::new((galley.size().x + 10.0).max(26.0), 18.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);

    if ui.is_rect_visible(rect) {
        let hov = ui.ctx().animate_bool(resp.id, resp.hovered());
        let painter = ui.painter();
        let (bg, border, fg) = if active {
            (
                theme::led::BG,
                theme::led::PHOSPHOR.linear_multiply(0.65),
                theme::led::PHOSPHOR,
            )
        } else {
            (
                theme::lerp_color(theme::BG_RAISED, theme::BG_HOVER, hov),
                theme::lerp_color(theme::BORDER_SUBTLE, theme::BORDER_HOVER, hov),
                theme::lerp_color(theme::TEXT_MUTED, theme::TEXT_SECONDARY, hov),
            )
        };
        painter.rect_filled(rect, CornerRadius::same(theme::RADIUS_SM), bg);
        painter.rect_stroke(
            rect,
            CornerRadius::same(theme::RADIUS_SM),
            Stroke::new(1.0_f32, border),
            StrokeKind::Inside,
        );
        painter.text(rect.center(), Align2::CENTER_CENTER, label, font, fg);
    }

    resp
}

fn format_balance(balance: f32) -> String {
    if balance.abs() <= 0.02 {
        "C".to_owned()
    } else if balance < 0.0 {
        format!("L{:02}", (balance.abs() * 100.0).round() as u32)
    } else {
        format!("R{:02}", (balance * 100.0).round() as u32)
    }
}

fn matches_builtin_preset(eq: &EqSettings, preset: EqPreset) -> bool {
    let (preamp, bands) = preset.gains();
    if preset == EqPreset::Flat {
        matches_eq_gains(eq, preamp, &bands)
    } else {
        eq.enabled && matches_eq_gains(eq, preamp, &bands)
    }
}

fn matches_eq_gains(eq: &EqSettings, preamp: f32, bands: &[f32; 10]) -> bool {
    (eq.preamp_db - preamp).abs() < 0.1
        && eq
            .bands_db
            .iter()
            .zip(bands.iter())
            .all(|(a, b)| (a - b).abs() < 0.1)
}
