# ytfast

Lightweight native YouTube music streamer built in Rust with `egui`, designed for low RAM/CPU/GPU overhead while gaming.

## Highlights

- **Ultra-light native GUI (`egui` + `glow`)** — no browser engine or WebView.
- **Hybrid YouTube backend** — fast search and autoplay recommendations via InnerTube, reliable M4A/AAC audio resolution via `yt-dlp` with URL expiry caching and next-track prefetch.
- **Pure-Rust audio pipeline** — bounded 256 KiB HTTP Range streaming, `symphonia` M4A/AAC decoding, 10-band Winamp biquad EQ with soft limiter, post-EQ 16-bar spectrum analyzer, and `cpal` 100ms output buffering.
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
