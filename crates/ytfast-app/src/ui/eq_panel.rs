use egui::{Color32, RichText, Slider, Ui};
use ytfast_core::{EQ_BANDS_HZ, EQ_RANGE_DB, EqPreset, EqSettings};

use crate::ui::{TEXT_MUTED, UiAction, WINAMP_GREEN};

pub fn draw(ui: &mut Ui, eq: EqSettings, actions: &mut Vec<UiAction>) {
    let mut next = eq;
    let mut changed = false;

    ui.horizontal(|ui| {
        if ui
            .checkbox(
                &mut next.enabled,
                RichText::new("10-Band Equalizer").strong(),
            )
            .changed()
        {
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

    ui.add_space(6.0);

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
