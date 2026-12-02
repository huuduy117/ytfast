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
    pub const SW_MINIMIZE: i32 = 6;
    pub const SW_RESTORE: i32 = 9;
    pub const CLSCTX_INPROC_SERVER: u32 = 0x1;
    pub const COINIT_APARTMENTTHREADED: u32 = 0x2;

    #[repr(C)]
    pub struct GUID {
        pub data1: u32,
        pub data2: u16,
        pub data3: u16,
        pub data4: [u8; 8],
    }

    pub const CLSID_TASKBAR_LIST: GUID = GUID {
        data1: 0x56FD_F344,
        data2: 0xFD6D,
        data3: 0x11D0,
        data4: [0x95, 0x8A, 0x00, 0x60, 0x97, 0xC9, 0xA0, 0x90],
    };

    pub const IID_ITASKBAR_LIST: GUID = GUID {
        data1: 0x56FD_F342,
        data2: 0xFD6D,
        data3: 0x11D0,
        data4: [0x95, 0x8A, 0x00, 0x60, 0x97, 0xC9, 0xA0, 0x90],
    };

    #[repr(C)]
    pub struct ITaskbarListVtbl {
        pub query_interface:
            unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> i32,
        pub add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
        pub release: unsafe extern "system" fn(*mut c_void) -> u32,
        pub hr_init: unsafe extern "system" fn(*mut c_void) -> i32,
        pub add_tab: unsafe extern "system" fn(*mut c_void, *mut c_void) -> i32,
        pub delete_tab: unsafe extern "system" fn(*mut c_void, *mut c_void) -> i32,
        pub activate_tab: unsafe extern "system" fn(*mut c_void, *mut c_void) -> i32,
        pub set_active_alt: unsafe extern "system" fn(*mut c_void, *mut c_void) -> i32,
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        pub fn IsIconic(hwnd: *mut c_void) -> i32;
        pub fn PostMessageW(hwnd: *mut c_void, msg: u32, wparam: usize, lparam: isize) -> i32;
        pub fn ShowWindow(hwnd: *mut c_void, cmd_show: i32) -> i32;
        pub fn SetForegroundWindow(hwnd: *mut c_void) -> i32;
    }

    #[link(name = "ole32")]
    unsafe extern "system" {
        pub fn CoInitializeEx(pv_reserved: *mut c_void, dw_co_init: u32) -> i32;
        pub fn CoUninitialize();
        pub fn CoCreateInstance(
            rclsid: *const GUID,
            p_unk_outer: *mut c_void,
            dw_cls_context: u32,
            riid: *const GUID,
            ppv: *mut *mut c_void,
        ) -> i32;
    }

    /// Shows or removes `hwnd`'s button on the Windows taskbar via `ITaskbarList`.
    pub unsafe fn set_taskbar_tab(hwnd: *mut c_void, show: bool) {
        let hr_init = unsafe { CoInitializeEx(std::ptr::null_mut(), COINIT_APARTMENTTHREADED) };
        let should_uninit = hr_init == 0 || hr_init == 1; // S_OK or S_FALSE

        let mut obj: *mut c_void = std::ptr::null_mut();
        let hr = unsafe {
            CoCreateInstance(
                &CLSID_TASKBAR_LIST,
                std::ptr::null_mut(),
                CLSCTX_INPROC_SERVER,
                &IID_ITASKBAR_LIST,
                &mut obj,
            )
        };
        if hr >= 0 && !obj.is_null() {
            let vtbl = unsafe { *(obj as *const *const ITaskbarListVtbl) };
            if !vtbl.is_null() && unsafe { ((*vtbl).hr_init)(obj) } >= 0 {
                if show {
                    unsafe { ((*vtbl).add_tab)(obj, hwnd) };
                } else {
                    unsafe { ((*vtbl).delete_tab)(obj, hwnd) };
                }
            }
            if !vtbl.is_null() {
                unsafe { ((*vtbl).release)(obj) };
            }
        }

        if should_uninit {
            unsafe { CoUninitialize() };
        }
    }
}

pub fn extract_main_hwnd(cc: &eframe::CreationContext<'_>) -> Option<isize> {
    cc.window_handle().ok().and_then(|h| match h.as_raw() {
        #[cfg(target_os = "windows")]
        RawWindowHandle::Win32(win) => Some(win.hwnd.get()),
        _ => None,
    })
}

/// Minimizes the window and removes its taskbar button via `ITaskbarList::DeleteTab`
/// instead of using `SW_HIDE` / `ViewportCommand::Visible(false)`.
///
/// Keeping the HWND minimized (not `SW_HIDE`) lets `eframe`/`winit` sleep cleanly at
/// ~0.0-0.3% CPU / 0% GPU without triggering Windows' hidden-window redraw spin loop.
pub fn hide_to_tray_native(main_hwnd: Option<isize>) {
    #[cfg(target_os = "windows")]
    if let Some(hwnd) = main_hwnd {
        let raw = hwnd as *mut c_void;
        unsafe {
            win32::ShowWindow(raw, win32::SW_MINIMIZE);
            win32::set_taskbar_tab(raw, false);
        }
    }
    #[cfg(not(target_os = "windows"))]
    let _ = main_hwnd;
}

/// Restores the taskbar button via `ITaskbarList::AddTab`, un-minimizes, and focuses the window.
pub fn restore_from_tray_native(main_hwnd: Option<isize>) {
    #[cfg(target_os = "windows")]
    if let Some(hwnd) = main_hwnd {
        let raw = hwnd as *mut c_void;
        unsafe {
            win32::set_taskbar_tab(raw, true);
            win32::ShowWindow(raw, win32::SW_RESTORE);
            win32::SetForegroundWindow(raw);
        }
    }
    #[cfg(not(target_os = "windows"))]
    let _ = main_hwnd;
}

/// Wakes `eframe` so tray actions, hotkeys, and track transitions execute even when minimized.
pub fn wake_ui(ctx: &egui::Context, main_hwnd: Option<isize>) {
    #[cfg(target_os = "windows")]
    if let Some(hwnd) = main_hwnd {
        let raw = hwnd as *mut c_void;
        unsafe {
            if win32::IsIconic(raw) != 0 {
                // On minimized HWNDs, Windows skips RedrawWindow/WM_PAINT synthesis;
                // an explicit posted WM_PAINT triggers winit's RedrawRequested once
                // so update() processes the event and returns cleanly to ControlFlow::Wait.
                win32::PostMessageW(raw, win32::WM_PAINT, 0, 0);
                return;
            }
        }
    }
    ctx.request_repaint();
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
