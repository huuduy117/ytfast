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

fn native_tray_icon_size() -> u32 {
    #[cfg(target_os = "windows")]
    {
        const SM_CXSMICON: i32 = 49;
        #[link(name = "user32")]
        unsafe extern "system" {
            fn GetSystemMetrics(n_index: i32) -> i32;
        }
        let metrics = unsafe { GetSystemMetrics(SM_CXSMICON) };
        if metrics > 0 {
            return metrics.clamp(16, 64) as u32;
        }
    }
    32
}

fn build_tray_icon() -> Option<Icon> {
    #[cfg(target_os = "windows")]
    if let Ok(icon) = Icon::from_resource(1, None) {
        return Some(icon);
    }

    build_tray_icon_from_png()
}

fn build_tray_icon_from_png() -> Option<Icon> {
    let size = native_tray_icon_size();
    let (rgba, w, h) = crate::assets::load_tray_icon_rgba(size)?;
    Icon::from_rgba(rgba, w, h).ok()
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

    #[test]
    fn builds_tray_icon_from_embedded_assets() {
        assert!(build_tray_icon_from_png().is_some());
        assert!(build_tray_icon().is_some());
    }
}
