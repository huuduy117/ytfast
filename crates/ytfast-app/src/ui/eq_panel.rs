use egui::{Color32, FontId, Key, RichText, Slider, Ui};
use ytfast_core::{CustomEqPreset, EQ_BANDS_HZ, EQ_RANGE_DB, EqPreset, EqSettings};

use crate::ui::{TEXT_MUTED, UiAction, WINAMP_GREEN};

pub fn draw(
    ui: &mut Ui,
    eq: EqSettings,
    custom_presets: &[CustomEqPreset],
    new_preset_name: &mut String,
    actions: &mut Vec<UiAction>,
) {
    let mut next = eq;
    let mut changed = false;

    ui.horizontal_wrapped(|ui| {
        if ui
            .checkbox(
                &mut next.enabled,
                RichText::new("10-Band Equalizer").strong(),
            )
            .changed()
        {
            changed = true;
        }
        if ui
            .checkbox(&mut next.mono, "Mono")
            .on_hover_text("Downmix stereo to mono (useful with one earbud)")
            .changed()
        {
            changed = true;
        }
        ui.separator();
        ui.label(RichText::new("Bal:").color(TEXT_MUTED));
        if ui
            .add_sized(
                [76.0, 18.0],
                Slider::new(&mut next.balance, -1.0..=1.0).show_value(false),
            )
            .on_hover_text("Stereo Balance (Left / Right)")
            .changed()
        {
            changed = true;
        }
        if next.balance.abs() > 0.01 && ui.small_button("C").on_hover_text("Center").clicked() {
            next.balance = 0.0;
            changed = true;
        }
        ui.separator();
        ui.label(RichText::new("Preset:").color(TEXT_MUTED));
        for preset in EqPreset::ALL {
            if ui.small_button(preset.name()).clicked() {
                actions.push(UiAction::ApplyEqPreset(preset));
            }
        }
    });

    // Custom user presets row
    ui.horizontal_wrapped(|ui| {
        let resp = ui.add_sized(
            [130.0, 20.0],
            egui::TextEdit::singleline(new_preset_name).hint_text("Save preset as..."),
        );
        let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        if (ui.small_button("Save").clicked() || enter) && !new_preset_name.trim().is_empty() {
            actions.push(UiAction::SaveCustomEqPreset(
                new_preset_name.trim().to_owned(),
            ));
            new_preset_name.clear();
        }
        for (idx, preset) in custom_presets.iter().enumerate() {
            ui.horizontal(|ui| {
                if ui
                    .small_button(RichText::new(&preset.name).color(WINAMP_GREEN))
                    .clicked()
                {
                    actions.push(UiAction::ApplyCustomEqPreset(idx));
                }
                if ui
                    .small_button("x")
                    .on_hover_text("Delete custom preset")
                    .clicked()
                {
                    actions.push(UiAction::DeleteCustomEqPreset(idx));
                }
            });
        }
    });

    ui.add_space(4.0);

    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.label(RichText::new("Pre").size(10.0).color(WINAMP_GREEN));
            if ui
                .add(
                    Slider::new(&mut next.preamp_db, -EQ_RANGE_DB..=EQ_RANGE_DB)
                        .vertical()
                        .show_value(false),
                )
                .changed()
            {
                changed = true;
            }
            ui.label(
                RichText::new(format!("{:+.0}", next.preamp_db))
                    .size(10.0)
                    .color(TEXT_MUTED),
            );
        });

        ui.separator();

        for (i, &hz) in EQ_BANDS_HZ.iter().enumerate() {
            ui.vertical(|ui| {
                let label = if hz >= 1000.0 {
                    format!("{}k", (hz / 1000.0) as u32)
                } else {
                    format!("{}", hz as u32)
                };
                ui.label(RichText::new(label).size(10.0).color(Color32::LIGHT_GRAY));
                if ui
                    .add(
                        Slider::new(&mut next.bands_db[i], -EQ_RANGE_DB..=EQ_RANGE_DB)
                            .vertical()
                            .show_value(false),
                    )
                    .changed()
                {
                    changed = true;
                }
                ui.label(
                    RichText::new(format!("{:+.0}", next.bands_db[i]))
                        .size(10.0)
                        .color(TEXT_MUTED),
                );
            });
        }
    });

    if changed {
        actions.push(UiAction::UpdateEq(next.clamped()));
    }
}

/// Compact retro Winamp-style EQ deck embedded directly inside the Mini-Player.
pub fn draw_mini(ui: &mut Ui, eq: EqSettings, actions: &mut Vec<UiAction>) {
    let mut next = eq;
    let mut changed = false;

    ui.horizontal(|ui| {
        if ui
            .checkbox(
                &mut next.enabled,
                RichText::new("ON")
                    .font(FontId::monospace(10.0))
                    .color(if eq.enabled {
                        WINAMP_GREEN
                    } else {
                        Color32::GRAY
                    }),
            )
            .changed()
        {
            changed = true;
        }
        if ui
            .checkbox(
                &mut next.mono,
                RichText::new("MONO").font(FontId::monospace(10.0)),
            )
            .changed()
        {
            changed = true;
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            for preset in [EqPreset::Flat, EqPreset::GamingClear, EqPreset::BassBoost] {
                let short = match preset {
                    EqPreset::Flat => "FLAT",
                    EqPreset::GamingClear => "GAME",
                    EqPreset::BassBoost => "BASS",
                    _ => "",
                };
                if ui
                    .small_button(RichText::new(short).font(FontId::monospace(9.5)))
                    .clicked()
                {
                    actions.push(UiAction::ApplyEqPreset(preset));
                }
            }
        });
    });

    ui.horizontal(|ui| {
        ui.spacing_mut().slider_width = 72.0;
        ui.spacing_mut().item_spacing.x = 3.0;
        // Preamp + 10 compact vertical sliders
        ui.vertical(|ui| {
            ui.label(
                RichText::new("P")
                    .font(FontId::monospace(8.5))
                    .color(WINAMP_GREEN),
            );
            if ui
                .add(
                    Slider::new(&mut next.preamp_db, -EQ_RANGE_DB..=EQ_RANGE_DB)
                        .vertical()
                        .show_value(false),
                )
                .changed()
            {
                changed = true;
            }
        });
        for (i, &hz) in EQ_BANDS_HZ.iter().enumerate() {
            ui.vertical(|ui| {
                let lbl = if hz >= 1000.0 {
                    format!("{}k", (hz / 1000.0) as u32)
                } else {
                    format!("{}", hz as u32)
                };
                ui.label(
                    RichText::new(lbl)
                        .font(FontId::monospace(8.0))
                        .color(Color32::LIGHT_GRAY),
                );
                if ui
                    .add(
                        Slider::new(&mut next.bands_db[i], -EQ_RANGE_DB..=EQ_RANGE_DB)
                            .vertical()
                            .show_value(false),
                    )
                    .changed()
                {
                    changed = true;
                }
            });
        }
    });

    if changed {
        actions.push(UiAction::UpdateEq(next.clamped()));
    }
}
