# Lịch Sử Phát Triển & Tối Ưu Hóa `ytfast`

> **Ngôn ngữ / Language:** **Tiếng Việt** · [English](DEVELOPMENT_AND_OPTIMIZATION.en.md)

Tài liệu này ghi chép toàn bộ quá trình xây dựng, kiến trúc, tái thiết kế giao diện (UI/UX), tối ưu hiệu năng CPU/GPU/RAM và xử lý các lỗi đặc thù trên Windows của **ytfast** — từ những dòng code MVP đầu tiên cho tới phiên bản tối ưu hiện tại.

---

## 1. Mục Tiêu Thiết Kế Ban Đầu

`ytfast` được xây dựng nhằm giải quyết một bài toán thực tế: nghe nhạc YouTube trên Windows (đặc biệt trong lúc chơi game) mà **không gánh nặng RAM/CPU/GPU của trình duyệt hoặc ứng dụng Electron/WebView**.

Các ràng buộc cốt lõi ngay từ đầu:
- **100% Native Rust**: Giao diện `egui` + `eframe` (`glow`), không WebView, không Chromium.
- **Bộ nhớ giới hạn**: Đọc audio theo từng HTTP Range chunk 256 KiB, tránh tải toàn bộ file vào RAM.
- **0% GPU & ~0% CPU khi ẩn xuống System Tray**: Tắt hoàn toàn pipeline render và FFT khi không hiển thị, đồng thời vẫn duy trì phát nhạc, prefetch bài kế tiếp, autoplay và phím tắt toàn cục trong game.
- **Chất lượng âm thanh & trải nghiệm Winamp cổ điển**: 10-band biquad EQ, lookahead limiter chống vỡ tiếng, mini-player có Spectrum/Oscilloscope thời gian thực.

---

## 2. Kiến Trúc Workspace (4 Crates)

```
ytfast/
├── crates/
│   ├── ytfast-core/      # Data models, URL parser, PlayQueue, SQLite LibraryDb, atomic Settings
│   ├── ytfast-youtube/   # Hybrid InnerTube + yt-dlp resolver, stream expiry cache, SHA-256 updater
│   ├── ytfast-audio/     # HTTP Range reader, symphonia decoder, resampler, 10-band EQ, limiter, FFT, cpal
│   └── ytfast-app/       # eframe/egui GUI, theme & vector icons, tokio Backend, Windows Tray/Hotkeys/SMTC
├── docs/                 # Tài liệu phát triển & tối ưu (VI / EN)
├── scripts/              # Đóng gói bản portable Windows ZIP + SHA256SUMS.txt
└── .github/workflows/    # CI & GitHub Release tự động trên windows-latest
```

---

## 3. Quá Trình Phát Triển Theo Từng Giai Đoạn

### Giai đoạn 1 — MVP Cốt Lõi (`94033c0`)
Xây dựng toàn bộ khung ứng dụng 4 crates và pipeline phát nhạc đầu tiên:
- **`ytfast-core`**: Định nghĩa `Track`, `PlayQueue` (Repeat Off/All/One, Autoplay), bộ phân tích URL YouTube/YouTube Music (`link.rs`).
- **`ytfast-youtube`**: Kết hợp **InnerTube** (tìm kiếm nhanh, lấy danh sách gợi ý liên quan) và **`yt-dlp`** (lấy trực tiếp stream M4A/AAC ổn định kèm bộ nhớ đệm thời hạn URL `cache.rs`).
- **`ytfast-audio`**:
  - `HttpRangeSource` (`stream.rs`): tải từng chunk `256 KiB` hỗ trợ seek và phát hiện lỗi HTTP `403` (URL hết hạn) để tự động làm mới tại đúng vị trí đang nghe.
  - `AudioEngine` (`engine.rs`): giải mã M4A/AAC/MP3/Vorbis bằng `symphonia` (thuần Rust), `LinearResampler` chuyển sample rate, `EqProcessor` 10-band biquad (`eq.rs`), `SpectrumTap` 16-band FFT (`vis.rs`), xuất âm thanh qua `cpal` với buffer `100 ms` chống rè khi CPU game tăng đột biến.
- **`ytfast-app`**: Giao diện chính + Winamp-style Mini-Player (`Ctrl+M`), Shade Mode, Always-on-Top.

### Giai đoạn 2 — Thư Viện Cục Bộ & Tích Hợp Hệ Điều Hành (`b82dbd3`)
Hoàn thiện khả năng dùng hàng ngày và điều khiển trong game không cần Alt+Tab:
- **SQLite Library (`db.rs`)**: Lưu trữ cục bộ `Liked Songs`, `Recent History`, `Local Playlists` và playlist YouTube đã lưu (`library.db`).
- **Atomic Settings (`settings.rs`)**: Ghi `settings.json` an toàn theo cơ chế `write .tmp -> sync_all -> rename`, tránh hỏng cấu hình khi mất điện/crash; hỗ trợ chế độ portable nếu có thư mục `ytfast-data` cạnh file `.exe`.
- **Platform Integration (`platform/`)**:
  - **System Tray (`tray.rs`)**: Tạo icon 32×32 RGBA hoàn toàn bằng code, hỗ trợ click trái mở lại cửa sổ và menu chuột phải (`Show`, `Play/Pause`, `Next`, `Prev`, `Mini-Player`, `Quit`).
  - **SMTC Media Keys (`media_keys.rs`)**: Tích hợp phím media bàn phím và overlay Windows qua `souvlaki`.
  - **Global Hotkeys (`hotkeys.rs`)**: Phím tắt toàn cục `Ctrl+Alt + Space / ← → / ↑ ↓` không đụng phím game, cho phép tăng/giảm âm lượng riêng của `ytfast`.

### Giai đoạn 3 — Audio Mastering & Winamp Deck Nâng Cao (`ce54807`)
Nâng cấp DSP và khả năng tùy biến âm thanh:
- **8 ms Lookahead Peak Limiter (`limiter.rs`)**: Trì hoãn tín hiệu 8 ms để giảm gain mượt mà *trước* khi đỉnh tín hiệu bị EQ boost chạm ngưỡng `0.98`, triệt tiêu hiện tượng clipping mà không làm biến màu đoạn nhạc nhỏ.
- **Stereo Balance & Mono Downmix (`eq.rs`)**: Hữu ích khi chơi game chỉ đeo 1 bên tai nghe; vẫn hoạt động ngay cả khi 10-band EQ ở trạng thái bypass.
- **Custom EQ Presets**: Lưu, áp dụng và xóa preset EQ tùy chỉnh của người dùng.
- **Visualizer nâng cấp (`vis.rs`, `mini_player.rs`)**: Bổ sung chế độ **Oscilloscope** 64 điểm, thanh peak-hold rơi chậm kiểu Winamp, cùng 2 ngăn kéo gấp gọn `EQ` và `PL` (Queue) gắn trực tiếp trong Mini-Player.

### Giai đoạn 3.5 — Sửa Lỗi System Tray & Bộ Test E2E Win32 (`e8f5709`)
Khắc phục hàng loạt lỗi thực tế trên Windows (wakeup khi ẩn, thoát sạch không để lại ghost icon, lỗi `cbSize` của struct Win32) và xây dựng bộ kiểm thử tự động `crates/ytfast-app/tests/windows_tray_e2e.rs`:
- Chạy binary `ytfast.exe` thật với `YTFAST_DATA_DIR` cô lập.
- Gửi trực tiếp thông điệp Win32 (`WM_CLOSE`, `WM_COMMAND`) kiểm tra toàn bộ vòng đời: đóng xuống tray, khôi phục, điều khiển phát nhạc khi đang ẩn mà không cướp focus, bật/tắt Mini-Player, thoát sạch với exit code `0`.

### Giai đoạn 4 — Tự Động Tải/Cập Nhật `yt-dlp` Có Xác Thực SHA-256 & CI/CD (`2673718`)
- **`ytdlp.rs`**: Tải bản phát hành chính thức `yt-dlp.exe` từ GitHub, đối chiếu nghiêm ngặt mã băm **SHA-256** với `SHA2-256SUMS` bằng `ring`, ghi atomic và hot-swap trực tiếp mà không cần khởi động lại app. Ẩn hoàn toàn cửa sổ console bằng cờ `CREATE_NO_WINDOW` (`0x0800_0000`).
- **Packaging & CI**: Thêm `scripts/package-windows.ps1` (xuất file ZIP portable + `SHA256SUMS.txt`), `LICENSE` (MIT), và GitHub Actions `.github/workflows/ci.yml` tự động chạy unit tests, đóng gói và phát hành Release khi đẩy tag `v*`.

---

## 4. Tái Thiết Kế Giao Diện (`unslop` + `design.md`) (`b98f551`)

Từ bản MVP dùng widget `egui` mặc định (nhiều border thừa, chữ in hoa, ký tự ASCII làm nút bấm, màu đỏ và xanh neon tranh chấp nhau), toàn bộ UI được thiết kế lại theo hệ thống tập trung:

### Hệ thống Design Tokens (`crates/ytfast-app/src/ui/theme.rs`)
- **Bảng màu Graphite-Zinc thống nhất**: `BG_DEEP` (`#0C0C0E`), `BG_BASE` (`#111113`), `BG_SURFACE` (`#18181B`), `BG_RAISED` (`#222226`), `BG_HOVER` (`#2C2C31`), border hairline 1px (`#27272A`), 1 accent chính duy nhất (`ACCENT` `#E5484D`) và nút chính Play/CTA off-white (`#F4F4F5`).
- **Cô lập bảng màu `theme::led`**: Giữ màu xanh phosphor Winamp (`#38D978`) *chỉ* nằm trong màn hình LED/Visualizer của Mini-Player, không tràn ra giao diện chính.
- **Typography & System Fonts**: Nạp trực tiếp font hệ thống Windows (`segoeui.ttf` hỗ trợ đầy đủ tiếng Việt + `CascadiaMono.ttf`/`consola.ttf` cho số liệu tabular) ở startup — **0 KB phình dung lượng binary**.
- **Hệ thống Vector Icon thuần `egui::Painter`**: Thay thế toàn bộ ký tự ASCII (`|<`, `||`, `>`, `[]`, `x`, `+`, `*`, `♥`) bằng 22 vector icon vẽ hình học nét `1.5px` (không thêm crate SVG nặng), đồng thời sửa triệt để lỗi trùng ký hiệu `[]` giữa nút *Stop* và *Expand* ở Mini-Player.
- **Custom Audio Controls**:
  - `theme::scrubber`: Thanh tua 4px với thumb hiện mượt khi hover và lưu trạng thái kéo cục bộ — **sửa hoàn toàn bug thanh tua bị giật ngược về vị trí cũ khi đang kéo**.
  - `theme::volume_slider`: Đồng bộ thiết kế 4px kèm tooltip phần trăm âm lượng.
  - `theme::eq_fader`: Thanh trượt lưỡng cực có vạch mốc `0 dB` ở giữa, đổi màu xám mờ rõ ràng khi EQ bị bypass, và **double-click để reset về `0 dB`**.
- **Refactor toàn bộ màn hình**:
  - `sidebar.rs`: Chiều rộng chuẩn `248px`, `nav_row` toàn chiều ngang `34px`, nút xóa playlist chỉ hiện khi hover, footer neo động bằng `TopBottomPanel::bottom` (bỏ con số cứng `footer_h = 112.0`), thay thế copy dư thừa bằng `status_dot` và `keycap`.
  - `eq_panel.rs`: Chia bố cục rõ ràng, nhận diện preset đang hoạt động, gộp custom preset thành pill gọn kèm nút xóa tích hợp, thêm cột thước đo `+12 / 0 / -12 dB`.
  - `mini_player.rs` & `app.rs`: Khung 3 cột co giãn theo kích thước cửa sổ, nút Play/Pause tròn nổi bật làm tâm điểm, loại bỏ `ui.separator()` lặp lại ở mọi dòng bài hát và hàng đợi.

---

## 5. Quá Trình Tối Ưu Hiệu Năng CPU / GPU (Từ ~8.5% Xuống ~0–0.3%)

Đây là chặng tối ưu chuyên sâu nhất của dự án, đi qua **2 vòng phân tích và đo đạc thực nghiệm**.

### Vòng 1 — Tối Ưu Audio Engine, DSP, FFT & Gating UI (`1c2da1a`)

**Các nút cổ chai phát hiện được khi kiểm toán code:**
1. **UI repaint 5 Hz – 30 Hz khi ẩn/thu nhỏ**: `backend.rs` gọi `audio_ctx.request_repaint()` mỗi `200 ms` bất kể cửa sổ đang mở hay ẩn; `app.rs` chưa kiểm tra trạng thái `viewport().minimized` nên khi thu nhỏ xuống taskbar vẫn render 30 FPS ở Mini-Player.
2. **FFT chạy vô điều kiện trên luồng audio**: `engine.rs` gọi `spectrum.push_stereo()` ~43–47 lần/giây ngay cả ở cửa sổ chính (không hề có visualizer), khi ẩn xuống tray, hoặc khi `VIS OFF`. Mỗi lần gọi lại tính mới `128 × cos()` cho Hann window.
3. **Polling 83 Hz và cấp phát Heap liên tục trên luồng decode**:
   - `thread::sleep(12 ms)` khi ring buffer đầy làm luồng audio thức dậy ~83 lần/giây, vừa tốn context switch vừa gây trễ tới 12 ms cho lệnh Play/Pause/Seek.
   - `OutputRing::queued_frames()` khóa `Mutex<VecDeque>` chung với real-time callback của `cpal` chỉ để đọc độ dài buffer.
   - Mỗi packet AAC (~47 packet/giây) cấp phát mới **3 buffer trên Heap** (`SampleBuffer::new`, `to_stereo`, `resampler.process`) ≈ **140 allocations/giây**.
4. **Chi phí thừa trong EQ & Limiter**: Khi EQ bật nhưng để phẳng (`0 dB`), vẫn duyệt đủ 10 nhánh `if filter.active` × 2 kênh × 48 kHz (~960k branch/giây); `LookaheadLimiter` dùng phép chia lấy dư `% len` ở mỗi stereo frame (48k phép chia nguyên/giây).

**Giải pháp đã áp dụng:**
- **Visibility & Visualizer Gating (`Arc<AtomicBool>`)**:
  - Chia sẻ `ui_visible` (`!window_hidden && !minimized`) và `visualizer_active` (`ui_visible && mini_mode && vis != Off && Playing`) giữa `YtFastApp`, `Backend`, và `AudioEngine`.
  - Khi `!ui_visible`: dừng hoàn toàn việc gửi periodic `AudioEvent::Snapshot` và `request_repaint()` (lưu snapshot mới nhất vào 1 slot `Arc<Mutex<PlaybackSnapshot>>` để khôi phục tức thì khi mở lại).
  - Thêm sự kiện một lần `AudioEvent::PrefetchHint` phát đúng 1 lần/bài (khi còn ≤ 25 giây) để vẫn prefetch bài kế tiếp trong nền mà không cần đánh thức UI 5 lần/giây.
  - Khóa nhịp vẽ visualizer ở **30 FPS (`33 ms`)** chỉ khi mini-player visualizer thực sự hiển thị và đang phát; cửa sổ chính dùng snapshot **~4 FPS (`250 ms`)**; tạm dừng/ẩn = **0 FPS**.
- **Tối ưu Audio Thread**:
  - Bỏ qua hoàn toàn `spectrum.push_stereo()` khi `!visualizer_active`; tính trước bảng Hann window 128 điểm bằng `OnceLock`.
  - Theo dõi `queued_frames` bằng `AtomicUsize` (lock-free, không tranh chấp Mutex với `cpal`).
  - Áp dụng **hysteresis** (`MAX_QUEUED_FRAMES = 24_000` / `LOW_WATER_FRAMES = 16_000`) kết hợp **`cmd_rx.recv_timeout(80 ms)`** thay cho `thread::sleep(12 ms)` → giảm tần suất đánh thức luồng decode xuống ~6–10 lần/giây (giảm **~8–10×**), đồng thời phản hồi lệnh điều khiển **0 ms tức thì**. (Khi `visualizer_active == true`, dùng cửa sổ `20 ms` để giữ spectrum mượt 30 FPS).
  - Tái sử dụng 3 scratch buffer (`sample_buf`, `stereo_buf`, `resample_buf`) trên luồng audio → **0 heap allocation/packet**.
- **Tối ưu DSP & Build Profile**:
  - `EqProcessor`: gom danh sách các band thực sự khác `0 dB` (`active_bands`) lúc `update()` và bỏ qua hoàn toàn vòng lặp `f64` khi EQ phẳng (kèm unit test `enabled_but_flat_eq_is_exact_passthrough`).
  - `LookaheadLimiter`: thay `(write_pos + 1) % len` bằng nhánh vòng `if write_pos == len { write_pos = 0; }`.
  - `Cargo.toml`: khai báo rõ `opt-level = 3` cho `[profile.release]` và thêm `[profile.dev.package.ytfast-audio] opt-level = 2`.

---

### Vòng 2 — Điều Tra & Triệt Tiêu Lỗi Spin 1 Core Của `SW_HIDE` Trên Windows (`b9724db`)

**Phát hiện thực nghiệm trên Windows desktop (`cargo run --release`):**
Sau Vòng 1, đo thực tế trong Task Manager cho thấy một sự tương phản cực kỳ rõ ràng:
- **Cửa sổ đang mở (đang phát nhạc)**: tối đa **0.0 – 0.5% CPU** (toàn bộ tối ưu audio/EQ/UI đạt hiệu quả xuất sắc).
- **Thu nhỏ xuống Taskbar (`SW_MINIMIZE`)**: tối đa **0.3% CPU**.
- **Đóng xuống System Tray (`ViewportCommand::Visible(false)` / `SW_HIDE`)**: **~8.5% CPU** (ngốn trọn **1 logical CPU core**, ngay cả khi không phát nhạc!).

**Chẩn đoán nguyên nhân gốc rễ (Root Cause Analysis):**
Bằng cách viết bài test đo trực tiếp `GetProcessTimes` + `GetThreadTimes` trong `windows_tray_e2e.rs`, ta chứng minh được:
1. `YtFastApp::update()` **không hề bị gọi** (`0` lần gọi trong suốt 1.5 giây), nhưng luồng chính `main_tid` của `eframe`/`winit` đốt tới **1,375 ms CPU / 1,500 ms thời gian thực** (~100% 1 core).
2. Khi dùng `ViewportCommand::Visible(false)` (`ShowWindow(hwnd, SW_HIDE)`), Windows lập tức bắn `Focused(false)` / `CursorLeft`, khiến `eframe 0.31` lên lịch `repaint_when <= now` và gọi `winit::Window::request_redraw()` (`RedrawWindow(..., RDW_INTERNALPAINT)`).
3. Trên Windows, **OS bỏ qua hoàn toàn việc tổng hợp `WM_PAINT` cho cửa sổ `SW_HIDE`**, nên `WindowEvent::RedrawRequested` không bao giờ đến, `eframe` không bao giờ xóa cờ vẽ lại, và vòng lặp `winit::about_to_wait` quay vô hạn với `ControlFlow::WaitUntil(past)`!

**Giải pháp triệt để: Minimize + Ẩn Nút Taskbar Bằng COM `ITaskbarList`**
Thay vì tiếp tục vá víu xung quanh `SW_HIDE`, loại bỏ hoàn toàn `ViewportCommand::Visible(false)` / `SW_HIDE` trên đường đóng xuống tray:
1. **Khi đóng xuống tray (`hide_to_tray_native` trong `platform/mod.rs`)**:
   - Gọi `ShowWindow(hwnd, SW_MINIMIZE)` + `ViewportCommand::Minimized(true)` → đưa `eframe`/`winit` vào đúng trạng thái ngủ gốc **0–0.3% CPU / 0% GPU**.
   - Gọi trực tiếp COM **`ITaskbarList::DeleteTab(hwnd)`** (`ole32::CoCreateInstance` với `CLSID_TaskbarList`, không cần thêm crate) để gỡ nút ứng dụng khỏi thanh Taskbar Windows mà **không** cần dùng `WS_EX_TOOLWINDOW` (tránh lỗi thanh tiêu đề thu nhỏ lơ lửng góc dưới-trái màn hình).
2. **Khi khôi phục từ tray (`restore_from_tray_native`)**:
   - Gọi **`ITaskbarList::AddTab(hwnd)`** khôi phục nút Taskbar + `ShowWindow(hwnd, SW_RESTORE)` + `SetForegroundWindow(hwnd)` + `ViewportCommand::Minimized(false)` + `ViewportCommand::Focus`.
3. **Đánh thức khi đang thu nhỏ (`wake_ui`)**:
   - Nếu `IsIconic(hwnd) != 0`, gửi 1 thông điệp `PostMessageW(hwnd, WM_PAINT, 0, 0)` để `eframe` xử lý sự kiện tray/hotkey/autoplay trong đúng 1 frame rồi quay lại `ControlFlow::Wait` (không cướp focus).
4. **Kiểm thử chống hồi quy (Regression Test)**:
   - Bổ sung test `hidden_tray_window_does_not_spin_cpu` trong `crates/ytfast-app/tests/windows_tray_e2e.rs` đo trực tiếp thời gian CPU của process và `main_tid` sau khi đóng xuống tray và sau khi bấm menu tray khi đang ẩn.

---

## 6. Tối Ưu Độ Trễ Phát Bài, Mở Playlist & Chuyển Bài (Next)

1. **Đường nhanh InnerTube `/player` (`VISIONOS` + `visitorData`) & `/browse` + Fallback `yt-dlp` Gọn Nhẹ (`crates/ytfast-youtube`)**:
   - Bổ sung `InnerTubeClient::player` dùng client `VISIONOS` (timeout 6s) kèm `visitorData` ẩn danh (`POST /youtubei/v1/visitor_id` -> fallback `GET /sw.js_data`, thu thập thụ động từ `responseContext.visitorData` và nạp trước khi khởi động), lấy trực tiếp URL `audio/mp4` (`mp4a`) không mã hóa chữ ký chỉ trong **~93–113 ms** mà không cần gọi `yt-dlp.exe`.
   - Bổ sung `InnerTubeClient::playlist` qua `/youtubei/v1/browse` (timeout 8s) để tải danh sách phát nhanh.
   - Tự động fallback sang `yt-dlp` với cờ gọn nhẹ (`--no-check-formats`, `--no-cache-dir`, `--socket-timeout 15`, `--extractor-args youtube:player_client=visionos,web;skip=hls,dash,translated_subs`, fallback `filesize_approx`) và `kill_on_drop(true)`.
   - Bổ sung cơ chế gộp yêu cầu trùng `InFlightGuard` (`broadcast::channel`) trong `YouTubeService::resolve_audio_stream_opts`, bộ ngắt mạch `403` liên tiếp (`innertube_403_streak`) và tự động dọn các URL `IOS` lỗi khỏi `stream_cache` khi khởi động.
2. **Symphonia 1-Chunk Fast Probe (`crates/ytfast-audio`)**:
   - Đo thực tế cho thấy `symphonia-format-isomp4` quét toàn bộ các atom từ đầu tới cuối file (`6–14` request HTTP Range tuần tự, `134–420 ms`) mỗi khi `MediaSource::is_seekable()` trả về `true` trong `IsoMp4Reader::try_new()`.
   - Khóa `HttpRangeSource::is_seekable()` bằng cờ `seekable_enabled: Arc<AtomicBool>` (`false` trong lúc `get_probe().format(...)`, bật lại `true` ngay sau khi probe xong, kèm fallback thử lại nếu gặp file MP4 không faststart), giảm chi phí probe xuống **đúng `1` HTTP Range request (`0 ms` probe)** mà vẫn tua nhạc bình thường.
3. **Prefetch Ngay 1–2 Bài Kế Tiếp (`ytfast-core`, `ytfast-app`)**:
   - Bổ sung `PlayQueue::peek_upcoming(2)` và thay ngưỡng chờ `<= 25s` cuối bài bằng `prefetch_upcoming()` (`BackendCommand::PrefetchBatch`, giới hạn 2 luồng qua Tokio `Semaphore`), kích hoạt ngay khi có `TrackMetadata`, `RelatedLoaded`, thao tác sửa hàng đợi (`PlayNext`/`Enqueue`/`RemoveFromQueue`/`ClearQueue`), và giữ `AudioEvent::PrefetchHint` làm chốt an toàn cho bài dài.
4. **Hủy Tác Vụ Cũ Khi Bấm Next Nhanh (`crates/ytfast-app/src/backend.rs`)**:
   - Chuyển `latest_play_gen` sang `AtomicU64`, lưu `active_play_task` và `active_prefetch_tasks`, gọi `.abort()` ngay với tác vụ `OpenLink`/`PlayTrack` cũ (dừng tiến trình `yt-dlp.exe` con nhờ `kill_on_drop(true)`), hủy các prefetch không còn trong hàng đợi, và chặn mọi sự kiện `Ok`/`Err` từ generation cũ.
5. **HTTP Pooling, Khôi Phục `403` Ở Byte 0, Lưu Bền `stream_cache` & Timing `RUST_LOG=debug`**:
   - Tinh chỉnh `connect_timeout(5s)`, `tcp_keepalive(30s)`, `pool_idle_timeout(90s)` và `pool_max_idle_per_host(8)` cho cả hai `reqwest` client.
   - Truyền `User-Agent` khớp InnerTube vào `HttpRangeSource` và sửa `AudioEngine::open_track` để lỗi `403` ngay ở byte 0 phát `AudioEvent::StreamExpired` (tự động `force_refresh` 1 lần qua `yt-dlp`, chống lặp bởi `expired_retry_video_id` trong `app.rs`).
   - Bổ sung bảng `stream_cache` trong `LibraryDb` (`library.db`): nạp trước các URL còn hạn vào `StreamCache` khi khởi động, ghi bất đồng bộ bằng `spawn_blocking`, và xóa khi bị `403`/làm mới.
   - Bổ sung log đo thời gian chi tiết theo từng giai đoạn ở mức `RUST_LOG=debug`.

---

## 7. Tối Ưu Responsive Layout, Resize & Thanh Player Đối Xứng

1. **Breakpoint Tập Trung & Kích Thước Cửa Sổ Tối Thiểu Động (`ui/theme.rs`, `main.rs`, `app.rs`)**:
   - Định nghĩa `LayoutTier` (`Compact < 860 px`, `Standard 860–1299 px` tự mở queue ở `>= 1040 px`, `Wide >= 1300 px`), `COMPACT_HEIGHT_THRESHOLD` (`580 px`), `MAIN_DEFAULT_SIZE` (`[1140.0, 680.0]`) và `MAIN_MIN_SIZE` (`[640.0, 480.0]`) trong `ui/theme.rs`.
   - `sync_window_chrome` cập nhật động `ViewportCommand::MinInnerSize` khi chuyển qua lại chế độ Winamp mini-player và khôi phục đúng `last_main_size` của người dùng.
2. **Ngăn Đóng/Mở Linh Hoạt, Hàng Bài Hát Gọn & EQ Thích Ứng (`app.rs`, `ui/sidebar.rs`, `ui/eq_panel.rs`)**:
   - Bổ sung `UiAction::ToggleSidebar` / `ToggleQueue` (`Icon::Sidebar`, `Icon::Queue`) tự ẩn ở tier `Compact` (chỉ mở tối đa 1 ngăn khi bật thủ công), đồng thời căn giữa danh sách bài hát tối đa `CENTRAL_MAX_CONTENT_WIDTH` (`1120 px`) trên màn hình rộng.
   - Hàng bài hát gộp các nút phụ (`Next`, `Queue`, `+PL`, `Remove`) vào menu `Icon::More` khi bề rộng `< 480 px`; `eq_panel` tự xuống dòng thanh `Balance` dưới `460 px`, giới hạn vùng preset trong `ScrollArea` cao tối đa `64 px`, thu gọn fader khi cửa sổ thấp `< 580 px` và căn giữa cụm fader trên màn hình rộng.
3. **Thanh Player Đáy 3 Vùng Đối Xứng Tuyệt Đối (`app.rs`, `ui/theme.rs`)**:
   - Chia thanh đáy bằng `allocate_new_ui(UiBuilder::new().max_rect(...))` thành hai cánh `left_rect` và `right_rect` bằng nhau (`side_w = (total_w * 0.28).clamp(180.0, 300.0)` với fallback gọn dưới `720 px`) và vùng `center_rect` luôn nằm chính giữa cửa sổ.
   - Cắt clip theo từng vùng, bật `.truncate()` + tooltip cho tên bài hát/kênh để độ dài tiêu đề không làm lệch cụm nút phát/scrubber ở giữa, và neo cụm EQ/Mute/Volume sát mép phải.
4. **Cắt Chữ Ellipsis Chuẩn & Render Không Cấp Phát (`ui/theme.rs`, `ui/sidebar.rs`, `ui/mini_player.rs`, `app.rs`)**:
   - Bổ sung `theme::paint_truncated_text` (`LayoutJob::simple_singleline` + `TextWrapping::truncate_at_width`) cho các hàng nav/playlist/queue/mini-queue và loại bỏ việc clone `Vec<Track>`, `queue.current()` và chuỗi nhãn tần số EQ mỗi frame.
5. **Kích Thước Mini-Player Chính Xác & Thoát Fullscreen/Maximized (`ui/theme.rs`, `ui/mini_player.rs`, `ui/eq_panel.rs`, `app.rs`)**:
   - Tập trung hằng số chiều cao mini-player trong `ui/theme.rs` (`MINI_BASE_HEIGHT = 192.0`, `MINI_EQ_HEIGHT = 128.0`, `MINI_PL_HEIGHT = 148.0`, `MINI_SHADE_HEIGHT = 44.0`) và chỉnh `fader_column` compact (`fader_h + 16.0`), triệt tiêu cắt mép dưới ở mọi tổ hợp ngăn `EQ`/`PL` và đồng bộ `MinInnerSize` + `InnerSize` qua `mini_player::window_size`.
   - `sync_window_chrome` thoát `Fullscreen(false)` / `Maximized(false)` khi vào Mini Player, áp dụng lại kích thước mục tiêu tối đa 3 frame qua `pending_mini_resize` nếu `winit` hoãn resize trong frame đầu (không polling khi rảnh), và khôi phục trạng thái maximized/fullscreen trước đó khi quay lại cửa sổ chính.
   - Mở rộng vùng bấm nút thanh tiêu đề mini-player lên `26×24 px` (`MINI_TITLE_BTN_SIZE`, khoảng cách `4 px`) qua `theme::icon_button_sized` và giới hạn `ViewportCommand::StartDrag` vào vùng trống ngoài cụm nút/visualizer để tránh kéo nhầm cửa sổ khi bấm.
6. **Logo & Hệ Thống Icon Đa Độ Phân Giải, Nhúng Tài Nguyên Win32 (`assets/`, `build.rs`, `src/assets.rs`, `main.rs`, `platform/tray.rs`, `app.rs`)**:
   - Nhúng `assets/ytfast-wordmark-transparent.png` và hiển thị ở top bar cửa sổ chính qua `egui::Image::from_texture` ở chiều cao `26 px` logic (`52 px` texture 2× HiDPI) với `Sense::empty()` cùng bộ downsample premultiplied-alpha (không viền tối).
   - Gắn `assets/ytfast-system-tray-transparent.png` (`256×256` RGBA đã pad trắng phần trong suốt) vào `ViewportBuilder::with_icon` cho thanh tiêu đề và taskbar (khi mở & thu nhỏ), đồng thời cập nhật `tray::build_tray_icon` ưu tiên `Icon::from_resource(1, None)` và fallback PNG đúng kích thước `SM_CXSMICON`.
   - Thêm `crates/ytfast-app/build.rs` viết bằng `std` thuần (không thêm dependency) để chuyển `assets/ytfast.ico` đa độ phân giải (`16, 20, 24, 32, 48, 64, 256 px`) thành Win32 `.res` và nhúng thẳng vào `ytfast.exe` trên `windows-msvc`.

---

## 8. Nâng Cấp Autoplay & Radio Mix

1. **InnerTube `/next` Radio Mix & Session `visitorData` (`ytfast-youtube/src/innertube.rs`, `lib.rs`)**:
   - Bổ sung `InnerTubeClient::radio_mix` (`YouTubeService::radio_mix`) ưu tiên `RDAMVM{video_id}` (fallback sang `RD{video_id}`) để lấy ~25 bài nhạc liên quan kèm token `continuation`, đồng thời fallback mượt sang Watch Next (`compactVideoRenderer`) với video không phải nhạc/podcast.
   - Giữ cố định một `visitorData` cho suốt phiên làm việc và đính kèm vào các request WEB `/next`, `/search`, `/browse` để YouTube thích nghi gợi ý theo phiên nghe mà không cần đăng nhập.
2. **Bộ Lọc Thông Minh & Đa Dạng Nghệ Sĩ Phía Client (`ytfast-core/src/autoplay.rs`, `queue.rs`)**:
   - Xây dựng `filter_radio_candidates` lọc trùng chặt chẽ (ID đã phát trong phiên, hàng đợi hiện tại, và `play_history` SQLite), lọc thời lượng (`60 giây–15 phút`, nới trần khi bài gốc `> 15 phút`), và giới hạn tối đa `2` bài liên tiếp cùng kênh/nghệ sĩ (chuẩn hóa hậu tố ` - Topic`, hoãn bài dư về sau thay vì bỏ khi ít ứng viên).
3. **Tự Nối Hàng Đợi Vô Hạn, Seed Từ Search & UI (`ytfast-app/src/backend.rs`, `app.rs`, `ui/theme.rs`, `ui/mod.rs`)**:
   - Thay `FetchRelated` một lần bằng `FetchRadioMix`: tự động tải tiếp trong nền khi Autoplay bật và hàng đợi còn `<= 3` bài (có cờ `autoplay_fetch_in_flight` và `radio_session_id` chống trùng/lệch phiên), đưa thẳng bài mới vào pipeline prefetch `VISIONOS /player`.
   - Phát bài từ kết quả Tìm kiếm hoặc link video đơn dùng `PlayQueue::play_single` để `Up Next` được lấp đầy bằng Radio Mix đã lọc (thay vì các kết quả tìm kiếm na ná nhau), trong khi Playlist / Liked Songs vẫn giữ nguyên toàn bộ danh sách và các thao tác `Play Next` / `Add to Queue` luôn ưu tiên phát trước bài Radio Mix (`manual_upcoming_len`).
   - Thêm vector icon `Icon::Radio` trong `ui/theme.rs`, nút bật/tắt Autoplay Radio cân xứng trên thanh player đáy, tự động chuyển bài khi bấm Next lúc Radio Mix đang tải, và hành động `"Start Radio"` trên mọi hàng bài hát (Tìm kiếm, Liked, Lịch sử, Playlist).

---

## 9. Tổng Kết Kết Quả Đo Đạc

| Trạng thái / Hạng mục | Trước tối ưu | Sau tối ưu |
| --- | --- | --- |
| Đang mở cửa sổ & phát nhạc (release) | ~5–7% CPU | **0.0 – 0.5% CPU** |
| Thu nhỏ xuống Taskbar | ~5–7% CPU (vẫn render UI/FFT) | **0.0 – 0.3% CPU / 0% GPU** |
| Đóng xuống System Tray (idle / playing) | **~8.5% CPU** (`1,375 ms / 1,500 ms` spin 1 core) | **`0 ms` main-thread CPU / `0.0 – 0.3%` tổng CPU, 0% GPU** |
| Tần suất thức dậy luồng audio decode | ~83 lần/giây (`sleep(12ms)`) | **~6–10 lần/giây** (`recv_timeout` + hysteresis) |
| Cấp phát Heap trên luồng audio | 3 allocs/packet (~140/giây) | **0 allocs/packet** |
| Chi phí FFT khi không bật Mini Visualizer | ~47 FFT/giây + `128×cos()` mỗi packet | **0% (bypass hoàn toàn)** |
| Phát bài mới chưa cache (cold start) | **~4,539 ms** (`yt-dlp.exe` + 14-req probe) | **154–180 ms** (`95–98 ms` `VISIONOS` `/player` + `55–84 ms` 1-chunk HTTP/decode; **nhanh hơn ~25–29×**) |
| Bấm Next sang bài đã prefetch | **~3,644 ms** (trượt cache trước `<= 25s` cuối) | **45–70 ms** (`0 ms` cache hit + `45–69 ms` 1-chunk HTTP + `0 ms` probe; **nhanh hơn ~52–81×**) |
| Probe container bài đã cache | **134–420 ms** (`6–14` request HTTP Range) | **0 ms** (`1` request HTTP Range) |
| Kiểm thử tự động | 16 unit tests | **46 unit tests + 3 live Win32 E2E tests (gồm CPU spin guard)** |
