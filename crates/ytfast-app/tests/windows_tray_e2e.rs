#![cfg(target_os = "windows")]

use std::ffi::c_void;
use std::fs;
use std::path::PathBuf;
use std::process::{Child, Command};
use std::thread;
use std::time::{Duration, Instant};

type HWND = *mut c_void;
type BOOL = i32;
type LPARAM = isize;
type WPARAM = usize;

const WM_CLOSE: u32 = 0x0010;
const WM_COMMAND: u32 = 0x0111;
const WM_LBUTTONUP: isize = 0x0202;
const WM_USER_TRAYICON: u32 = 6002;

// Deterministic Win32 command IDs assigned by muda 0.22 COMMAND_IDS (starts at 1000;
// every MenuItem and PredefinedMenuItem::separator() allocates one sequential ID):
// 1000 = "Show ytfast"
// 1001 = separator
// 1002 = "Play / Pause"
// 1003 = "Next Track"
// 1004 = "Previous Track"
// 1005 = "Winamp Mini-Player"
// 1006 = separator
// 1007 = "Quit ytfast"
const CMD_SHOW: usize = 1000;
const CMD_PLAY_PAUSE: usize = 1002;
const CMD_NEXT: usize = 1003;
const CMD_PREV: usize = 1004;
const CMD_MINI: usize = 1005;
const CMD_QUIT: usize = 1007;

#[repr(C)]
#[derive(Default, Debug, Clone, Copy)]
struct RECT {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

impl RECT {
    fn width(self) -> i32 {
        self.right - self.left
    }
    fn height(self) -> i32 {
        self.bottom - self.top
    }
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct FILETIME {
    dw_low_date_time: u32,
    dw_high_date_time: u32,
}

impl FILETIME {
    fn to_u64(self) -> u64 {
        (u64::from(self.dw_high_date_time) << 32) | u64::from(self.dw_low_date_time)
    }
}

const THREAD_QUERY_LIMITED_INFORMATION: u32 = 0x0800;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetProcessTimes(
        hprocess: HWND,
        creation: *mut FILETIME,
        exit: *mut FILETIME,
        kernel: *mut FILETIME,
        user: *mut FILETIME,
    ) -> BOOL;
    fn OpenThread(desired_access: u32, inherit_handle: BOOL, thread_id: u32) -> HWND;
    fn GetThreadTimes(
        hthread: HWND,
        creation: *mut FILETIME,
        exit: *mut FILETIME,
        kernel: *mut FILETIME,
        user: *mut FILETIME,
    ) -> BOOL;
    fn CloseHandle(handle: HWND) -> BOOL;
}

fn thread_cpu_ms(tid: u32) -> u64 {
    let h = unsafe { OpenThread(THREAD_QUERY_LIMITED_INFORMATION, 0, tid) };
    if h.is_null() {
        return 0;
    }
    let (mut c, mut e, mut k, mut u) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    let ok = unsafe { GetThreadTimes(h, &mut c, &mut e, &mut k, &mut u) };
    unsafe { CloseHandle(h) };
    if ok == 0 {
        return 0;
    }
    (k.to_u64() + u.to_u64()) / 10_000
}

/// Returns total process CPU time (kernel + user) in milliseconds.
fn process_cpu_ms(child: &Child) -> u64 {
    use std::os::windows::io::AsRawHandle;
    let mut creation = FILETIME::default();
    let mut exit = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    let ok = unsafe {
        GetProcessTimes(
            child.as_raw_handle() as HWND,
            &mut creation,
            &mut exit,
            &mut kernel,
            &mut user,
        )
    };
    assert!(ok != 0, "GetProcessTimes failed");
    // FILETIME ticks are 100 ns intervals -> 10_000 ticks per millisecond.
    (kernel.to_u64() + user.to_u64()) / 10_000
}

#[link(name = "user32")]
unsafe extern "system" {
    fn EnumWindows(
        cb: unsafe extern "system" fn(HWND, LPARAM) -> BOOL,
        lparam: LPARAM,
    ) -> BOOL;
    fn GetWindowThreadProcessId(hwnd: HWND, pid: *mut u32) -> u32;
    fn GetClassNameW(hwnd: HWND, buf: *mut u16, max_count: i32) -> i32;
    fn GetWindowTextW(hwnd: HWND, buf: *mut u16, max_count: i32) -> i32;
    fn IsWindow(hwnd: HWND) -> BOOL;
    fn IsWindowVisible(hwnd: HWND) -> BOOL;
    fn IsIconic(hwnd: HWND) -> BOOL;
    fn GetWindowRect(hwnd: HWND, rect: *mut RECT) -> BOOL;
    fn GetClientRect(hwnd: HWND, rect: *mut RECT) -> BOOL;
    fn PostMessageW(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> BOOL;
    fn SendMessageW(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> isize;
    fn FindWindowW(class_name: *const u16, window_name: *const u16) -> HWND;
}

fn has_shell_taskbar() -> bool {
    let class: Vec<u16> = "Shell_TrayWnd\0".encode_utf16().collect();
    let hwnd = unsafe { FindWindowW(class.as_ptr(), std::ptr::null()) };
    !hwnd.is_null()
}

struct EnumQuery {
    pid: u32,
    main_hwnd: Option<HWND>,
    tray_hwnd: Option<HWND>,
}

unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let query = unsafe { &mut *(lparam as *mut EnumQuery) };
    let mut win_pid: u32 = 0;
    unsafe { GetWindowThreadProcessId(hwnd, &mut win_pid) };
    if win_pid != query.pid {
        return 1;
    }

    let mut class_buf = [0u16; 128];
    let class_len = unsafe { GetClassNameW(hwnd, class_buf.as_mut_ptr(), class_buf.len() as i32) };
    let class_name = if class_len > 0 {
        String::from_utf16_lossy(&class_buf[..class_len as usize])
    } else {
        String::new()
    };

    if class_name == "tray_icon_app" {
        query.tray_hwnd = Some(hwnd);
        return 1;
    }

    let mut title_buf = [0u16; 128];
    let title_len = unsafe { GetWindowTextW(hwnd, title_buf.as_mut_ptr(), title_buf.len() as i32) };
    let title = if title_len > 0 {
        String::from_utf16_lossy(&title_buf[..title_len as usize])
    } else {
        String::new()
    };

    if title == "ytfast" {
        query.main_hwnd = Some(hwnd);
    }
    1
}

fn find_windows(pid: u32) -> (Option<HWND>, Option<HWND>) {
    let mut query = EnumQuery {
        pid,
        main_hwnd: None,
        tray_hwnd: None,
    };
    unsafe {
        EnumWindows(enum_proc, (&mut query as *mut EnumQuery) as LPARAM);
    }
    (query.main_hwnd, query.tray_hwnd)
}

fn is_visible(hwnd: HWND) -> bool {
    unsafe { IsWindowVisible(hwnd) != 0 && IsIconic(hwnd) == 0 }
}

fn is_hidden_to_tray(hwnd: HWND) -> bool {
    unsafe { IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 }
}

fn window_exists(hwnd: HWND) -> bool {
    unsafe { IsWindow(hwnd) != 0 }
}

fn window_rect(hwnd: HWND) -> RECT {
    let mut rect = RECT::default();
    unsafe {
        GetWindowRect(hwnd, &mut rect);
    }
    rect
}

fn titlebar_height(hwnd: HWND) -> i32 {
    let win = window_rect(hwnd);
    let mut client = RECT::default();
    unsafe {
        GetClientRect(hwnd, &mut client);
    }
    win.height() - client.height()
}

fn post(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) {
    let ok = unsafe { PostMessageW(hwnd, msg, wparam, lparam) };
    assert!(ok != 0, "PostMessageW(msg=0x{msg:x}) failed");
}

fn send_cmd(tray_hwnd: HWND, cmd_id: usize) {
    unsafe {
        SendMessageW(tray_hwnd, WM_COMMAND, cmd_id, 0);
    }
}

fn wait_until(timeout: Duration, mut pred: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < timeout {
        if pred() {
            return true;
        }
        thread::sleep(Duration::from_millis(50));
    }
    false
}

struct AppHarness {
    child: Child,
    data_dir: PathBuf,
}

impl AppHarness {
    fn launch(test_name: &str, close_to_tray: bool) -> Self {
        let data_dir = std::env::temp_dir().join(format!(
            "ytfast-e2e-{}-{}-{}",
            test_name,
            std::process::id(),
            Instant::now().elapsed().as_nanos()
        ));
        fs::create_dir_all(&data_dir).expect("create isolated YTFAST_DATA_DIR");
        let settings_json = format!(r#"{{"close_to_tray": {close_to_tray}}}"#);
        fs::write(data_dir.join("settings.json"), settings_json).expect("write settings.json");

        let exe = env!("CARGO_BIN_EXE_ytfast");
        let child = Command::new(exe)
            .env("YTFAST_DATA_DIR", &data_dir)
            .env("RUST_LOG", "ytfast=info")
            .spawn()
            .expect("spawn ytfast.exe");

        Self { child, data_dir }
    }

    fn pid(&self) -> u32 {
        self.child.id()
    }

    fn wait_for_windows(&self) -> (HWND, HWND) {
        let mut found = None;
        let ok = wait_until(Duration::from_secs(10), || {
            let (main, tray) = find_windows(self.pid());
            if let (Some(m), Some(t)) = (main, tray) {
                if is_visible(m) {
                    found = Some((m, t));
                    return true;
                }
            }
            false
        });
        assert!(ok, "ytfast main window and tray_icon_app did not appear in time");
        found.unwrap()
    }

    fn wait_exit(&mut self, timeout: Duration) -> Option<std::process::ExitStatus> {
        let start = Instant::now();
        while start.elapsed() < timeout {
            if let Some(status) = self.child.try_wait().expect("try_wait") {
                return Some(status);
            }
            thread::sleep(Duration::from_millis(50));
        }
        None
    }
}

impl Drop for AppHarness {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = fs::remove_dir_all(&self.data_dir);
    }
}

#[test]
fn windows_tray_full_lifecycle_e2e() {
    let mut app = AppHarness::launch("lifecycle", true);
    let (main_hwnd, tray_hwnd) = app.wait_for_windows();
    let initial_rect = window_rect(main_hwnd);
    assert!(
        initial_rect.width() >= 900 && initial_rect.height() >= 500,
        "unexpected initial main window size: {initial_rect:?}"
    );
    assert!(
        titlebar_height(main_hwnd) >= 20,
        "main window should start decorated with a title bar (non-client height={})",
        titlebar_height(main_hwnd)
    );

    // 1. Close window (WM_CLOSE) -> must minimize/hide to tray, NOT exit.
    post(main_hwnd, WM_CLOSE, 0, 0);
    assert!(
        wait_until(Duration::from_secs(5), || is_hidden_to_tray(main_hwnd)),
        "WM_CLOSE with close_to_tray=true should hide/minimize the main window to tray"
    );
    assert!(
        app.child.try_wait().unwrap().is_none(),
        "process must stay alive after closing to tray"
    );
    assert!(
        window_exists(tray_hwnd),
        "tray_icon_app window must remain registered while hidden"
    );

    // 2. Right-click menu "Show ytfast" while hidden -> must restore visible window!
    send_cmd(tray_hwnd, CMD_SHOW);
    assert!(
        wait_until(Duration::from_secs(5), || is_visible(main_hwnd)),
        "tray menu 'Show ytfast' must restore window from hidden state"
    );

    // 3. Left-click tray icon while hidden -> requires explorer.exe Shell_TrayWnd
    //    (Shell_NotifyIconGetRect returns E_FAIL on isolated desktops without explorer).
    if has_shell_taskbar() {
        post(main_hwnd, WM_CLOSE, 0, 0);
        assert!(
            wait_until(Duration::from_secs(5), || is_hidden_to_tray(main_hwnd)),
            "second WM_CLOSE must hide window to tray"
        );
        post(tray_hwnd, WM_USER_TRAYICON, 0, WM_LBUTTONUP);
        assert!(
            wait_until(Duration::from_secs(5), || is_visible(main_hwnd)),
            "left-clicking the tray icon while hidden must restore the main window"
        );
    } else {
        eprintln!(
            "[note] Shell_TrayWnd not present on this isolated desktop; skipping Shell_NotifyIconGetRect left-click step"
        );
    }

    // 4. Close to tray, then send playback menu actions (Play/Pause, Next, Previous):
    //    must keep process alive and NOT steal focus / unhide the window while gaming!
    post(main_hwnd, WM_CLOSE, 0, 0);
    assert!(wait_until(Duration::from_secs(5), || is_hidden_to_tray(main_hwnd)));
    send_cmd(tray_hwnd, CMD_PLAY_PAUSE);
    send_cmd(tray_hwnd, CMD_NEXT);
    send_cmd(tray_hwnd, CMD_PREV);
    thread::sleep(Duration::from_millis(300));
    assert!(
        app.child.try_wait().unwrap().is_none(),
        "playback tray actions must not crash process"
    );
    assert!(
        is_hidden_to_tray(main_hwnd),
        "playback tray actions while hidden must keep window hidden (no focus steal)"
    );

    // 5. Tray menu "Winamp Mini-Player" while hidden -> must unhide, drop titlebar, and shrink!
    send_cmd(tray_hwnd, CMD_MINI);
    assert!(
        wait_until(Duration::from_secs(5), || {
            is_visible(main_hwnd)
                && titlebar_height(main_hwnd) <= 2
                && window_rect(main_hwnd).width() < 700
        }),
        "tray menu 'Winamp Mini-Player' must show undecorated compact mini window (visible={}, rect={:?}, titlebar_h={})",
        is_visible(main_hwnd),
        window_rect(main_hwnd),
        titlebar_height(main_hwnd)
    );

    // 6. Toggle "Winamp Mini-Player" off via tray menu -> restores decorated full window.
    send_cmd(tray_hwnd, CMD_MINI);
    assert!(
        wait_until(Duration::from_secs(5), || {
            titlebar_height(main_hwnd) >= 20 && window_rect(main_hwnd).width() >= 900
        }),
        "toggling 'Winamp Mini-Player' off must restore full decorated window (visible={}, rect={:?}, titlebar_h={})",
        is_visible(main_hwnd),
        window_rect(main_hwnd),
        titlebar_height(main_hwnd)
    );

    // 7. Close to tray, then click "Quit ytfast" from tray menu while hidden -> clean exit code 0!
    post(main_hwnd, WM_CLOSE, 0, 0);
    assert!(wait_until(Duration::from_secs(5), || is_hidden_to_tray(main_hwnd)));
    send_cmd(tray_hwnd, CMD_QUIT);
    let status = app
        .wait_exit(Duration::from_secs(5))
        .expect("tray menu 'Quit ytfast' while hidden must cleanly terminate ytfast.exe");
    assert!(
        status.success(),
        "ytfast.exe should exit with code 0 on tray Quit, got {status}"
    );
    assert!(
        !window_exists(tray_hwnd),
        "tray_icon_app HWND must be destroyed on exit (no ghost tray icon)"
    );
}

#[test]
fn close_exits_immediately_when_close_to_tray_disabled() {
    let mut app = AppHarness::launch("close_disabled", false);
    let (main_hwnd, tray_hwnd) = app.wait_for_windows();

    post(main_hwnd, WM_CLOSE, 0, 0);
    let status = app
        .wait_exit(Duration::from_secs(5))
        .expect("WM_CLOSE with close_to_tray=false must exit ytfast.exe immediately");
    assert!(status.success(), "expected clean exit code 0, got {status}");
    assert!(
        !window_exists(tray_hwnd),
        "tray icon must be cleaned up on normal close"
    );
}

#[test]
fn hidden_tray_window_does_not_spin_cpu() {
    let mut app = AppHarness::launch("hidden_cpu", true);
    let (main_hwnd, tray_hwnd) = app.wait_for_windows();

    // Hide to tray via WM_CLOSE
    post(main_hwnd, WM_CLOSE, 0, 0);
    assert!(
        wait_until(Duration::from_secs(5), || is_hidden_to_tray(main_hwnd)),
        "WM_CLOSE should hide/minimize window to tray"
    );

    // Let hide flush + any trailing WM_MOUSELEAVE settle, then measure 1.5s of hidden CPU time.
    let mut dummy_pid: u32 = 0;
    let main_tid = unsafe { GetWindowThreadProcessId(main_hwnd, &mut dummy_pid) };
    let tray_tid = unsafe { GetWindowThreadProcessId(tray_hwnd, &mut dummy_pid) };
    thread::sleep(Duration::from_millis(250));
    let cpu_before = process_cpu_ms(&app.child);
    let main_before = thread_cpu_ms(main_tid);
    let tray_before = thread_cpu_ms(tray_tid);
    thread::sleep(Duration::from_millis(1500));
    let cpu_after = process_cpu_ms(&app.child);
    let main_after = thread_cpu_ms(main_tid);
    let tray_after = thread_cpu_ms(tray_tid);
    let delta_after_hide = cpu_after.saturating_sub(cpu_before);
    eprintln!(
        "[hidden_cpu] after close-to-tray: proc={} ms, main_tid({})={} ms, tray_tid({})={} ms / 1500 ms wall",
        delta_after_hide,
        main_tid,
        main_after.saturating_sub(main_before),
        tray_tid,
        tray_after.saturating_sub(tray_before),
    );

    // Also verify a tray wake (Play/Pause while hidden) does NOT re-trigger a 1-core spin.
    send_cmd(tray_hwnd, CMD_PLAY_PAUSE);
    thread::sleep(Duration::from_millis(250));
    let cpu_wake_before = process_cpu_ms(&app.child);
    thread::sleep(Duration::from_millis(1500));
    let cpu_wake_after = process_cpu_ms(&app.child);
    let delta_after_wake = cpu_wake_after.saturating_sub(cpu_wake_before);
    eprintln!("[hidden_cpu] after hidden tray wake: {delta_after_wake} ms CPU / 1500 ms wall");

    send_cmd(tray_hwnd, CMD_QUIT);
    let _ = app.wait_exit(Duration::from_secs(5));

    // A 1-core busy spin burns ~1500 ms CPU per 1500 ms wall; true ControlFlow::Wait uses <30 ms.
    assert!(
        delta_after_hide < 150,
        "hidden window spun CPU after close-to-tray: {delta_after_hide} ms CPU in 1500 ms wall"
    );
    assert!(
        delta_after_wake < 150,
        "hidden window spun CPU after tray wake: {delta_after_wake} ms CPU in 1500 ms wall"
    );
}
