# `ytfast` Development & Optimization Chronicle

> **Language / Ngôn ngữ:** **English** · [Tiếng Việt](DEVELOPMENT_AND_OPTIMIZATION.vi.md)

This document chronicles the complete engineering evolution of **ytfast** — from the very first MVP commit through workspace architecture, Windows OS integration, audio mastering, UI/UX redesign, and deep CPU/GPU performance optimization.

---

## 1. Initial Design Goals

`ytfast` was built to solve a practical desktop problem: streaming YouTube music on Windows (especially while gaming) **without the RAM, CPU, and GPU overhead of a web browser or Electron/WebView app**.

Core design constraints from day one:
- **100% Native Rust**: Immediate-mode GUI via `egui` + `eframe` (`glow`), zero WebView/Chromium dependencies.
- **Bounded Memory**: Stream audio in 256 KiB HTTP Range chunks rather than buffering entire tracks in RAM.
- **0% GPU & Near-0% CPU in System Tray**: Completely halt UI rendering and FFT computation when hidden, while preserving seamless playback, next-track prefetch, autoplay, and global in-game hotkeys.
- **Audio Quality & Classic Winamp Feel**: 10-band biquad EQ, lookahead peak limiter to prevent clipping, and a compact Winamp-style mini-player with real-time spectrum/oscilloscope metering.

---

## 2. Workspace Architecture (4 Crates)

```
ytfast/
├── crates/
│   ├── ytfast-core/      # Data models, URL parser, PlayQueue, SQLite LibraryDb, atomic Settings
│   ├── ytfast-youtube/   # Hybrid InnerTube + yt-dlp resolver, stream expiry cache, SHA-256 updater
│   ├── ytfast-audio/     # HTTP Range reader, symphonia decoder, resampler, 10-band EQ, limiter, FFT, cpal
│   └── ytfast-app/       # eframe/egui GUI, theme & vector icons, tokio Backend, Windows Tray/Hotkeys/SMTC
├── docs/                 # Development & optimization documentation (EN / VI)
├── scripts/              # Portable Windows ZIP packager + SHA256SUMS.txt
└── .github/workflows/    # Automated CI & GitHub Release workflow on windows-latest
```

---

## 3. Development Timeline by Phase

### Phase 1 — Initial MVP (`94033c0`)
Established the 4-crate workspace and end-to-end streaming playback pipeline:
- **`ytfast-core`**: `Track` model, `PlayQueue` (Repeat Off/All/One, Autoplay deduplication), and YouTube / YouTube Music link parser (`link.rs`).
- **`ytfast-youtube`**: Hybrid backend combining **InnerTube** (fast search and related-track recommendations) with **`yt-dlp`** (reliable direct M4A/AAC stream URLs with expiry-aware caching in `cache.rs`).
- **`ytfast-audio`**:
  - `HttpRangeSource` (`stream.rs`): bounded `256 KiB` seekable HTTP Range reader with HTTP `403` expiry detection for automatic mid-track URL refresh.
  - `AudioEngine` (`engine.rs`): pure-Rust `symphonia` decoding (M4A/AAC/MP3/Vorbis/PCM), `LinearResampler` for sample-rate conversion, 10-band peaking `EqProcessor` (`eq.rs`), 16-bar `SpectrumTap` FFT (`vis.rs`), and `cpal` output with `100 ms` buffering to survive gaming CPU spikes without crackles.
- **`ytfast-app`**: Main desktop shell + Winamp-style Mini-Player (`Ctrl+M`), Shade Mode, and Always-on-Top.

### Phase 2 — Local Library & OS Integration (`b82dbd3`)
Added persistent personal library management and zero-Alt+Tab in-game controls:
- **SQLite Library (`db.rs`)**: Local persistence (`library.db`) for Liked Songs, Recent History, Local Playlists, and saved YouTube playlists.
- **Atomic Settings (`settings.rs`)**: Crash-safe `settings.json` persistence (`write .tmp -> sync_all -> rename`) with portable mode support via a sibling `ytfast-data/` folder.
- **Platform Integration (`platform/`)**:
  - **System Tray (`tray.rs`)**: Programmatically generated 32×32 RGBA tray icon with left-click restore and context menu (`Show`, `Play/Pause`, `Next`, `Prev`, `Mini-Player`, `Quit`).
  - **SMTC Media Keys (`media_keys.rs`)**: Hardware media keys and Windows System Media Transport Controls overlay via `souvlaki`.
  - **Global Hotkeys (`hotkeys.rs`)**: Gaming-friendly global bindings (`Ctrl+Alt + Space / ← → / ↑ ↓`) including independent app volume control.

### Phase 3 — Audio Mastering & Winamp Mini-Deck (`ce54807`)
Upgraded the DSP chain and mini-player deck:
- **8 ms Lookahead Peak Limiter (`limiter.rs`)**: Delays output by 8 ms to attenuate gain smoothly *ahead* of EQ-boosted transients crossing the `0.98` ceiling, preventing harsh clipping while leaving quiet passages transparent.
- **Stereo Balance & Mono Downmix (`eq.rs`)**: Useful when gaming with one earbud; applies even when the 10-band EQ is bypassed.
- **Custom EQ Presets**: Save, recall, and delete user-defined EQ curves.
- **Enhanced Visualizer & Drawers (`vis.rs`, `mini_player.rs`)**: Added 64-point **Oscilloscope** mode, falling Winamp peak-hold caps, and inline stackable `EQ` and `PL` (Queue) drawers inside the mini-player.

### Phase 3.5 — Windows Tray Reliability & Live Win32 E2E Tests (`e8f5709`)
Fixed real-world Windows tray edge cases (hidden wakeup, clean quit with zero ghost tray icons, Win32 `cbSize` bugs) and added a live Win32 E2E test harness in `crates/ytfast-app/tests/windows_tray_e2e.rs`:
- Spawns the real `ytfast.exe` binary with an isolated `YTFAST_DATA_DIR`.
- Drives native Win32 messages (`WM_CLOSE`, `WM_COMMAND`) to verify hiding to tray, restoring, background playback menu controls without stealing focus, toggling Mini-Player mode, and clean exit code `0`.

### Phase 4 — SHA-256 Verified `yt-dlp` Updater & CI/Release (`2673718`)
- **`ytdlp.rs`**: Built-in downloader/updater that fetches official `yt-dlp.exe` releases from GitHub, strictly verifies **SHA-256** against `SHA2-256SUMS` via `ring`, atomically replaces the binary, and hot-swaps live without restarting. Suppresses console flashes via `CREATE_NO_WINDOW` (`0x0800_0000`).
- **Packaging & CI**: Added `scripts/package-windows.ps1` (portable ZIP + `SHA256SUMS.txt`), MIT `LICENSE`, and `.github/workflows/ci.yml` to run unit tests, package portable releases, and publish GitHub Releases on `v*` tags.

---

## 4. UI/UX Redesign (`unslop` + `design.md`) (`b98f551`)

Replaced the prototype default-`egui` look (redundant row separators, uppercase labels, ASCII control glyphs, competing red/neon-green accents) with a cohesive native design system:

### Centralized Theme & Primitives (`crates/ytfast-app/src/ui/theme.rs`)
- **Unified Graphite-Zinc Ramp**: `BG_DEEP` (`#0C0C0E`), `BG_BASE` (`#111113`), `BG_SURFACE` (`#18181B`), `BG_RAISED` (`#222226`), `BG_HOVER` (`#2C2C31`), 1px hairlines (`#27272A`), a single chrome accent (`ACCENT` `#E5484D`), and off-white primary Play/CTA controls (`#F4F4F5`).
- **Isolated `theme::led` Submodule**: Confined Winamp phosphor green (`#38D978`) strictly to the recessed mini-player LED screen and visualizer instead of leaking neon green across the main studio chrome.
- **Typography & System Fonts**: Loads native Windows system fonts (`segoeui.ttf` with full Vietnamese Unicode coverage + `CascadiaMono.ttf`/`consola.ttf` for tabular readouts) at startup — **0 KB binary size overhead**.
- **Zero-Dependency Vector Icons (`egui::Painter`)**: Replaced all ASCII/Unicode pseudo-icons (`|<`, `||`, `>`, `[]`, `x`, `+`, `*`, `♥`) with 22 crisp `1.5px`-stroke geometric icons, eliminating the `"[]"` symbol collision between *Stop* and *Expand* in the mini-player.
- **Custom Audio Controls**:
  - `theme::scrubber`: Sleek 4px rail with hover-animated thumb and local drag-preview state — **fixing the seekbar snap-back bug while dragging**.
  - `theme::volume_slider`: Matching 4px rail with live percentage tooltip.
  - `theme::eq_fader`: Center-origin bipolar fader with `0 dB` reference tick, muted bypass state, and **double-click to reset to `0 dB`**.
- **Full Screen Refactor**:
  - `sidebar.rs`: `248px` width, full-width `34px` `nav_row` items with aligned icons and right-aligned mono counts, hover-revealed playlist delete icons, auto-sized `TopBottomPanel::bottom` footer (removing hardcoded `footer_h = 112.0`), `status_dot`, and `keycap` badges.
  - `eq_panel.rs`: Clean header split, active-preset highlighting, grouped custom preset pills with integrated close icon, and `+12 / 0 / -12 dB` scale column.
  - `mini_player.rs` & `app.rs`: Responsive 3-column player bar with a prominent circular Play/Pause focal button, and separator-free track & queue rows.

---

## 5. CPU & GPU Performance Optimization (From ~8.5% Down to ~0–0.3%)

Performance tuning went through **two empirical profiling and verification passes**.

### Pass 1 — Audio Engine, DSP, FFT & UI Repaint Gating (`1c2da1a`)

**Bottlenecks identified during audit:**
1. **5–30 Hz UI repaints while hidden/minimized**: `backend.rs` called `audio_ctx.request_repaint()` every `200 ms` unconditionally, and `app.rs` never checked `viewport().minimized`, leaving the mini-player rendering at 30 FPS even when minimized.
2. **Unconditional FFT on the audio thread**: `engine.rs` ran `spectrum.push_stereo()` ~43–47 times/sec even in main window mode (where no visualizer exists), while hidden, or when `VIS OFF` — recomputing `128 × cos()` for the Hann window on every call.
3. **83 Hz polling and per-packet heap allocations on the decode thread**:
   - `thread::sleep(12 ms)` when the ring buffer was full woke the audio thread ~83 times/sec and added up to 12 ms command latency.
   - `OutputRing::queued_frames()` locked the same `Mutex<VecDeque>` as the real-time `cpal` callback just to check queue length.
   - Each decoded AAC packet (~47 packets/sec) performed **3 heap allocations** (`SampleBuffer::new`, `to_stereo`, `resampler.process`) ≈ **140 allocations/sec**.
4. **Redundant EQ & Limiter math**: Enabled-but-flat EQ still ran f32↔f64 conversion and checked all 10 `if filter.active` branches per sample (~960k checks/sec at 48 kHz); `LookaheadLimiter` ran integer modulo `% len` on every stereo frame (48k integer divisions/sec).

**Optimizations implemented:**
- **Visibility & Visualizer Gating (`Arc<AtomicBool>`)**:
  - Shared `ui_visible` (`!window_hidden && !minimized`) and `visualizer_active` (`ui_visible && mini_mode && vis != Off && Playing`) across `YtFastApp`, `Backend`, and `AudioEngine`.
  - While `!ui_visible`: suppressed periodic `AudioEvent::Snapshot` emissions and `request_repaint()` calls (updating a single `Arc<Mutex<PlaybackSnapshot>>` slot for instant fresh state on restore).
  - Added one-shot `AudioEvent::PrefetchHint` (fires once per track at ≤ 25 s remaining) so next-track prefetching works reliably in the background without 5 Hz UI wakeups.
  - Capped active mini-player visualizer repaints to **30 FPS (`33 ms`)**; main window uses **~4 FPS (`250 ms`)** snapshots; paused/hidden = **0 FPS**.
- **Audio Thread Overhaul**:
  - Gated `spectrum.push_stereo()` behind `visualizer_active` and precomputed the 128-entry Hann window via `OnceLock`.
  - Tracked `OutputRing` frame count with a lock-free `AtomicUsize`.
  - Added buffer **hysteresis** (`MAX_QUEUED_FRAMES = 24_000` / `LOW_WATER_FRAMES = 16_000`) and replaced `thread::sleep(12 ms)` with **`cmd_rx.recv_timeout(80 ms)`** — reducing wakeups by **~8–10×** (~6–10 Hz) while delivering **0 ms command latency** (using a `20 ms` window only when the visualizer is actively shown).
  - Reused persistent scratch buffers (`sample_buf`, `stereo_buf`, `resample_buf`) across packets → **0 steady-state heap allocations/packet**.
- **DSP & Cargo Profiles**:
  - `EqProcessor`: compacted active band indices on `update()` and short-circuited flat EQ (`enabled_but_flat_eq_is_exact_passthrough` unit test).
  - `LookaheadLimiter`: replaced `% len` with branch wrap-around.
  - `Cargo.toml`: set explicit `opt-level = 3` in `[profile.release]` and `[profile.dev.package.ytfast-audio] opt-level = 2`.

---

### Pass 2 — Eliminating the Windows `SW_HIDE` 1-Core Spin (`b9724db`)

**Empirical desktop measurement (`cargo run --release`):**
Testing in Windows Task Manager after Pass 1 isolated the exact remaining regression:
- **Window open (playing)**: max **0.0 – 0.5% CPU** (Pass 1 audio/DSP optimizations worked as designed).
- **Minimized to taskbar (`SW_MINIMIZE`)**: max **0.3% CPU**.
- **Closed to tray (`ViewportCommand::Visible(false)` / `SW_HIDE`)**: **~8.5% CPU** (1 full logical CPU core pinned even when idle!).

**Root Cause Analysis:**
Adding direct Win32 `GetProcessTimes` + `GetThreadTimes` instrumentation to `windows_tray_e2e.rs` proved:
1. `YtFastApp::update()` was called **0 times** during the 1.5 s hidden idle window, yet `main_tid` (`eframe`/`winit`) burned **1,375 ms CPU / 1,500 ms wall time** (nearly 100% of one core).
2. Calling `ViewportCommand::Visible(false)` (`ShowWindow(hwnd, SW_HIDE)`) fires `Focused(false)` / `CursorLeft`, causing `eframe 0.31` to schedule `repaint_when <= now` and call `winit::Window::request_redraw()` (`RedrawWindow(..., RDW_INTERNALPAINT)`).
3. On Windows, **the OS never synthesizes `WM_PAINT` for a `SW_HIDE` window**, so `WindowEvent::RedrawRequested` never fires, `eframe` never clears its pending redraw, and `winit::about_to_wait` busy-loops on `ControlFlow::WaitUntil(past)` indefinitely.

**Permanent Fix: `SW_MINIMIZE` + COM `ITaskbarList`**
Removed `ViewportCommand::Visible(false)` / `SW_HIDE` completely from the close-to-tray path:
1. **Hide to tray (`hide_to_tray_native` in `platform/mod.rs`)**:
   - Minimizes the HWND (`ShowWindow(hwnd, SW_MINIMIZE)` + `ViewportCommand::Minimized(true)`) so `eframe`/`winit` enters its native **0–0.3% CPU / 0% GPU** idle state.
   - Removes the taskbar button via direct COM **`ITaskbarList::DeleteTab(hwnd)`** (`ole32::CoCreateInstance` with `CLSID_TaskbarList`, zero extra crates) — avoiding `WS_EX_TOOLWINDOW` and its classic bottom-left minimized titlebar stub.
2. **Restore from tray (`restore_from_tray_native`)**:
   - Restores the taskbar button via **`ITaskbarList::AddTab(hwnd)`**, then calls `ShowWindow(hwnd, SW_RESTORE)` + `SetForegroundWindow(hwnd)` + `ViewportCommand::Minimized(false)` + `ViewportCommand::Focus`.
3. **Minimized wakeup (`wake_ui`)**:
   - Checks `IsIconic(hwnd)` and posts a single explicit `WM_PAINT` when minimized so tray menu actions, global hotkeys, and background autoplay execute cleanly in 1 frame without stealing focus.
4. **Automated CPU Regression Guard**:
   - Added `hidden_tray_window_does_not_spin_cpu` in `crates/ytfast-app/tests/windows_tray_e2e.rs`, asserting low process and `main_tid` CPU time both after closing to tray and after a hidden tray wake.

---

## 6. Track-Start, Playlist-Open & Next-Track Latency Optimization

1. **InnerTube `/player` (`VISIONOS` + `visitorData`) & `/browse` Fast Paths + Lean `yt-dlp` Fallback (`crates/ytfast-youtube`)**:
   - Added `InnerTubeClient::player` using the `VISIONOS` client profile (6s timeout) with an anonymous `visitorData` session bootstrap (`POST /youtubei/v1/visitor_id` -> `GET /sw.js_data` fallback, plus passive `responseContext.visitorData` capture and startup pre-warm), resolving direct unencrypted `audio/mp4` (`mp4a`) streams in **~93–113 ms** without spawning `yt-dlp.exe`.
   - Added `InnerTubeClient::playlist` via `/youtubei/v1/browse` (8s timeout) for fast playlist loading.
   - Automatic fallback to `yt-dlp` with lean flags (`--no-check-formats`, `--no-cache-dir`, `--socket-timeout 15`, `--extractor-args youtube:player_client=visionos,web;skip=hls,dash,translated_subs`, `filesize_approx` fallback) and `kill_on_drop(true)`.
   - Added `InFlightGuard` singleflight deduplication (`broadcast::channel`) in `YouTubeService::resolve_audio_stream_opts` so an interactive `PlayTrack` joins an active `Prefetch` for the same `video_id`, plus a consecutive-`403` circuit breaker (`innertube_403_streak`) and startup purge of broken `IOS` cache rows.
2. **Symphonia 1-Chunk Fast Probe (`crates/ytfast-audio`)**:
   - Profiling revealed `symphonia-format-isomp4` scans every top-level atom (`6–14` sequential HTTP Range requests, `134–420 ms`) whenever `MediaSource::is_seekable()` returns `true` during `IsoMp4Reader::try_new()`.
   - Gated `HttpRangeSource::is_seekable()` behind `seekable_enabled: Arc<AtomicBool>` (`false` during `get_probe().format(...)`, flipped to `true` immediately after, with a seekable retry fallback for rare non-faststart MP4s), cutting container probe to **`1` HTTP Range request (`0 ms` probe overhead)** while keeping full seeking intact.
3. **Immediate 2-Track Background Prefetch (`ytfast-core`, `ytfast-app`)**:
   - Added `PlayQueue::peek_upcoming(2)` and replaced the `<= 25s` remaining gate with `prefetch_upcoming()` (`BackendCommand::PrefetchBatch`, bounded by a 2-permit Tokio `Semaphore`) triggered immediately upon `TrackMetadata`, `RelatedLoaded`, queue edits (`PlayNext`/`Enqueue`/`RemoveFromQueue`/`ClearQueue`), and `AudioEvent::PrefetchHint` (long-track safety net).
4. **Rapid-Skip Request Cancellation (`crates/ytfast-app/src/backend.rs`)**:
   - Switched `latest_play_gen` to `AtomicU64`, tracked `active_play_task` and `active_prefetch_tasks`, aborted superseded `OpenLink`/`PlayTrack` tasks (terminating orphaned `yt-dlp.exe` children via `kill_on_drop(true)`), aborted obsolete prefetches, and gated both `Ok` and `Err` emissions on the current generation.
5. **Connection Pooling, Byte-0 `403` Recovery, SQLite `stream_cache`, & Debug Timing**:
   - Configured `connect_timeout(5s)`, `tcp_keepalive(30s)`, `pool_idle_timeout(90s)`, and `pool_max_idle_per_host(8)` on both `reqwest` clients.
   - Forwarded optional InnerTube `User-Agent` into `HttpRangeSource` and updated `AudioEngine::open_track` so byte-0 `403` emits `AudioEvent::StreamExpired` (triggering 1 `force_refresh` via `yt-dlp`, guarded by `expired_retry_video_id` in `app.rs`).
   - Added SQLite `stream_cache` in `LibraryDb` (`library.db`): seeds `StreamCache` at startup (pruning expired entries), persists new resolutions via `spawn_blocking`, and deletes invalidated URLs on refresh.
   - Added `RUST_LOG=debug` per-stage millisecond timing instrumentation across resolution, first range chunk, probe, and first decoded audio packet.

---

## 7. Responsive Layout, Resize Optimization & Symmetric Player Bar

1. **Centralized Breakpoints & Dynamic Minimum Window Size (`ui/theme.rs`, `main.rs`, `app.rs`)**:
   - Defined `LayoutTier` breakpoints (`Compact < 860 px`, `Standard 860–1299 px` with queue auto-open at `>= 1040 px`, `Wide >= 1300 px`), `COMPACT_HEIGHT_THRESHOLD` (`580 px`), `MAIN_DEFAULT_SIZE` (`[1140.0, 680.0]`), and `MAIN_MIN_SIZE` (`[640.0, 480.0]`) in `ui/theme.rs`.
   - `sync_window_chrome` updates `ViewportCommand::MinInnerSize` dynamically across Winamp mini-player transitions and preserves the user's `last_main_size` on restore.
2. **Collapsible Drawers, Adaptive Track Rows & EQ Layout (`app.rs`, `ui/sidebar.rs`, `ui/eq_panel.rs`)**:
   - Added `UiAction::ToggleSidebar` / `ToggleQueue` (`Icon::Sidebar`, `Icon::Queue`) with automatic collapse/mutual-exclusion in `Compact` tier, plus `CENTRAL_MAX_CONTENT_WIDTH` (`1120 px`) centering on ultrawide monitors.
   - Track rows collapse secondary actions (`Next`, `Queue`, `+PL`, `Remove`) into an `Icon::More` popup menu below `TRACK_ROW_COMPACT_WIDTH` (`480 px`), and `eq_panel` wraps header balance controls below `460 px`, bounds presets inside a `64 px` `ScrollArea`, shortens faders below `580 px` window height, and centers the fader deck on wide screens.
3. **Deterministic 3-Zone Bottom Player Bar (`app.rs`, `ui/theme.rs`)**:
   - Split the bottom bar using `allocate_new_ui(UiBuilder::new().max_rect(...))` into equal `left_rect` and `right_rect` wings (`side_w = (total_w * 0.28).clamp(180.0, 300.0)` with compact fallback below `720 px`) and a mathematically dead-center `center_rect`.
   - Clamped clipping strictly per zone, applied `.truncate()` + hover tooltips to Now Playing title/channel so title length never shifts the center transport/scrubber, and anchored Mute/EQ/Volume controls flush to the right edge.
4. **Native Ellipsis Truncation & Zero-Clone Render Path (`ui/theme.rs`, `ui/sidebar.rs`, `ui/mini_player.rs`, `app.rs`)**:
   - Added `theme::paint_truncated_text` (`LayoutJob::simple_singleline` + `TextWrapping::truncate_at_width`) across nav, playlist, queue, and mini-queue rows, and removed per-frame `Vec<Track>`, `queue.current()`, and EQ band-label `String` allocations.
5. **Mini-Player Height Budget & Fullscreen/Maximized Exit (`ui/theme.rs`, `ui/mini_player.rs`, `ui/eq_panel.rs`, `app.rs`)**:
   - Centralized exact mini-player dimensions in `ui/theme.rs` (`MINI_BASE_HEIGHT = 192.0`, `MINI_EQ_HEIGHT = 128.0`, `MINI_PL_HEIGHT = 148.0`, `MINI_SHADE_HEIGHT = 44.0`) and matched compact `fader_column` allocation (`fader_h + 16.0`), eliminating bottom clipping across all drawer combinations and synchronizing `MinInnerSize` + `InnerSize` via `mini_player::window_size`.
   - `sync_window_chrome` exits `Fullscreen(false)` / `Maximized(false)` when entering Mini Player, enforces target dimensions for up to 3 frames via `pending_mini_resize` when `winit` defers resize across mode exit (zero idle polling), and restores the previous maximized/fullscreen state when returning to the main window.
   - Enlarged mini-player title-bar controls to `26×24 px` (`MINI_TITLE_BTN_SIZE`, `4 px` gap) via `theme::icon_button_sized` and restricted `ViewportCommand::StartDrag` to non-button/non-visualizer title-bar slices so clicks never trigger accidental drags.
6. **Custom Branding, Multi-Resolution Icons & Native Win32 Resource Embedding (`assets/`, `build.rs`, `src/assets.rs`, `main.rs`, `platform/tray.rs`, `app.rs`)**:
   - Embedded `assets/ytfast-wordmark-transparent.png` and rendered it in the main window top bar via `egui::Image::from_texture` at `26 px` logical height (`52 px` 2× HiDPI texture) with `Sense::empty()` and premultiplied-alpha area downsampling (zero dark halos).
   - Attached `assets/ytfast-system-tray-transparent.png` (`256×256` white-padded RGBA) to `ViewportBuilder::with_icon` for the window titlebar and taskbar (open & minimized), and updated `tray::build_tray_icon` to prefer `Icon::from_resource(1, None)` with an `SM_CXSMICON` PNG fallback.
   - Added a zero-dependency std-only `crates/ytfast-app/build.rs` that converts multi-resolution `assets/ytfast.ico` (`16, 20, 24, 32, 48, 64, 256 px`) into a Win32 `.res` file linked into `ytfast.exe` on `windows-msvc`.

---

## 8. Autoplay & Radio Mix Upgrade

1. **InnerTube `/next` Radio Mix & Session `visitorData` (`ytfast-youtube/src/innertube.rs`, `lib.rs`)**:
   - Added `InnerTubeClient::radio_mix` (`YouTubeService::radio_mix`) requesting `RDAMVM{video_id}` (with `RD{video_id}` fallback) to fetch ~25 music-focused mix tracks plus radio continuation tokens, while falling back cleanly to Watch Next (`compactVideoRenderer`) for non-music/talk videos.
   - Persisted a single session `visitorData` token (never overwritten mid-session) and attached it to WEB `/next`, `/search`, and `/browse` requests so YouTube adapts recommendations to the current listening session without login.
2. **Client-Side Smart Filtering & Diversity (`ytfast-core/src/autoplay.rs`, `queue.rs`)**:
   - Implemented `filter_radio_candidates` with strict deduplication (current session played IDs, current queue, and SQLite `play_history`), duration bounds (`60 s–15 min`, allowing `> 15 min` when the seed itself exceeds 15 min), and channel diversity (`<= 2` consecutive same-channel tracks with ` - Topic` normalization, deferring excess tracks rather than dropping them when scarce).
3. **Infinite Queue Continuation, Search Seeding & UI Controls (`ytfast-app/src/backend.rs`, `app.rs`, `ui/theme.rs`, `ui/mod.rs`)**:
   - Replaced one-shot `FetchRelated` with `FetchRadioMix`, automatically triggering background continuation fetches whenever Autoplay is enabled and upcoming tracks drop to `<= 3` (guarded by `autoplay_fetch_in_flight` and session IDs), and feeding newly appended tracks straight into the 2-track `VISIONOS /player` prefetch pipeline.
   - Playing a track from Search Results or a single pasted video URL uses `PlayQueue::play_single` so `Up Next` is seeded with filtered Radio Mix recommendations (rather than sibling search results), while Playlists and Liked Songs still load in full order and manual `Play Next` / `Add to Queue` items always precede Radio Mix tracks (`manual_upcoming_len`).
   - Added `Icon::Radio` in `ui/theme.rs`, a symmetric Autoplay Radio toggle in the bottom player bar, pending-Next auto-advance if clicked before the Radio Mix batch lands, and `"Start Radio"` actions across search results, liked songs, history, and local playlists.

---

## 9. Before vs. After Summary

| Metric / State | Before Optimization | After Optimization |
| --- | --- | --- |
| Window open & playing (release) | ~5–7% CPU | **0.0 – 0.5% CPU** |
| Minimized to taskbar | ~5–7% CPU (UI/FFT still active) | **0.0 – 0.3% CPU / 0% GPU** |
| Closed to System Tray (idle / playing) | **~8.5% CPU** (`1,375 ms / 1,500 ms` 1-core spin) | **`0 ms` main-thread CPU / `0.0 – 0.3%` total CPU, 0% GPU** |
| Audio decode thread wakeup rate | ~83 Hz (`sleep(12 ms)`) | **~6–10 Hz** (`recv_timeout` + hysteresis) |
| Audio decode heap allocations | 3 allocs/packet (~140/sec) | **0 allocs/packet** |
| FFT overhead outside active Mini Visualizer | ~47 FFT/sec + `128×cos()` per packet | **0% (fully bypassed)** |
| Cold uncached track start | **~4,539 ms** (`yt-dlp.exe` + 14-req probe) | **154–180 ms** (`95–98 ms` `VISIONOS` `/player` + `55–84 ms` 1-chunk HTTP/decode; **~25–29× faster**) |
| Prefetched "Next" track start | **~3,644 ms** (missed cache until `<= 25s` left) | **45–70 ms** (`0 ms` cache hit + `45–69 ms` 1-chunk HTTP + `0 ms` probe; **~52–81× faster**) |
| Cached track container probe | **134–420 ms** (`6–14` HTTP Range requests) | **0 ms** (`1` HTTP Range request) |
| Automated test coverage | 16 unit tests | **46 unit tests + 3 live Win32 E2E tests (including CPU spin guard)** |
