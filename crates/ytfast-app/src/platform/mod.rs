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

    pub const WM_PAINT: u32 = 0x000F;
    pub const SW_SHOW: i32 = 5;
    pub const RDW_VALIDATE: u32 = 0x0008;
    pub const RDW_NOINTERNALPAINT: u32 = 0x0010;

    #[link(name = "user32")]
    unsafe extern "system" {
        pub fn IsWindowVisible(hwnd: *mut c_void) -> i32;
        pub fn PostMessageW(hwnd: *mut c_void, msg: u32, wparam: usize, lparam: isize) -> i32;
        pub fn RedrawWindow(
            hwnd: *mut c_void,
            lprc_update: *const c_void,
            hrgn_update: *mut c_void,
            flags: u32,
        ) -> i32;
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

#[cfg(target_os = "windows")]
unsafe fn post_hidden_paint(raw: *mut c_void) {
    unsafe {
        // Clear any stale RDW_INTERNALPAINT / dirty region, then post an explicit WM_PAINT.
        // Unlike RedrawWindow(RDW_INTERNALPAINT) (which Windows ignores on SW_HIDE windows),
        // an explicit PostMessageW(WM_PAINT) reaches winit's WndProc directly, emitting
        // WindowEvent::RedrawRequested so eframe runs update() AND clears its internal
        // pending-redraw state -> ControlFlow::Wait (0% CPU).
        win32::RedrawWindow(
            raw,
            std::ptr::null(),
            std::ptr::null_mut(),
            win32::RDW_VALIDATE | win32::RDW_NOINTERNALPAINT,
        );
        win32::PostMessageW(raw, win32::WM_PAINT, 0, 0);
    }
}

/// Flushes any pending `eframe` redraw on a hidden (`SW_HIDE`) Windows HWND via explicit `WM_PAINT`.
///
/// When `ViewportCommand::Visible(false)` hides the window, `ShowWindow(SW_HIDE)` fires
/// `Focused(false)` / `CursorLeft` and leaves a pending redraw in `eframe`. Because Windows
/// never synthesizes `WM_PAINT` for hidden windows, `winit::about_to_wait` would otherwise spin
/// `ControlFlow::WaitUntil` at 100% of one logical CPU core. Posting explicit `WM_PAINT` triggers
/// `WindowEvent::RedrawRequested`, lets `update()` run empty while hidden, and cleanly transitions
/// `eframe` back into `ControlFlow::Wait` (0% CPU).
pub fn post_hidden_flush(main_hwnd: Option<isize>, only_if_already_hidden: bool) {
    #[cfg(target_os = "windows")]
    if let Some(hwnd) = main_hwnd {
        let raw = hwnd as *mut c_void;
        unsafe {
            if !only_if_already_hidden || win32::IsWindowVisible(raw) == 0 {
                post_hidden_paint(raw);
            }
        }
    }
    #[cfg(not(target_os = "windows"))]
    let _ = (main_hwnd, only_if_already_hidden);
}

/// Wakes `eframe` even when the window is hidden in the Windows System Tray (`SW_HIDE`).
///
/// When hidden on Windows, we MUST NOT call `ctx.request_repaint()` because `UserEvent::RequestRepaint`
/// schedules `RedrawWindow` (ignored by Windows on hidden windows), leaving `eframe` spinning one CPU
/// core. Posting an explicit `WM_PAINT` directly triggers `WindowEvent::RedrawRequested` cleanly.
pub fn wake_ui(ctx: &egui::Context, main_hwnd: Option<isize>) {
    #[cfg(target_os = "windows")]
    if let Some(hwnd) = main_hwnd {
        let raw = hwnd as *mut c_void;
        unsafe {
            if win32::IsWindowVisible(raw) == 0 {
                post_hidden_paint(raw);
                return;
            }
        }
    }
    ctx.request_repaint();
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
