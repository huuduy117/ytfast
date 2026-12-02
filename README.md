# ytfast

Lightweight native YouTube music streamer built in Rust with `egui`, designed for low RAM/CPU/GPU overhead while gaming.

## Highlights

- **Ultra-light native GUI (`egui` + `glow`)** — no browser engine or WebView.
- **Close to System Tray (0% GPU)** — closing the window hides it to the system tray and stops rendering while music keeps playing.
- **In-Game Controls (no Alt+Tab):**
  - Hardware Media Keys & Windows SMTC overlay (`souvlaki`).
  - Global Hotkeys: `Ctrl+Alt+Space` (Play/Pause), `Ctrl+Alt+Left/Right` (Prev/Next), `Ctrl+Alt+Up/Down` (independent app volume).
- **Hybrid YouTube backend** — fast search and autoplay recommendations via InnerTube, reliable M4A/AAC audio resolution via `yt-dlp` with URL expiry caching and next-track prefetch.
- **Pure-Rust audio pipeline** — bounded 256 KiB HTTP Range streaming, `symphonia` M4A/AAC decoding, 10-band Winamp biquad EQ with soft limiter, post-EQ 16-bar spectrum analyzer, and `cpal` 100ms output buffering.
- **Local Library & Atomic Settings** — SQLite (`library.db`) for Liked Songs, Local Playlists, saved YouTube playlists, and Play History; atomic `settings.json` persistence (supports portable `ytfast-data` folder).
- **Winamp-style Mini-Player (`Ctrl+M`)** — Shade mode, Always-on-Top, and live spectrum display.

## Prerequisites

- Rust toolchain (`cargo` / `rustc`, Edition 2024)
- `yt-dlp` available in `PATH`

## Run

```sh
cargo run --release
```

## License

MIT
