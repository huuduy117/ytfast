use egui::{Key, RichText, ScrollArea, Ui};
use ytfast_core::LibrarySnapshot;
use ytfast_youtube::YtDlpStatus;

use crate::ui::{ACCENT, ActiveView, TEXT_MUTED, UiAction, WINAMP_GREEN};

#[allow(clippy::too_many_arguments)]
pub fn draw(
    ui: &mut Ui,
    active_view: &ActiveView,
    library: &LibrarySnapshot,
    new_playlist_name: &mut String,
    close_to_tray: bool,
    ytdlp_status: &YtDlpStatus,
    actions: &mut Vec<UiAction>,
) {
    ui.add_space(6.0);
    ui.label(RichText::new("LIBRARY").size(11.0).strong().color(TEXT_MUTED));
    ui.add_space(4.0);

    nav_button(
        ui,
        "Search / Paste URL",
        *active_view == ActiveView::Search,
        || actions.push(UiAction::SelectView(ActiveView::Search)),
    );
    nav_button(
        ui,
        &format!("Liked Songs ({})", library.liked.len()),
        *active_view == ActiveView::Liked,
        || actions.push(UiAction::SelectView(ActiveView::Liked)),
    );
    nav_button(
        ui,
        &format!("Recent History ({})", library.history.len()),
        *active_view == ActiveView::History,
        || actions.push(UiAction::SelectView(ActiveView::History)),
    );

    ui.add_space(10.0);
    ui.separator();
    ui.add_space(4.0);
    ui.label(
        RichText::new("PLAYLISTS")
            .size(11.0)
            .strong()
            .color(TEXT_MUTED),
    );
    ui.add_space(4.0);

    ui.horizontal(|ui| {
        let resp = ui.add_sized(
            [ui.available_width() - 36.0, 24.0],
            egui::TextEdit::singleline(new_playlist_name).hint_text("New playlist..."),
        );
        let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        if (ui.small_button("+").clicked() || enter) && !new_playlist_name.trim().is_empty() {
            actions.push(UiAction::CreatePlaylist(new_playlist_name.trim().to_owned()));
            new_playlist_name.clear();
        }
    });

    ui.add_space(6.0);

    let footer_h = 112.0;
    let scroll_h = (ui.available_height() - footer_h).max(60.0);
    ScrollArea::vertical()
        .id_salt("playlists_scroll")
        .max_height(scroll_h)
        .show(ui, |ui| {
            if library.playlists.is_empty() {
                ui.label(RichText::new("No local playlists yet").size(11.5).color(TEXT_MUTED));
            }
            for pl in &library.playlists {
                let selected = *active_view == ActiveView::LocalPlaylist(pl.id);
                ui.horizontal(|ui| {
                    let label = format!("{} ({})", pl.name, pl.track_count);
                    let text = if selected {
                        RichText::new(label).strong().color(ACCENT)
                    } else {
                        RichText::new(label)
                    };
                    if ui.selectable_label(selected, text).clicked() {
                        actions.push(UiAction::SelectView(ActiveView::LocalPlaylist(pl.id)));
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .small_button("x")
                            .on_hover_text("Delete playlist")
                            .clicked()
                        {
                            actions.push(UiAction::DeletePlaylist(pl.id));
                        }
                    });
                });
            }
        });

    ui.separator();
    ui.horizontal(|ui| match ytdlp_status {
        YtDlpStatus::Checking => {
            ui.label(RichText::new("yt-dlp: checking...").size(10.5).color(TEXT_MUTED));
        }
        YtDlpStatus::Updating => {
            ui.spinner();
            ui.label(
                RichText::new("Updating yt-dlp...")
                    .size(10.5)
                    .color(WINAMP_GREEN),
            );
        }
        YtDlpStatus::Missing => {
            ui.label(RichText::new("yt-dlp missing").size(10.5).color(ACCENT));
            if ui
                .small_button("Download")
                .on_hover_text("Download official yt-dlp from GitHub with SHA-256 verification")
                .clicked()
            {
                actions.push(UiAction::UpdateYtDlp);
            }
        }
        YtDlpStatus::Installed { version, managed } => {
            let tag = if *managed { "managed" } else { "PATH" };
            ui.label(
                RichText::new(format!("yt-dlp {version}"))
                    .size(10.5)
                    .color(TEXT_MUTED),
            )
            .on_hover_text(format!("Source: {tag}"));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .small_button("Update")
                    .on_hover_text("Download latest official yt-dlp (SHA-256 verified)")
                    .clicked()
                {
                    actions.push(UiAction::UpdateYtDlp);
                }
            });
        }
    });

    let mut tray = close_to_tray;
    if ui
        .checkbox(&mut tray, "Close to Tray (0% GPU)")
        .on_hover_text("Hide window to System Tray when clicking X so games get 100% GPU")
        .changed()
    {
        actions.push(UiAction::ToggleCloseToTray);
    }
    ui.label(
        RichText::new("In-Game: Ctrl+Alt + Space / ← → / ↑ ↓")
            .size(10.0)
            .color(TEXT_MUTED),
    );
}

fn nav_button(ui: &mut Ui, label: &str, selected: bool, on_click: impl FnOnce()) {
    let text = if selected {
        RichText::new(label).strong().color(ACCENT)
    } else {
        RichText::new(label)
    };
    if ui.selectable_label(selected, text).clicked() {
        on_click();
    }
}
