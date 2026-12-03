---
trigger: always_on
description: Core architecture, stack versions, hard constraints, and git/workflow rules for the ytfast Rust desktop app.
---

# AGENTS.md — ytfast

Native Rust desktop YouTube audio player & Winamp-style mini-deck built for minimal CPU/GPU/RAM overhead while gaming on Windows.

## 1. Stack & Versions

- **Language:** Rust Edition `2024` (workspace resolver `2`, default member `crates/ytfast-app`).
- **GUI:** `egui = "0.31"` (`0.31.1`), `eframe = "0.31"` (`default-features = false`, features: `glow`, `default_fonts`, `x11`, `wayland` — no `egui_extras`, no `persistence`).
  - **API quirks for `egui 0.31` + Rust 2024:** use `CornerRadius::same(u8)` (not `Rounding`), `Margin::same(i8)` / `Margin::symmetric(i8, i8)`, `Frame::new()`, `StrokeKind::Inside`, `Arc<FontData>` in `FontDefinitions`, and explicit `f32` suffixes in `Stroke::new(1.0_f32, ...)` (unsuffixed floats trigger a compiler warning).
- **Audio & DSP:** `cpal = "0.15"`, `symphonia = "0.5"` (`isomp4`, `aac`, `mp3`, `ogg`, `vorbis`, `pcm`).
- **Networking & Async:** `tokio = "1"` (2-thread `ytfast-net` runtime), `reqwest = "0.12"` (`rustls-tls`, `json`, `gzip`, `blocking`), `ring = "0.17"` (SHA-256 verification).
- **Persistence & OS Integration:** `rusqlite = "0.32"` (`bundled`), `directories = "6"`, `tray-icon = "0.27"`, `souvlaki = "0.8"`, `global-hotkey = "0.7"`, `raw-window-handle = "0.6"`.
- **Profiles (`Cargo.toml`):** `[profile.release]` uses `opt-level = 3`, `lto = "thin"`, `codegen-units = 1`, `strip = true`, `panic = "abort"`. `[profile.dev.package."*"]` and `[profile.dev.package.ytfast-audio]` use `opt-level = 2`.

## 2. Architecture Map

- `crates/ytfast-core/src/`
  - `model.rs` — `Track`, `PlaybackPhase`, `PlaybackSnapshot`, `EqSettings`/`EqPreset`, `RepeatMode`, `VisualizerMode`, `format_time`.
  - `link.rs` — YouTube / YouTube Music watch, short, and playlist URL parser.
  - `autoplay.rs` — Pure client-side Radio Mix candidate filter (`AutoplayFilterConfig`, deduplication, 60s–15m duration guard with long-seed bypass, and ≤2 consecutive channel diversity reordering).
  - `queue.rs` — `PlayQueue` (two-tier `manual_upcoming_len` keeping explicit Add/Next/playlist tracks ahead of Radio Mix, `play_single` single-seed playback, `peek_upcoming` prefetch peeking, `start_radio` / `seed_track` / `tail_channels`, repeat modes).
  - `db.rs` — SQLite `LibraryDb` (`library.db`: Liked Songs, Play History, Local Playlists, and persistent unexpired `stream_cache`).
  - `settings.rs` — `AppDirs` (`YTFAST_DATA_DIR`, portable `ytfast-data/`, OS data dir) & atomic `settings.json` persistence.
- `crates/ytfast-youtube/src/`
  - `lib.rs` — `YouTubeService` facade coordinating InnerTube `/player`, `/next` Radio Mix, & `/browse` fast paths, consecutive-`403` circuit breaker, `yt-dlp` fallback, singleflight deduplication (`InFlightGuard`), and URL expiry cache.
  - `innertube.rs` — Fast YouTube InnerTube `/search`, `/next` (Radio Mix `RDAMVM`/`RD` + continuation + Watch Next fallback), `/player` (`VISIONOS` direct M4A with persistent session `visitorData` bootstrap via `/visitor_id` + `sw.js_data` fallback), and `/browse` (playlists).
  - `ytdlp.rs` — Lean fallback M4A/AAC stream & playlist resolver (`kill_on_drop(true)`) + official GitHub `yt-dlp` SHA-256 verified downloader/updater.
  - `cache.rs` — Stream URL expiry parser & bounded in-memory cache with safety margin.
- `crates/ytfast-audio/src/`
  - `engine.rs` — Dedicated `ytfast-audio` decode thread, lock-free-depth `OutputRing`, `LinearResampler`, `cpal` 100 ms stream, 1-chunk probe gating (`seekable_enabled`), `AudioCommand`/`AudioEvent`.
  - `stream.rs` — Seekable 256 KiB HTTP Range `MediaSource` with dynamic `seekable_enabled` for 1-chunk `symphonia` probe, optional forwarded `User-Agent`, and byte-0/mid-stream `403` expiry flagging.
  - `eq.rs` — 10-band peaking biquad `EqProcessor` (compacted active bands, flat passthrough, stereo balance, mono downmix).
  - `limiter.rs` — 8 ms `LookaheadLimiter` preventing EQ-boost clipping.
  - `vis.rs` — Lock-free `SpectrumTap` (precomputed 128-pt Hann FFT, 16 bars + peak hold + 64-pt oscilloscope).
- `assets/` — Brand artwork (`ytfast-wordmark-transparent.png`, `ytfast-system-tray-transparent.png`) and multi-resolution `ytfast.ico` (`16..256 px`).
- `crates/ytfast-app/build.rs` — Std-only Win32 `.res` resource builder embedding `assets/ytfast.ico` into `ytfast.exe` on `windows-msvc`.
- `crates/ytfast-app/src/`
  - `main.rs` — Entry point (`eframe::run_native`, window icon setup, tracing setup, `windows_subsystem = "windows"` in release).
  - `assets.rs` — Embedded PNG decoding & premultiplied-alpha downsampler for the top-bar wordmark, window/taskbar icon, and tray icon.
  - `app.rs` — `YtFastApp` state machine, action dispatcher, main window shell (top bar, player bar with Radio toggle, queue with low-water `<= 3` continuation, track list with Start Radio), visibility/repaint gating.
  - `backend.rs` — `Backend` tokio router bridging UI, SQLite (`stream_cache` seeding & async sync), `YouTubeService` (`FetchRadioMix` + `RadioMixLoaded`/`RadioMixFailed`), and `AudioEngine` with rapid-skip task cancellation (`AtomicU64` + `JoinHandle::abort`) and 2-track `PrefetchBatch` semaphore.
  - `platform/{mod,tray,hotkeys,media_keys}.rs` — Win32 tray minimize/restore (`SW_MINIMIZE` + COM `ITaskbarList`), `wake_ui`, tray menu, global hotkeys (`Ctrl+Alt+...`), SMTC media controls.
  - `ui/{mod,theme,sidebar,eq_panel,mini_player}.rs` — Centralized `theme.rs` tokens/fonts/vector icons/audio widgets, `LayoutTier` responsive breakpoints, `MAIN_MIN_SIZE`, `paint_truncated_text`, and UI views.
- `crates/ytfast-app/tests/windows_tray_e2e.rs` — Live Win32 E2E harness (tray hide/restore, mini-player toggle, clean quit, `GetProcessTimes`/`GetThreadTimes` hidden-CPU spin guard).
- `scripts/package-windows.ps1` — Builds release binary and packages `dist/ytfast-v*-windows-x86_64-portable.zip` + `SHA256SUMS.txt`.
- `docs/DEVELOPMENT_AND_OPTIMIZATION.{en,vi}.md` — Full engineering & optimization history.

## 3. Build & Verify Commands

```powershell
# Fast compile check across all crates, binaries, and tests
cargo check --workspace --all-targets

# Unit tests (matches .github/workflows/ci.yml)
cargo test --workspace --lib --bins

# Live Windows tray lifecycle + 0-spin CPU E2E tests
cargo test -p ytfast-app --test windows_tray_e2e -- --nocapture

# Lints
cargo clippy --workspace --all-targets

# Release run & portable packaging
cargo run --release
.\scripts\package-windows.ps1
```

## 4. Hard Constraints (DO / DO NOT)

### Windows Tray & Event Loop (CRITICAL)
- **DO** hide to tray via `ViewportCommand::Minimized(true)` + `hide_to_tray_native()` (`ShowWindow(SW_MINIMIZE)` + COM `ITaskbarList::DeleteTab`), and restore via `restore_from_tray_native()` (`ITaskbarList::AddTab` + `ShowWindow(SW_RESTORE)` + `SetForegroundWindow`).
- **DO NOT** use `ViewportCommand::Visible(false)` / `SW_HIDE` on Windows — Windows suppresses `WM_PAINT` on `SW_HIDE` windows, causing `eframe 0.31`/`winit` `about_to_wait` to spin 1 full CPU core (~8.5% CPU).
- **DO NOT** toggle `WS_EX_TOOLWINDOW` on a minimized window (produces a floating bottom-left minimized titlebar stub on Windows).
- **DO NOT** call `ctx.request_repaint()` from background threads when `!ui_visible`; use `repaint_if_visible()` for UI updates and `wake_ui()` (which posts explicit `WM_PAINT` when `IsIconic`) only for lifecycle events (`PrefetchHint`, `TrackFinished`, `StreamExpired`, `Error`, `TrackMetadata`, `RelatedLoaded`) and OS inputs (tray/hotkeys/SMTC).

### Audio, DSP & CPU/GPU Budget
- **DO** gate `spectrum.push_stereo()` behind `visualizer_active: Arc<AtomicBool>` and cap mini-player visualizer repaints at 30 FPS (`33 ms`); main window uses ~4 FPS (`250 ms`) snapshots; hidden/minimized/paused = 0 FPS (0% GPU).
- **DO** reuse scratch buffers (`sample_buf`, `stereo_buf`, `resample_buf`) on the decode thread (`0` heap allocations/packet) and use `cmd_rx.recv_timeout(...)` with hysteresis (`MAX_QUEUED_FRAMES` / `LOW_WATER_FRAMES`).
- **DO NOT** use `thread::sleep(...)` in the audio decode loop, lock `OutputRing::samples` just to check `queued_frames()` (use the `AtomicUsize`), or allocate inside the `cpal` audio callback.

### UI & Design System
- **DO** consult `.agents/rules/design.md` for detailed `egui` + `glow` UI/UX refactoring patterns and spacing rules.
- **DO** consume all colors, spacing (4px scale), typography, frames, and controls from `crates/ytfast-app/src/ui/theme.rs` (`BG_*`, `TEXT_*`, `ACCENT`, `icon_button`, `nav_row`, `scrubber`, `volume_slider`, `eq_fader`, `Icon`), keeping Winamp phosphor green strictly inside `theme::led`.
- **DO NOT** inline hardcoded `Color32::from_rgb(...)`, raw ASCII/emoji control buttons, uppercase section labels, or `ui.separator()` after every track/queue row.

### Persistence & Subprocesses
- **DO** write `settings.json` and `yt-dlp.exe` atomically (`tmp` + `sync_all` + `rename`), verify `yt-dlp` downloads against `SHA2-256SUMS` via `ring`, and set `CREATE_NO_WINDOW` (`0x0800_0000`) plus `kill_on_drop(true)` on Windows subprocesses.

## 5. Agent Workflow

- **Pre-work working tree check:** Always run `git status -s` before starting work; if unrelated uncommitted changes exist, note them and do not touch or revert them.
- **Read before editing:** Check `Cargo.toml` for exact crate versions/features and read both the target module and its call sites (`app.rs` / `backend.rs`) before proposing or applying edits.
- **Scope discipline:** Change one concern or UI module at a time; do not add new crate dependencies or alter unrelated crates unless explicitly requested.
- **Required verification:**
  - Always run `cargo check --workspace --all-targets` (0 warnings on touched files).
  - Run `cargo test --workspace --lib --bins` after any logic, core, youtube, or audio changes.
  - Run `cargo test -p ytfast-app --test windows_tray_e2e -- --nocapture` whenever touching `platform/`, `backend.rs` wakeups, or `app.rs` window/tray lifecycle — verify `hidden_tray_window_does_not_spin_cpu` stays near `0 ms`.
- **Automatic docs sync on commit:** Whenever the user asks to commit changes, automatically update relevant docs (`docs/DEVELOPMENT_AND_OPTIMIZATION.{en,vi}.md`, `.agents/rules/ytfast.md`, and `README.md` when architecture, optimizations, commands, or constraints change) and stage them in the same commit without waiting to be asked.
- **Git hygiene:** Inspect `git status -s` before staging; never commit generated `dist/`, `target/`, or `.vs/` artifacts, and never push without explicit user instruction.
  - **Commit style:** Always use **Conventional Commits** format (`<type>(<scope>): <summary>` — e.g. `feat`, `fix`, `perf`, `refactor`, `docs`, `test`, `chore`, `style`) for all commit messages.
