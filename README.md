# ytfast

An ultra-lightweight, native Rust YouTube audio player for Windows — built for gaming and low-overhead background listening with zero browser bloat.

[![Release v1.1](https://img.shields.io/badge/release-v1.1-E5484D?style=flat-square)](https://github.com/huuduy117/ytfast/releases)
[![Platform: Windows](https://img.shields.io/badge/platform-Windows%20x64-0078D6?style=flat-square)](https://github.com/huuduy117/ytfast/releases)
[![Built with Rust](https://img.shields.io/badge/built%20with-Rust%202024-DEA584?style=flat-square)](https://www.rust-lang.org/)
[![License: MIT](https://img.shields.io/badge/license-MIT-30A46C?style=flat-square)](LICENSE)

---

### Screenshots

| Full Mode | Winamp-Inspired Mini Player |
| :---: | :---: |
| ![ytfast Full Mode](./assets/screenshot-main.png) | ![ytfast Mini Player](./assets/screenshot-mini.png) |
| *Responsive 3-pane library, search, queue, and 10-band equalizer* | *Phosphor LED spectrum/oscilloscope, Shade mode, inline EQ & queue drawers* |

---

## Why `ytfast`?

### Measured Performance

| Metric / State | Measured Result | How It Works |
| :--- | :--- | :--- |
| **Cold uncached track start** | **154–180 ms** | InnerTube `VISIONOS` `/player` fast path + 1-chunk `symphonia` container probe |
| **Prefetched "Next" track switch** | **45–70 ms** | Immediate 2-track background prefetch + RAM/SQLite stream cache hit |
| **Playing (window open, release)** | **0.0–0.5% CPU** | Event-driven `egui` repaints + zero-alloc audio decode thread |
| **Hidden to System Tray / idle** | **~0% CPU / 0% GPU** | Native `SW_MINIMIZE` + `ITaskbarList::DeleteTab` (`0 ms` main-thread spin) |

### Core Features

- **Pure Native Rust Stack** — Built with `egui` + `glow`, `symphonia`, and `cpal` (no Electron, Chromium, or WebView).
- **Winamp-Style Mini Player (`Ctrl+M`)** — Compact hardware-style deck with phosphor LED spectrum/oscilloscope visualizer, `44 px` Shade mode strip, Always-on-Top pin, and stackable inline `EQ` and `PL` (Queue) drawers.
- **10-Band Equalizer & DSP** — Winamp center frequencies (`60 Hz–16 kHz`), built-in & custom saved presets, stereo balance, mono downmix, and an 8 ms lookahead limiter to prevent boost clipping.
- **Zero-Spin Windows System Tray** — Closing the window hides it to the system tray at 0% GPU while audio, Radio Mix autoplay, and prefetching keep running smoothly.
- **Smart Autoplay & Radio Mix** — InnerTube `/next` music-focused Radio Mix (`RDAMVM`/`RD`) with infinite queue continuation at `<= 3` remaining tracks, session `visitorData` adaptation, smart deduplication/duration/artist-diversity filtering, player-bar Radio toggle, and one-click **Start Radio** on any track.
- **Local Library & Stream Cache** — Bundled SQLite (`library.db`) for Liked Songs, Play History, Local Playlists, and unexpired stream URLs; atomic `settings.json` persistence with portable `ytfast-data/` directory support.
- **Automatic Verified `yt-dlp` Fallback & Updater** — Resolves search, autoplay, playlists, and streams directly via InnerTube with automatic `yt-dlp` fallback and a built-in SHA-256 verified downloader/updater from official GitHub Releases.

---

## Quick Start

1. Download `ytfast-v*-windows-x86_64-portable.zip` from [GitHub Releases](https://github.com/huuduy117/ytfast/releases).
2. Extract the archive anywhere and run `ytfast.exe` — no installer required. All settings, playlists, and cached binaries stay inside the portable `ytfast-data/` folder.
3. **Play music:**
   - Type any query into the top search bar (or click **Search** in the sidebar to focus it immediately) and press `Enter`.
   - Or paste any YouTube / YouTube Music / `youtu.be` video, Shorts, Live, or public/unlisted playlist URL.

> **Note:** Direct InnerTube playback works out of the box. If a stream falls back to `yt-dlp` and none is found in `PATH`, use the one-click **Install** / **Download yt-dlp** prompt in-app to fetch the official SHA-256 verified release binary.

---

## Controls & Shortcuts

| Scope | Shortcut / Action | Behavior |
| :--- | :--- | :--- |
| **Global (in-game)** | `Ctrl+Alt+Space` | Play / Pause |
| **Global (in-game)** | `Ctrl+Alt+←` / `Ctrl+Alt+→` | Previous / Next track |
| **Global (in-game)** | `Ctrl+Alt+↑` / `Ctrl+Alt+↓` | Adjust `ytfast` volume (`±5%`) independently of system volume |
| **Global (hardware)** | Media Keys / Windows SMTC | Play, Pause, Stop, Next, Previous + Windows media overlay metadata |
| **In-App** | `Space` | Play / Pause (when not typing in a text field) |
| **In-App** | `Ctrl+M` | Toggle Winamp Mini Player |
| **In-App** | `Ctrl+←` / `Ctrl+→` | Previous / Next track |
| **Mini Player** | Click LED Visualizer | Cycle `Spectrum` → `Oscilloscope` → `Off` |
| **Mini Player** | Drag title bar | Reposition floating mini deck |
| **System Tray** | Close (`X`) / Tray Left-Click | Hide to tray (`Close to tray` enabled) / Restore window |
| **System Tray** | Tray Right-Click | Quick menu: Show, Play/Pause, Next, Previous, Mini-Player, Quit |

---

## Build from Source & Packaging

### Prerequisites

- **Rust toolchain** (Edition 2024 — `rustup` stable)
- **Visual Studio Build Tools / MSVC** (`link.exe` on Windows x64)
- `yt-dlp` in `PATH` *(optional — can be downloaded from inside the app)*

### Commands (PowerShell)

```powershell
# Development run
cargo run

# Optimized release run (LTO, stripped, panic=abort)
cargo run --release

# Unit tests
cargo test --workspace --lib --bins

# Live Windows tray lifecycle + 0-spin CPU E2E tests
cargo test -p ytfast-app --test windows_tray_e2e -- --nocapture

# Build release binary and package portable ZIP + SHA256SUMS.txt into dist/
.\scripts\package-windows.ps1
```

---

## Architecture & Deep Dive

The workspace is split into four focused crates:

| Crate | Responsibility |
| :--- | :--- |
| [`crates/ytfast-app`](crates/ytfast-app) | `egui`/`eframe` desktop UI, Winamp mini-player, Tokio backend router, Win32 tray/SMTC/global hotkeys, embedded assets & `.ico` resource builder |
| [`crates/ytfast-audio`](crates/ytfast-audio) | Bounded 256 KiB HTTP Range streaming, `symphonia` 1-chunk probe decoder, 10-band biquad EQ, 8 ms lookahead limiter, lock-free spectrum/wave tap, `cpal` output |
| [`crates/ytfast-core`](crates/ytfast-core) | Core models (`Track`, `EqSettings`, `PlayQueue`), Radio Mix filter/diversity pipeline, YouTube link parser, SQLite `LibraryDb`, atomic `settings.json` & portable directory resolution |
| [`crates/ytfast-youtube`](crates/ytfast-youtube) | InnerTube `/search`, `/next` Radio Mix + continuation, `/player`, `/browse` fast paths, singleflight stream resolver, expiry cache, `yt-dlp` fallback & SHA-256 verified updater |

For implementation details, profiling methodology, and optimization benchmarks, see:
- [Development & Optimization History (English)](docs/DEVELOPMENT_AND_OPTIMIZATION.en.md)
- [Lịch sử phát triển & Tối ưu hóa (Tiếng Việt)](docs/DEVELOPMENT_AND_OPTIMIZATION.vi.md)

---

## Notes & License

- **Platform Support:** `ytfast` is designed **Windows-first** (Win32 System Tray lifecycle, SMTC integration, global hotkeys, and embedded `.ico` resources target Windows x64). Linux/macOS builds are not officially packaged or tested.
- **Disclaimer:** `ytfast` is an independent open-source audio client and is not affiliated with, endorsed by, or sponsored by YouTube or Google.

Licensed under the [MIT License](LICENSE) — Copyright (c) 2026 `huuduy117`.
