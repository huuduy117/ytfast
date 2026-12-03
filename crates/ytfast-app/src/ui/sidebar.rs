use egui::{
    Align, Align2, Color32, CornerRadius, CursorIcon, FontId, Frame, Key, Margin, Pos2, Rect,
    RichText, ScrollArea, Sense, Stroke, StrokeKind, Ui, Vec2,
};
use ytfast_core::LibrarySnapshot;
use ytfast_youtube::YtDlpStatus;

use crate::ui::theme::{self, Icon, IconBtnStyle};
use crate::ui::{ActiveView, UiAction};

#[allow(clippy::too_many_arguments)]
pub fn draw(
    ui: &mut Ui,
    active_view: &ActiveView,
    library: &LibrarySnapshot,
    new_playlist_name: &mut String,
    close_to_tray: bool,
    ytdlp_status: &YtDlpStatus,
    ytdlp_up_to_date: bool,
    actions: &mut Vec<UiAction>,
) {
    // Dock utility footer naturally at the bottom without hardcoded height math.
    egui::TopBottomPanel::bottom("sidebar_footer")
        .frame(Frame::NONE.inner_margin(Margin {
            top: theme::SPACE_MD as i8,
            ..Margin::ZERO
        }))
        .show_separator_line(true)
        .show_inside(ui, |ui| {
            draw_footer(ui, close_to_tray, ytdlp_status, ytdlp_up_to_date, actions);
        });

    // Main navigation & scrollable playlists take all remaining vertical space.
    egui::CentralPanel::default()
        .frame(Frame::NONE)
        .show_inside(ui, |ui| {
            ui.spacing_mut().item_spacing.y = theme::SPACE_XS;

            // --- Library navigation ---
            theme::section_header(ui, "Library");
            ui.add_space(2.0);

            if theme::nav_row(
                ui,
                Icon::Search,
                "Search",
                None,
                *active_view == ActiveView::Search,
            )
            .clicked()
            {
                actions.push(UiAction::SelectView(ActiveView::Search));
            }
            if theme::nav_row(
                ui,
                Icon::Heart,
                "Liked songs",
                Some(library.liked.len()),
                *active_view == ActiveView::Liked,
            )
            .clicked()
            {
                actions.push(UiAction::SelectView(ActiveView::Liked));
            }
            if theme::nav_row(
                ui,
                Icon::History,
                "Recent history",
                Some(library.history.len()),
                *active_view == ActiveView::History,
            )
            .clicked()
            {
                actions.push(UiAction::SelectView(ActiveView::History));
            }

            // --- Local Playlists ---
            ui.add_space(theme::SPACE_LG);
            theme::section_header(ui, "Playlists");
            ui.add_space(2.0);

            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = theme::SPACE_XS;
                let input_w = (ui.available_width() - 28.0 - theme::SPACE_XS).max(80.0);
                let resp = ui.add_sized(
                    [input_w, 28.0],
                    egui::TextEdit::singleline(new_playlist_name)
                        .hint_text("New playlist")
                        .vertical_align(Align::Center)
                        .margin(Margin::symmetric(8, 4)),
                );
                let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                let add_clicked = theme::icon_button(
                    ui,
                    Icon::Plus,
                    28.0,
                    IconBtnStyle::Secondary,
                    "Create playlist",
                )
                .clicked();
                if (add_clicked || enter) && !new_playlist_name.trim().is_empty() {
                    actions.push(UiAction::CreatePlaylist(new_playlist_name.trim().to_owned()));
                    new_playlist_name.clear();
                }
            });

            ui.add_space(theme::SPACE_SM);

            ScrollArea::vertical()
                .id_salt("playlists_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = theme::SPACE_XS;
                    if library.playlists.is_empty() {
                        ui.add_space(theme::SPACE_XS);
                        ui.label(
                            RichText::new("No playlists yet")
                                .size(theme::TYPE_SMALL)
                                .color(theme::TEXT_MUTED),
                        );
                        return;
                    }
                    for pl in &library.playlists {
                        let selected = *active_view == ActiveView::LocalPlaylist(pl.id);
                        let (clicked_row, clicked_delete) =
                            playlist_row(ui, pl.id, &pl.name, pl.track_count, selected);
                        if clicked_delete {
                            actions.push(UiAction::DeletePlaylist(pl.id));
                        } else if clicked_row {
                            actions.push(UiAction::SelectView(ActiveView::LocalPlaylist(pl.id)));
                        }
                    }
                });
        });
}

/// Full-width playlist row matching `theme::nav_row` geometry.
/// Shows a quiet mono track count at rest and reveals a subtle ghost delete
/// icon on row hover to prevent clutter and accidental clicks.
fn playlist_row(
    ui: &mut Ui,
    playlist_id: i64,
    name: &str,
    track_count: usize,
    selected: bool,
) -> (bool, bool) {
    let width = ui.available_width();
    let (rect, row_resp) =
        ui.allocate_exact_size(Vec2::new(width, theme::ROW_HEIGHT), Sense::click());

    let del_rect = Rect::from_center_size(
        Pos2::new(rect.right() - 16.0, rect.center().y),
        Vec2::splat(22.0),
    );
    let pointer_in_row = ui.rect_contains_pointer(rect);
    let del_id = ui.id().with(("pl_del", playlist_id));

    // Only activate the delete click target while the row is hovered so stray
    // clicks cannot accidentally delete a playlist.
    let del_resp = if pointer_in_row {
        Some(
            ui.interact(del_rect, del_id, Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text("Delete playlist"),
        )
    } else {
        None
    };

    let del_hovered = del_resp.as_ref().is_some_and(|r| r.hovered());
    let del_clicked = del_resp.as_ref().is_some_and(|r| r.clicked());
    let mut row_resp = row_resp.on_hover_cursor(CursorIcon::PointingHand);
    if !del_hovered {
        row_resp = row_resp.on_hover_text(name);
    }
    let row_clicked = row_resp.clicked() && !del_clicked;

    if ui.is_rect_visible(rect) {
        let hover_t = ui
            .ctx()
            .animate_bool(row_resp.id.with("hover"), pointer_in_row);
        let del_hover_t = ui.ctx().animate_bool(del_id.with("hover"), del_hovered);
        let painter = ui.painter();

        if selected {
            painter.rect_filled(rect, CornerRadius::same(theme::RADIUS_MD), theme::BG_RAISED);
            painter.rect_stroke(
                rect,
                CornerRadius::same(theme::RADIUS_MD),
                Stroke::new(1.0_f32, theme::BORDER_SUBTLE),
                StrokeKind::Inside,
            );
            let indicator = Rect::from_min_max(
                Pos2::new(rect.left() + 2.0, rect.top() + 8.0),
                Pos2::new(rect.left() + 4.5, rect.bottom() - 8.0),
            );
            painter.rect_filled(indicator, 2.0, theme::ACCENT);
        } else if hover_t > 0.01 {
            let bg = theme::lerp_color(Color32::TRANSPARENT, theme::BG_HOVER, hover_t * 0.65);
            painter.rect_filled(rect, CornerRadius::same(theme::RADIUS_MD), bg);
        }

        let icon_color = if selected {
            theme::TEXT_PRIMARY
        } else {
            theme::lerp_color(theme::TEXT_MUTED, theme::TEXT_SECONDARY, hover_t)
        };
        let label_color = if selected {
            theme::TEXT_PRIMARY
        } else {
            theme::lerp_color(theme::TEXT_SECONDARY, theme::TEXT_PRIMARY, hover_t)
        };

        let icon_rect = Rect::from_center_size(
            Pos2::new(rect.left() + 18.0, rect.center().y),
            Vec2::splat(15.0),
        );
        theme::paint_icon(painter, icon_rect, Icon::Playlist, icon_color);

        // Right slot: quiet mono count at rest, ghost close icon on hover.
        let right_reserved = if hover_t > 0.35 {
            if del_hover_t > 0.01 {
                let bg = theme::lerp_color(
                    Color32::TRANSPARENT,
                    theme::DANGER_SUBTLE,
                    del_hover_t,
                );
                painter.rect_filled(del_rect, CornerRadius::same(theme::RADIUS_SM), bg);
            }
            let x_color = theme::lerp_color(theme::TEXT_MUTED, theme::DANGER, del_hover_t);
            let x_icon_rect = Rect::from_center_size(del_rect.center(), Vec2::splat(11.0));
            theme::paint_icon(painter, x_icon_rect, Icon::Close, x_color);
            32.0
        } else {
            let count_str = track_count.to_string();
            let galley = painter.layout_no_wrap(
                count_str.clone(),
                FontId::monospace(theme::TYPE_MONO),
                theme::TEXT_MUTED,
            );
            painter.text(
                Pos2::new(rect.right() - 10.0, rect.center().y),
                Align2::RIGHT_CENTER,
                count_str,
                FontId::monospace(theme::TYPE_MONO),
                theme::TEXT_MUTED,
            );
            galley.size().x + 14.0
        };

        let text_left = rect.left() + 34.0;
        let max_text_w = (rect.right() - right_reserved - text_left).max(12.0);
        theme::paint_truncated_text(
            painter,
            Pos2::new(text_left, rect.center().y),
            Align::Center,
            name,
            FontId::proportional(theme::TYPE_BODY),
            label_color,
            max_text_w,
        );
    }

    (row_clicked, del_clicked)
}

fn draw_footer(
    ui: &mut Ui,
    close_to_tray: bool,
    ytdlp_status: &YtDlpStatus,
    ytdlp_up_to_date: bool,
    actions: &mut Vec<UiAction>,
) {
    ui.spacing_mut().item_spacing.y = theme::SPACE_SM;

    // yt-dlp status row
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        match ytdlp_status {
            YtDlpStatus::Checking => {
                theme::status_dot(ui, theme::TEXT_MUTED, 6.0);
                ui.label(
                    RichText::new("Checking yt-dlp")
                        .size(theme::TYPE_SMALL)
                        .color(theme::TEXT_MUTED),
                );
            }
            YtDlpStatus::Updating => {
                ui.spinner();
                ui.label(
                    RichText::new("Updating yt-dlp")
                        .size(theme::TYPE_SMALL)
                        .color(theme::TEXT_SECONDARY),
                );
            }
            YtDlpStatus::Missing => {
                theme::status_dot(ui, theme::WARNING, 6.0);
                let label_w =
                    (ui.available_width() - theme::SIDEBAR_FOOTER_BTN_WIDTH - theme::SPACE_SM)
                        .max(40.0);
                ui.add_sized(
                    [label_w, 18.0],
                    egui::Label::new(
                        RichText::new("yt-dlp missing")
                            .size(theme::TYPE_SMALL)
                            .color(theme::TEXT_PRIMARY),
                    )
                    .truncate(),
                );
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    if theme::ghost_button(ui, "Install", false)
                        .on_hover_text(
                            "Download official yt-dlp from GitHub with SHA-256 verification",
                        )
                        .clicked()
                    {
                        actions.push(UiAction::UpdateYtDlp);
                    }
                });
            }
            YtDlpStatus::Installed { version, managed } => {
                let tag = if *managed { "managed" } else { "PATH" };
                theme::status_dot(ui, theme::SUCCESS, 6.0);
                let label_w = if ytdlp_up_to_date {
                    ui.available_width().max(40.0)
                } else {
                    (ui.available_width() - theme::SIDEBAR_FOOTER_BTN_WIDTH - theme::SPACE_SM)
                        .max(40.0)
                };
                let tooltip = if ytdlp_up_to_date {
                    format!("yt-dlp {version} ({tag} · up to date)")
                } else {
                    format!("yt-dlp {version} ({tag})")
                };
                ui.add_sized(
                    [label_w, 18.0],
                    egui::Label::new(
                        RichText::new(format!("yt-dlp {version}"))
                            .font(FontId::monospace(10.5))
                            .color(theme::TEXT_MUTED),
                    )
                    .truncate(),
                )
                .on_hover_text(tooltip);
                if !ytdlp_up_to_date {
                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        if theme::ghost_button(ui, "Update", false)
                            .on_hover_text("Download latest official yt-dlp (SHA-256 verified)")
                            .clicked()
                        {
                            actions.push(UiAction::UpdateYtDlp);
                        }
                    });
                }
            }
        }
    });

    // System tray toggle (plain label; GPU detail lives in tooltip)
    let mut tray = close_to_tray;
    if ui
        .checkbox(
            &mut tray,
            RichText::new("Close to tray")
                .size(theme::TYPE_SMALL)
                .color(theme::TEXT_SECONDARY),
        )
        .on_hover_text("Hide window to the system tray on close so games keep full GPU headroom")
        .changed()
    {
        actions.push(UiAction::ToggleCloseToTray);
    }

    // Quiet global shortcut reference with keycaps
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        theme::keycap(ui, "Ctrl+Alt");
        ui.label(
            RichText::new("Space · ← → · ↑ ↓")
                .font(FontId::monospace(10.5))
                .color(theme::TEXT_MUTED),
        )
        .on_hover_text("Global hotkeys: Play/Pause, Previous/Next, Volume Down/Up");
    });
}
