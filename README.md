# ytfast

Lightweight native YouTube music streamer built in Rust with `egui`, designed for low RAM/CPU/GPU overhead while gaming.

## Highlights

- **Ultra-light native GUI (`egui` + `glow`)** — no browser engine or WebView.
- **Close to System Tray (0% GPU)** — closing the window hides it to the system tray and stops rendering while music keeps playing.
- **In-Game Controls (no Alt+Tab):**
  - Hardware Media Keys & Windows SMTC overlay (`souvlaki`).
  - Global Hotkeys: `Ctrl+Alt+Space` (Play/Pause), `Ctrl+Alt+Left/Right` (Prev/Next), `Ctrl+Alt+Up/Down` (independent app volume).
- **Hybrid YouTube backend** — fast InnerTube `/search`, `/next` (autoplay), `/player` (direct M4A stream resolution), and `/browse` (playlists) with automatic `yt-dlp` fallback, in-flight singleflight deduplication, rapid-skip task cancellation, immediate 2-track background prefetch, and automatic `403` URL refresh recovery.
- **Pure-Rust audio & DSP pipeline** — bounded 256 KiB HTTP Range streaming, `symphonia` M4A/AAC decoding, 10-band Winamp biquad EQ with stereo balance, mono downmix, custom saved presets, 8ms lookahead limiter, post-EQ peak-hold spectrum + oscilloscope tap, and `cpal` 100ms output buffering.
- **Local Library & Atomic Settings** — SQLite (`library.db`) for Liked Songs, Local Playlists, saved YouTube playlists, Play History, and persistent unexpired `stream_cache` URLs; atomic `settings.json` persistence (supports portable `ytfast-data` folder).
- **Built-in `yt-dlp` downloader & updater** — downloads official `yt-dlp` releases from GitHub with strict SHA-256 verification against `SHA2-256SUMS` and hot-swaps without restarting.
- **Winamp-style Mini-Player (`Ctrl+M`)** — Shade mode (with live mini visualizer), Always-on-Top, click-to-cycle Spectrum / Oscilloscope / Off, and inline stackable `EQ` and `PL` (Queue) drawers.

## Prerequisites

- Rust toolchain (`cargo` / `rustc`, Edition 2024)
- `yt-dlp` in `PATH` (or click **Download yt-dlp** inside the app)

## Run & Package

```powershell
# Run optimized release build
cargo run --release

# Package portable Windows ZIP + SHA256SUMS.txt into dist/
.\scripts\package-windows.ps1
```

## License

MIT
