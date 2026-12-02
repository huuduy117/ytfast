use std::sync::mpsc;

use tracing::{info, warn};
use tray_icon::menu::{Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

use crate::platform::{PlatformEvent, wake_ui};

fn map_tray_click(event: &TrayIconEvent) -> Option<PlatformEvent> {
    match event {
        TrayIconEvent::Click {
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
            ..
        } => Some(PlatformEvent::ShowWindow),
        _ => None,
    }
}

fn map_menu_id(id: &MenuId) -> Option<PlatformEvent> {
    match id.as_ref() {
        "show" => Some(PlatformEvent::ShowWindow),
        "play_pause" => Some(PlatformEvent::TogglePlayPause),
        "next" => Some(PlatformEvent::NextTrack),
        "prev" => Some(PlatformEvent::PreviousTrack),
        "mini" => Some(PlatformEvent::ToggleMiniMode),
        "quit" => Some(PlatformEvent::Quit),
        _ => None,
    }
}

pub struct TrayHandle {
    _icon: TrayIcon,
}

impl TrayHandle {
    pub fn init(
        tx: mpsc::Sender<PlatformEvent>,
        ctx: egui::Context,
        main_hwnd: Option<isize>,
    ) -> Option<Self> {
        let menu = Menu::new();
        let items: [&dyn tray_icon::menu::IsMenuItem; 8] = [
            &MenuItem::with_id("show", "Show ytfast", true, None),
            &PredefinedMenuItem::separator(),
            &MenuItem::with_id("play_pause", "Play / Pause", true, None),
            &MenuItem::with_id("next", "Next Track", true, None),
            &MenuItem::with_id("prev", "Previous Track", true, None),
            &MenuItem::with_id("mini", "Winamp Mini-Player", true, None),
            &PredefinedMenuItem::separator(),
            &MenuItem::with_id("quit", "Quit ytfast", true, None),
        ];
        if let Err(e) = menu.append_items(&items) {
            warn!("Failed to build tray menu: {e}");
            return None;
        }

        let icon = build_tray_icon()?;
        let tray = match TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_tooltip("ytfast - YouTube Music")
            .with_icon(icon)
            .with_menu_on_left_click(false)
            .build()
        {
            Ok(t) => {
                info!(rect = ?t.rect(), "System tray initialized");
                t
            }
            Err(e) => {
                warn!("System tray unavailable: {e}");
                return None;
            }
        };

        let click_tx = tx.clone();
        let click_ctx = ctx.clone();
        TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
            if let Some(ev) = map_tray_click(&event) {
                info!("Tray left-click received");
                let _ = click_tx.send(ev);
                wake_ui(&click_ctx, main_hwnd);
            }
        }));

        MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |event: MenuEvent| {
            info!(menu_id = ?event.id, "Tray menu event received");
            if let Some(ev) = map_menu_id(&event.id) {
                let _ = tx.send(ev);
                wake_ui(&ctx, main_hwnd);
            }
        })));

        Some(Self { _icon: tray })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_all_tray_menu_ids_and_left_click() {
        assert!(matches!(
            map_menu_id(&MenuId::new("show")),
            Some(PlatformEvent::ShowWindow)
        ));
        assert!(matches!(
            map_menu_id(&MenuId::new("play_pause")),
            Some(PlatformEvent::TogglePlayPause)
        ));
        assert!(matches!(
            map_menu_id(&MenuId::new("next")),
            Some(PlatformEvent::NextTrack)
        ));
        assert!(matches!(
            map_menu_id(&MenuId::new("prev")),
            Some(PlatformEvent::PreviousTrack)
        ));
        assert!(matches!(
            map_menu_id(&MenuId::new("mini")),
            Some(PlatformEvent::ToggleMiniMode)
        ));
        assert!(matches!(
            map_menu_id(&MenuId::new("quit")),
            Some(PlatformEvent::Quit)
        ));
        assert!(map_menu_id(&MenuId::new("unknown")).is_none());

        let click_up = TrayIconEvent::Click {
            id: tray_icon::TrayIconId::new("ytfast"),
            position: tray_icon::dpi::PhysicalPosition::new(0.0, 0.0),
            rect: tray_icon::Rect::default(),
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
        };
        assert!(matches!(
            map_tray_click(&click_up),
            Some(PlatformEvent::ShowWindow)
        ));

        let right_click = TrayIconEvent::Click {
            id: tray_icon::TrayIconId::new("ytfast"),
            position: tray_icon::dpi::PhysicalPosition::new(0.0, 0.0),
            rect: tray_icon::Rect::default(),
            button: MouseButton::Right,
            button_state: MouseButtonState::Up,
        };
        assert!(map_tray_click(&right_click).is_none());
    }
}

/// Generates a clean 32x32 RGBA badge (dark rounded tile + red play triangle) without external files.
fn build_tray_icon() -> Option<Icon> {
    const SIZE: usize = 32;
    let mut rgba = vec![0u8; SIZE * SIZE * 4];

    for y in 0..SIZE {
        for x in 0..SIZE {
            let idx = (y * SIZE + x) * 4;
            let fx = x as f32 + 0.5;
            let fy = y as f32 + 0.5;

            // Rounded square background
            let dx = (fx - 16.0).abs() - 10.0;
            let dy = (fy - 16.0).abs() - 10.0;
            let dist = dx.max(0.0).hypot(dy.max(0.0));
            if dist <= 5.0 {
                // Dark charcoal background
                rgba[idx] = 22;
                rgba[idx + 1] = 24;
                rgba[idx + 2] = 30;
                rgba[idx + 3] = 255;

                // Play triangle centered inside
                let tx = (fx - 11.0) / 12.0;
                let ty = (fy - 16.0).abs() / 8.0;
                if (0.0..=1.0).contains(&tx) && ty <= (1.0 - tx) {
                    rgba[idx] = 235;
                    rgba[idx + 1] = 77;
                    rgba[idx + 2] = 75;
                    rgba[idx + 3] = 255;
                }
            }
        }
    }

    Icon::from_rgba(rgba, SIZE as u32, SIZE as u32).ok()
}
