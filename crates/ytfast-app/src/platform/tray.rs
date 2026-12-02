use std::sync::mpsc;

use tracing::warn;
use tray_icon::menu::{Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

use crate::platform::PlatformEvent;

pub struct TrayHandle {
    _icon: TrayIcon,
}

impl TrayHandle {
    pub fn init(tx: mpsc::Sender<PlatformEvent>, ctx: egui::Context) -> Option<Self> {
        let id_show = MenuId::new("show");
        let id_play = MenuId::new("play_pause");
        let id_next = MenuId::new("next");
        let id_prev = MenuId::new("prev");
        let id_mini = MenuId::new("mini");
        let id_quit = MenuId::new("quit");

        let menu = Menu::new();
        let items: [&dyn tray_icon::menu::IsMenuItem; 8] = [
            &MenuItem::with_id(id_show.clone(), "Show ytfast", true, None),
            &PredefinedMenuItem::separator(),
            &MenuItem::with_id(id_play.clone(), "Play / Pause", true, None),
            &MenuItem::with_id(id_next.clone(), "Next Track", true, None),
            &MenuItem::with_id(id_prev.clone(), "Previous Track", true, None),
            &MenuItem::with_id(id_mini.clone(), "Winamp Mini-Player", true, None),
            &PredefinedMenuItem::separator(),
            &MenuItem::with_id(id_quit.clone(), "Quit ytfast", true, None),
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
            Ok(t) => t,
            Err(e) => {
                warn!("System tray unavailable: {e}");
                return None;
            }
        };

        let click_tx = tx.clone();
        let click_ctx = ctx.clone();
        TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                let _ = click_tx.send(PlatformEvent::ShowWindow);
                click_ctx.request_repaint();
            }
        }));

        MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
            let mapped = if event.id == id_show {
                Some(PlatformEvent::ShowWindow)
            } else if event.id == id_play {
                Some(PlatformEvent::TogglePlayPause)
            } else if event.id == id_next {
                Some(PlatformEvent::NextTrack)
            } else if event.id == id_prev {
                Some(PlatformEvent::PreviousTrack)
            } else if event.id == id_mini {
                Some(PlatformEvent::ToggleMiniMode)
            } else if event.id == id_quit {
                Some(PlatformEvent::Quit)
            } else {
                None
            };
            if let Some(ev) = mapped {
                let _ = tx.send(ev);
                ctx.request_repaint();
            }
        }));

        Some(Self { _icon: tray })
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
