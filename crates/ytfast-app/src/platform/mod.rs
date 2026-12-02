pub mod hotkeys;
pub mod media_keys;
pub mod tray;

use std::ffi::c_void;
use std::sync::mpsc;

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use ytfast_core::{PlaybackSnapshot, Track};

#[derive(Clone, Debug)]
pub enum PlatformEvent {
    ShowWindow,
    TogglePlayPause,
    Play,
    Pause,
    Stop,
    NextTrack,
    PreviousTrack,
    VolumeDelta(f32),
    ToggleMiniMode,
    Quit,
}

#[cfg(target_os = "windows")]
mod win32 {
    use std::ffi::c_void;

    pub const WM_SIZE: u32 = 0x0005;
    pub const SW_SHOW: i32 = 5;

    #[repr(C)]
    #[derive(Default)]
    pub struct RECT {
        pub left: i32,
        pub top: i32,
        pub right: i32,
        pub bottom: i32,
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        pub fn IsWindowVisible(hwnd: *mut c_void) -> i32;
        pub fn GetClientRect(hwnd: *mut c_void, rect: *mut RECT) -> i32;
        pub fn PostMessageW(hwnd: *mut c_void, msg: u32, wparam: usize, lparam: isize) -> i32;
        pub fn ShowWindow(hwnd: *mut c_void, cmd_show: i32) -> i32;
        pub fn SetForegroundWindow(hwnd: *mut c_void) -> i32;
    }
}

pub fn extract_main_hwnd(cc: &eframe::CreationContext<'_>) -> Option<isize> {
    cc.window_handle().ok().and_then(|h| match h.as_raw() {
        #[cfg(target_os = "windows")]
        RawWindowHandle::Win32(win) => Some(win.hwnd.get()),
        _ => None,
    })
}

/// Wakes `eframe` even when the window is hidden in the Windows System Tray (`SW_HIDE`).
///
/// On Windows, `RedrawWindow` and `WM_PAINT` are ignored for hidden windows, while
/// `WM_SIZE` with the existing client size triggers `eframe`'s synchronous `RepaintNow`
/// path so tray actions, hotkeys, and track transitions execute while staying 100% hidden.
pub fn wake_ui(ctx: &egui::Context, main_hwnd: Option<isize>) {
    ctx.request_repaint();
    #[cfg(target_os = "windows")]
    if let Some(hwnd) = main_hwnd {
        let raw = hwnd as *mut c_void;
        unsafe {
            if win32::IsWindowVisible(raw) == 0 {
                let mut rect = win32::RECT::default();
                let (w, h) = if win32::GetClientRect(raw, &mut rect) != 0 {
                    (
                        (rect.right - rect.left).max(1) as usize,
                        (rect.bottom - rect.top).max(1) as usize,
                    )
                } else {
                    (1140, 680)
                };
                let lparam = ((h << 16) | (w & 0xFFFF)) as isize;
                win32::PostMessageW(raw, win32::WM_SIZE, 0, lparam);
            }
        }
    }
}

pub fn show_window_native(main_hwnd: Option<isize>) {
    #[cfg(target_os = "windows")]
    if let Some(hwnd) = main_hwnd {
        let raw = hwnd as *mut c_void;
        unsafe {
            win32::ShowWindow(raw, win32::SW_SHOW);
            win32::SetForegroundWindow(raw);
        }
    }
}

/// Holds OS-level handles (System Tray, SMTC Media Controls, Global Hotkeys) alive for the app.
pub struct PlatformHost {
    main_hwnd: Option<isize>,
    tray: Option<tray::TrayHandle>,
    media: Option<media_keys::MediaKeysHandle>,
    hotkeys: Option<hotkeys::HotkeysHandle>,
    rx: mpsc::Receiver<PlatformEvent>,
}

impl PlatformHost {
    pub fn init(cc: &eframe::CreationContext<'_>) -> Self {
        let (tx, rx) = mpsc::channel();
        let ctx = cc.egui_ctx.clone();
        let main_hwnd = extract_main_hwnd(cc);

        let tray = tray::TrayHandle::init(tx.clone(), ctx.clone(), main_hwnd);
        let media = media_keys::MediaKeysHandle::init(cc, tx.clone(), ctx.clone(), main_hwnd);
        let hotkeys = hotkeys::HotkeysHandle::init(tx, ctx, main_hwnd);

        Self {
            main_hwnd,
            tray,
            media,
            hotkeys,
            rx,
        }
    }

    pub fn main_hwnd(&self) -> Option<isize> {
        self.main_hwnd
    }

    pub fn has_tray(&self) -> bool {
        self.tray.is_some()
    }

    pub fn poll_events(&self) -> Vec<PlatformEvent> {
        let mut out = Vec::new();
        while let Ok(ev) = self.rx.try_recv() {
            out.push(ev);
        }
        out
    }

    pub fn sync_media(&mut self, track: Option<&Track>, snapshot: &PlaybackSnapshot) {
        if let Some(media) = &mut self.media {
            media.sync(track, snapshot);
        }
    }

    /// Explicitly drops OS handles before `eframe` exits so Windows removes the tray icon cleanly.
    pub fn shutdown(&mut self) {
        self.hotkeys = None;
        self.media = None;
        self.tray = None;
    }
}
