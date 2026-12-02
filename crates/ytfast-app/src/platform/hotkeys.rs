use std::sync::mpsc;

use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use tracing::warn;

use crate::platform::{PlatformEvent, wake_ui};

/// Default gaming-friendly global hotkeys (Ctrl+Alt+... avoids most in-game bindings).
pub struct HotkeysHandle {
    _manager: GlobalHotKeyManager,
}

impl HotkeysHandle {
    pub fn init(
        tx: mpsc::Sender<PlatformEvent>,
        ctx: egui::Context,
        main_hwnd: Option<isize>,
    ) -> Option<Self> {
        let manager = match GlobalHotKeyManager::new() {
            Ok(m) => m,
            Err(e) => {
                warn!("Global hotkeys unavailable: {e}");
                return None;
            }
        };

        let mods = Some(Modifiers::CONTROL | Modifiers::ALT);
        let hk_play = HotKey::new(mods, Code::Space);
        let hk_next = HotKey::new(mods, Code::ArrowRight);
        let hk_prev = HotKey::new(mods, Code::ArrowLeft);
        let hk_vol_up = HotKey::new(mods, Code::ArrowUp);
        let hk_vol_down = HotKey::new(mods, Code::ArrowDown);

        for (label, hk) in [
            ("Ctrl+Alt+Space", hk_play),
            ("Ctrl+Alt+Right", hk_next),
            ("Ctrl+Alt+Left", hk_prev),
            ("Ctrl+Alt+Up", hk_vol_up),
            ("Ctrl+Alt+Down", hk_vol_down),
        ] {
            if let Err(e) = manager.register(hk) {
                warn!("Could not register global hotkey {label}: {e}");
            }
        }

        let id_play = hk_play.id();
        let id_next = hk_next.id();
        let id_prev = hk_prev.id();
        let id_vol_up = hk_vol_up.id();
        let id_vol_down = hk_vol_down.id();

        GlobalHotKeyEvent::set_event_handler(Some(move |event: GlobalHotKeyEvent| {
            if event.state != HotKeyState::Pressed {
                return;
            }
            let mapped = if event.id == id_play {
                Some(PlatformEvent::TogglePlayPause)
            } else if event.id == id_next {
                Some(PlatformEvent::NextTrack)
            } else if event.id == id_prev {
                Some(PlatformEvent::PreviousTrack)
            } else if event.id == id_vol_up {
                Some(PlatformEvent::VolumeDelta(0.05))
            } else if event.id == id_vol_down {
                Some(PlatformEvent::VolumeDelta(-0.05))
            } else {
                None
            };
            if let Some(ev) = mapped {
                let _ = tx.send(ev);
                wake_ui(&ctx, main_hwnd);
            }
        }));

        Some(Self { _manager: manager })
    }
}
