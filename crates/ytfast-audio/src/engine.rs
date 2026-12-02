use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use reqwest::blocking::Client;
use symphonia::core::audio::{SampleBuffer, SignalSpec};
use symphonia::core::codecs::{CODEC_TYPE_NULL, DecoderOptions};
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::{FormatOptions, SeekMode, SeekTo};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;
use symphonia::core::units::Time;
use tracing::{debug, error, info, warn};
use ytfast_core::{EqSettings, PlaybackPhase, PlaybackSnapshot};

use crate::eq::EqProcessor;
use crate::limiter::LookaheadLimiter;
use crate::stream::HttpRangeSource;
use crate::vis::SpectrumTap;

/// Keep ~0.5 seconds of stereo float PCM queued between decoder and audio callback (~192 KiB).
const MAX_QUEUED_FRAMES: usize = 24_000;
/// Hysteresis low-water mark when visualizer is off (~333 ms buffered -> ~167 ms decode bursts,
/// cutting audio thread wakeups from ~83 Hz down to ~6-10 Hz).
const LOW_WATER_FRAMES: usize = 16_000;
/// Tighter low-water mark when the mini-player visualizer is actively rendered (~33 ms cadence).
const VIS_LOW_WATER_FRAMES: usize = 22_400;
/// Visible progress snapshot cadence (~4 FPS is plenty for mm:ss + scrubber without GPU churn).
const SNAPSHOT_INTERVAL: Duration = Duration::from_millis(250);
/// Default output buffer length (100 ms) so gaming CPU spikes never cause crackles.
const TARGET_BUFFER_MS: u32 = 100;

#[derive(Debug)]
pub enum AudioCommand {
    PlayUrl {
        generation: u64,
        video_id: String,
        url: String,
        content_length: Option<u64>,
        user_agent: Option<String>,
        start_secs: Option<f64>,
    },
    Pause,
    Resume,
    Stop,
    Seek(f64),
    SetVolume(f32),
    SetMuted(bool),
    SetEq(EqSettings),
    Shutdown,
}

#[derive(Clone, Debug)]
pub enum AudioEvent {
    Snapshot(PlaybackSnapshot),
    /// Emitted once per track when crossing the next-track prefetch threshold so background
    /// prefetch works seamlessly even while hidden in tray with 0 periodic UI snapshots.
    PrefetchHint { generation: u64 },
    TrackFinished { generation: u64, video_id: String },
    StreamExpired { generation: u64, video_id: String, position_secs: f64 },
    Error { generation: u64, message: String },
}

struct OutputRing {
    samples: Mutex<VecDeque<f32>>,
    queued_frames: AtomicUsize,
    target_volume: AtomicU32,
    muted: AtomicBool,
    played_frames: AtomicU64,
}

impl OutputRing {
    fn new(volume: f32) -> Arc<Self> {
        Arc::new(Self {
            samples: Mutex::new(VecDeque::with_capacity(MAX_QUEUED_FRAMES * 2)),
            queued_frames: AtomicUsize::new(0),
            target_volume: AtomicU32::new(volume.clamp(0.0, 1.0).to_bits()),
            muted: AtomicBool::new(false),
            played_frames: AtomicU64::new(0),
        })
    }

    fn clear(&self) {
        if let Ok(mut q) = self.samples.lock() {
            q.clear();
            self.queued_frames.store(0, Ordering::Release);
        }
    }

    #[inline]
    fn queued_frames(&self) -> usize {
        self.queued_frames.load(Ordering::Relaxed)
    }

    fn push_stereo(&self, data: &[f32]) {
        if let Ok(mut q) = self.samples.lock() {
            q.extend(data.iter().copied());
            self.queued_frames.store(q.len() / 2, Ordering::Release);
        }
    }
}

struct AudioOutput {
    stream: cpal::Stream,
    sample_rate: u32,
    paused: bool,
}

impl AudioOutput {
    fn open(ring: Arc<OutputRing>) -> Result<Self> {
        let host = cpal::default_host();
        let device = host
            .default_output_device()
            .ok_or_else(|| anyhow!("No audio output device found"))?;
        let supported = device.default_output_config()?;
        let sample_rate = supported.sample_rate().0;
        let out_channels = supported.channels() as usize;
        let mut config: cpal::StreamConfig = supported.config();

        // Request a generous ~100ms buffer when the host exposes a range (reduces gaming underruns).
        if let cpal::SupportedBufferSize::Range { min, max } = *supported.buffer_size() {
            let target = (sample_rate / (1000 / TARGET_BUFFER_MS)).clamp(min, max);
            config.buffer_size = cpal::BufferSize::Fixed(target);
        }

        let stream = match supported.sample_format() {
            cpal::SampleFormat::F32 => {
                build_stream::<f32>(&device, &config, out_channels, sample_rate, ring)?
            }
            cpal::SampleFormat::I16 => {
                build_stream::<i16>(&device, &config, out_channels, sample_rate, ring)?
            }
            cpal::SampleFormat::U16 => {
                build_stream::<u16>(&device, &config, out_channels, sample_rate, ring)?
            }
            other => return Err(anyhow!("Unsupported audio sample format: {other:?}")),
        };
        stream.pause()?;
        info!(sample_rate, out_channels, "Opened cpal audio output");
        Ok(Self {
            stream,
            sample_rate,
            paused: true,
        })
    }

    fn play(&mut self) {
        if self.paused {
            if let Err(e) = self.stream.play() {
                warn!("Failed to start audio stream: {e}");
            } else {
                self.paused = false;
            }
        }
    }

    fn pause(&mut self) {
        if !self.paused {
            if let Err(e) = self.stream.pause() {
                warn!("Failed to pause audio stream: {e}");
            } else {
                self.paused = true;
            }
        }
    }
}

fn build_stream<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    out_channels: usize,
    sample_rate: u32,
    ring: Arc<OutputRing>,
) -> Result<cpal::Stream>
where
    T: cpal::SizedSample + cpal::FromSample<f32>,
{
    let mut current_gain = 0.0_f32;
    let ramp_step = 1.0 / (sample_rate as f32 * 0.03).max(1.0);

    let stream = device.build_output_stream(
        config,
        move |data: &mut [T], _| {
            let target_gain = if ring.muted.load(Ordering::Relaxed) {
                0.0
            } else {
                f32::from_bits(ring.target_volume.load(Ordering::Relaxed))
            };

            let Ok(mut q) = ring.samples.try_lock() else {
                for s in data.iter_mut() {
                    *s = T::from_sample(0.0);
                }
                return;
            };

            let mut frames_consumed = 0u64;
            for frame in data.chunks_exact_mut(out_channels) {
                if (current_gain - target_gain).abs() <= ramp_step {
                    current_gain = target_gain;
                } else if current_gain < target_gain {
                    current_gain += ramp_step;
                } else {
                    current_gain -= ramp_step;
                }

                let (l, r) = match (q.pop_front(), q.pop_front()) {
                    (Some(l), Some(r)) => {
                        frames_consumed += 1;
                        (l * current_gain, r * current_gain)
                    }
                    _ => (0.0, 0.0),
                };

                if out_channels == 1 {
                    frame[0] = T::from_sample(0.5 * (l + r));
                } else {
                    frame[0] = T::from_sample(l);
                    frame[1] = T::from_sample(r);
                    for extra in frame.iter_mut().skip(2) {
                        *extra = T::from_sample(0.0);
                    }
                }
            }
            if frames_consumed > 0 {
                ring.queued_frames.store(q.len() / 2, Ordering::Release);
                ring.played_frames
                    .fetch_add(frames_consumed, Ordering::Relaxed);
            }
        },
        |err| error!("cpal output stream error: {err}"),
        None,
    )?;
    Ok(stream)
}

/// Public handle used by the app/backend to drive the dedicated audio thread.
pub struct AudioEngine {
    cmd_tx: mpsc::Sender<AudioCommand>,
    cancel_flag: Arc<AtomicBool>,
    spectrum: Arc<SpectrumTap>,
    ui_visible: Arc<AtomicBool>,
    visualizer_active: Arc<AtomicBool>,
    latest_snapshot: Arc<Mutex<PlaybackSnapshot>>,
}

impl AudioEngine {
    pub fn spawn(on_event: impl Fn(AudioEvent) + Send + 'static) -> Self {
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let cancel_flag = Arc::new(AtomicBool::new(false));
        let spectrum = SpectrumTap::new();
        let ui_visible = Arc::new(AtomicBool::new(true));
        let visualizer_active = Arc::new(AtomicBool::new(false));
        let latest_snapshot = Arc::new(Mutex::new(PlaybackSnapshot::default()));

        let thread_cancel = cancel_flag.clone();
        let thread_spectrum = spectrum.clone();
        let thread_ui_visible = ui_visible.clone();
        let thread_vis_active = visualizer_active.clone();
        let thread_snapshot = latest_snapshot.clone();
        thread::Builder::new()
            .name("ytfast-audio".into())
            .spawn(move || {
                run_audio_thread(
                    cmd_rx,
                    thread_cancel,
                    thread_spectrum,
                    thread_ui_visible,
                    thread_vis_active,
                    thread_snapshot,
                    on_event,
                )
            })
            .expect("spawn audio thread");

        Self {
            cmd_tx,
            cancel_flag,
            spectrum,
            ui_visible,
            visualizer_active,
            latest_snapshot,
        }
    }

    pub fn send(&self, cmd: AudioCommand) {
        if matches!(cmd, AudioCommand::PlayUrl { .. } | AudioCommand::Stop | AudioCommand::Shutdown) {
            self.cancel_flag.store(true, Ordering::Relaxed);
        }
        let _ = self.cmd_tx.send(cmd);
    }

    pub fn spectrum(&self) -> Arc<SpectrumTap> {
        self.spectrum.clone()
    }

    pub fn ui_visible_flag(&self) -> Arc<AtomicBool> {
        self.ui_visible.clone()
    }

    pub fn set_ui_visible(&self, visible: bool) {
        self.ui_visible.store(visible, Ordering::Relaxed);
    }

    pub fn set_visualizer_active(&self, active: bool) {
        self.visualizer_active.store(active, Ordering::Relaxed);
    }

    pub fn latest_snapshot(&self) -> PlaybackSnapshot {
        self.latest_snapshot
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }
}

impl Drop for AudioEngine {
    fn drop(&mut self) {
        self.send(AudioCommand::Shutdown);
    }
}

struct ActiveTrack {
    generation: u64,
    video_id: String,
    format: Box<dyn symphonia::core::formats::FormatReader>,
    decoder: Box<dyn symphonia::core::codecs::Decoder>,
    track_id: u32,
    src_rate: u32,
    src_channels: usize,
    duration_secs: Option<f64>,
    position_secs: f64,
    forbidden: Arc<AtomicBool>,
    resampler: LinearResampler,
    eof: bool,
    prefetch_notified: bool,
    open_started_at: Instant,
    range_requests: Arc<AtomicUsize>,
    first_packet_logged: bool,
}

fn run_audio_thread(
    cmd_rx: mpsc::Receiver<AudioCommand>,
    cancel_flag: Arc<AtomicBool>,
    spectrum: Arc<SpectrumTap>,
    ui_visible: Arc<AtomicBool>,
    visualizer_active: Arc<AtomicBool>,
    latest_snapshot: Arc<Mutex<PlaybackSnapshot>>,
    on_event: impl Fn(AudioEvent) + Send + 'static,
) {
    let http = Client::builder()
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36")
        .connect_timeout(Duration::from_secs(5))
        .tcp_keepalive(Duration::from_secs(30))
        .pool_idle_timeout(Duration::from_secs(90))
        .pool_max_idle_per_host(8)
        .timeout(Duration::from_secs(15))
        .build()
        .expect("reqwest blocking client");

    let ring = OutputRing::new(0.8);
    let mut output: Option<AudioOutput> = None;
    let mut active: Option<ActiveTrack> = None;
    let mut eq = EqProcessor::new(48_000, EqSettings::default());
    let mut limiter = LookaheadLimiter::new(48_000);
    let mut phase = PlaybackPhase::Stopped;
    let mut volume = 0.8_f32;
    let mut muted = false;
    let mut last_report = Instant::now();
    let mut draining_buffer = false;
    let mut pending_cmd: Option<AudioCommand> = None;

    // Reusable per-packet scratch buffers -> 0 heap allocations in the steady-state decode loop.
    let mut sample_buf: Option<SampleBuffer<f32>> = None;
    let mut sample_buf_spec: Option<(u64, SignalSpec)> = None;
    let mut stereo_buf: Vec<f32> = Vec::with_capacity(4096);
    let mut resample_buf: Vec<f32> = Vec::with_capacity(4096);

    let emit_snapshot = |phase: PlaybackPhase,
                         active: &Option<ActiveTrack>,
                         volume: f32,
                         muted: bool,
                         force_emit: bool,
                         on_event: &dyn Fn(AudioEvent)| {
        let (position_secs, duration_secs) = active
            .as_ref()
            .map(|a| (a.position_secs, a.duration_secs))
            .unwrap_or((0.0, None));
        let snap = PlaybackSnapshot {
            phase,
            position_secs,
            duration_secs,
            volume,
            muted,
        };
        if let Ok(mut guard) = latest_snapshot.lock() {
            *guard = snap.clone();
        }
        if force_emit || ui_visible.load(Ordering::Relaxed) {
            on_event(AudioEvent::Snapshot(snap));
        }
    };

    loop {
        // When idle or paused, block cleanly on cmd_rx -> 0% CPU.
        let cmd = if let Some(c) = pending_cmd.take() {
            Some(c)
        } else if phase == PlaybackPhase::Playing && active.is_some() {
            match cmd_rx.try_recv() {
                Ok(c) => Some(c),
                Err(mpsc::TryRecvError::Empty) => None,
                Err(mpsc::TryRecvError::Disconnected) => break,
            }
        } else {
            match cmd_rx.recv() {
                Ok(c) => Some(c),
                Err(_) => break,
            }
        };

        if let Some(cmd) = cmd {
            match cmd {
                AudioCommand::Shutdown => {
                    if let Some(out) = &mut output {
                        out.pause();
                    }
                    break;
                }
                AudioCommand::SetVolume(v) => {
                    volume = v.clamp(0.0, 1.0);
                    ring.target_volume.store(volume.to_bits(), Ordering::Relaxed);
                    emit_snapshot(phase, &active, volume, muted, true, &on_event);
                }
                AudioCommand::SetMuted(m) => {
                    muted = m;
                    ring.muted.store(m, Ordering::Relaxed);
                    emit_snapshot(phase, &active, volume, muted, true, &on_event);
                }
                AudioCommand::SetEq(settings) => {
                    eq.update(settings);
                }
                AudioCommand::Pause => {
                    if phase == PlaybackPhase::Playing {
                        phase = PlaybackPhase::Paused;
                        draining_buffer = false;
                        if let Some(out) = &mut output {
                            out.pause();
                        }
                        spectrum.clear();
                        emit_snapshot(phase, &active, volume, muted, true, &on_event);
                    }
                }
                AudioCommand::Resume => {
                    if phase == PlaybackPhase::Paused && active.is_some() {
                        phase = PlaybackPhase::Playing;
                        draining_buffer = false;
                        if let Some(out) = &mut output {
                            out.play();
                        }
                        emit_snapshot(phase, &active, volume, muted, true, &on_event);
                    }
                }
                AudioCommand::Stop => {
                    active = None;
                    phase = PlaybackPhase::Stopped;
                    draining_buffer = false;
                    ring.clear();
                    eq.reset();
                    limiter.reset();
                    spectrum.clear();
                    if let Some(out) = &mut output {
                        out.pause();
                    }
                    emit_snapshot(phase, &active, volume, muted, true, &on_event);
                }
                AudioCommand::Seek(target_secs) => {
                    if let Some(track) = &mut active {
                        let clamped = target_secs.max(0.0);
                        let seek_to = SeekTo::Time {
                            time: Time::from(clamped),
                            track_id: Some(track.track_id),
                        };
                        match track.format.seek(SeekMode::Coarse, seek_to) {
                            Ok(_) => {
                                track.decoder.reset();
                                track.position_secs = clamped;
                                track.eof = false;
                                track.prefetch_notified = false;
                                draining_buffer = false;
                                ring.clear();
                                eq.reset();
                                limiter.reset();
                                emit_snapshot(phase, &active, volume, muted, true, &on_event);
                            }
                            Err(e) => warn!("Seek failed: {e}"),
                        }
                    }
                }
                AudioCommand::PlayUrl {
                    generation,
                    video_id,
                    url,
                    content_length,
                    user_agent,
                    start_secs,
                } => {
                    cancel_flag.store(false, Ordering::Relaxed);
                    ring.clear();
                    eq.reset();
                    limiter.reset();
                    spectrum.clear();
                    active = None;
                    phase = PlaybackPhase::Loading;
                    draining_buffer = false;
                    emit_snapshot(phase, &active, volume, muted, true, &on_event);

                    if output.is_none() {
                        match AudioOutput::open(ring.clone()) {
                            Ok(out) => {
                                eq.set_sample_rate(out.sample_rate);
                                limiter.set_sample_rate(out.sample_rate);
                                output = Some(out);
                            }
                            Err(e) => {
                                phase = PlaybackPhase::Stopped;
                                on_event(AudioEvent::Error {
                                    generation,
                                    message: format!("Audio device error: {e}"),
                                });
                                emit_snapshot(phase, &active, volume, muted, true, &on_event);
                                continue;
                            }
                        }
                    }
                    let out_rate = output.as_ref().map(|o| o.sample_rate).unwrap_or(48_000);
                    let forbidden = Arc::new(AtomicBool::new(false));
                    let open_started_at = Instant::now();
                    let range_requests = Arc::new(AtomicUsize::new(0));

                    match open_track(
                        http.clone(),
                        generation,
                        video_id.clone(),
                        url,
                        content_length,
                        user_agent,
                        start_secs,
                        out_rate,
                        cancel_flag.clone(),
                        forbidden.clone(),
                        open_started_at,
                        range_requests,
                    ) {
                        Ok(track) => {
                            active = Some(track);
                            phase = PlaybackPhase::Playing;
                            if let Some(out) = &mut output {
                                out.play();
                            }
                            emit_snapshot(phase, &active, volume, muted, true, &on_event);
                        }
                        Err(e) => {
                            if cancel_flag.load(Ordering::Relaxed) {
                                continue;
                            }
                            if forbidden.load(Ordering::Relaxed) {
                                debug!(
                                    video_id,
                                    elapsed_ms = open_started_at.elapsed().as_millis() as u64,
                                    "timing: open_track byte-0 403 -> StreamExpired"
                                );
                                phase = PlaybackPhase::Loading;
                                if let Some(out) = &mut output {
                                    out.pause();
                                }
                                on_event(AudioEvent::StreamExpired {
                                    generation,
                                    video_id,
                                    position_secs: start_secs.unwrap_or(0.0),
                                });
                                continue;
                            }
                            phase = PlaybackPhase::Stopped;
                            if let Some(out) = &mut output {
                                out.pause();
                            }
                            on_event(AudioEvent::Error {
                                generation,
                                message: format!("Playback failed: {e}"),
                            });
                            emit_snapshot(phase, &active, volume, muted, true, &on_event);
                        }
                    }
                }
            }
            continue;
        }

        // Decode loop when playing.
        let Some(track) = &mut active else {
            continue;
        };

        if track.eof {
            if ring.queued_frames() == 0 {
                let generation = track.generation;
                let vid = track.video_id.clone();
                active = None;
                phase = PlaybackPhase::Stopped;
                draining_buffer = false;
                spectrum.clear();
                if let Some(out) = &mut output {
                    out.pause();
                }
                emit_snapshot(phase, &active, volume, muted, true, &on_event);
                on_event(AudioEvent::TrackFinished {
                    generation,
                    video_id: vid,
                });
            } else {
                match cmd_rx.recv_timeout(Duration::from_millis(40)) {
                    Ok(c) => pending_cmd = Some(c),
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
            }
            continue;
        }

        let vis_on = visualizer_active.load(Ordering::Relaxed);
        let low_water = if vis_on {
            VIS_LOW_WATER_FRAMES
        } else {
            LOW_WATER_FRAMES
        };
        let queued = ring.queued_frames();
        if queued >= MAX_QUEUED_FRAMES {
            draining_buffer = true;
        } else if queued <= low_water {
            draining_buffer = false;
        }

        if draining_buffer {
            if last_report.elapsed() >= SNAPSHOT_INTERVAL {
                last_report = Instant::now();
                emit_snapshot(phase, &active, volume, muted, false, &on_event);
            }
            let wait_dur = if vis_on {
                Duration::from_millis(20)
            } else {
                Duration::from_millis(80)
            };
            match cmd_rx.recv_timeout(wait_dur) {
                Ok(c) => pending_cmd = Some(c),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
            continue;
        }

        match track.format.next_packet() {
            Ok(packet) => {
                if packet.track_id() != track.track_id {
                    continue;
                }
                match track.decoder.decode(&packet) {
                    Ok(decoded) => {
                        let frames = decoded.frames();
                        let cap = decoded.capacity() as u64;
                        let spec = *decoded.spec();
                        let needs_alloc = match sample_buf_spec {
                            Some((prev_cap, prev_spec)) => cap > prev_cap || spec != prev_spec,
                            None => true,
                        };
                        if needs_alloc {
                            sample_buf = Some(SampleBuffer::<f32>::new(cap, spec));
                            sample_buf_spec = Some((cap, spec));
                        }
                        let sbuf = sample_buf.as_mut().expect("sample buffer initialized");
                        sbuf.copy_interleaved_ref(decoded);
                        let raw = sbuf.samples();

                        if track.src_channels == 2 {
                            track.resampler.process_into(raw, &mut resample_buf);
                        } else {
                            to_stereo_into(raw, track.src_channels, &mut stereo_buf);
                            track.resampler.process_into(&stereo_buf, &mut resample_buf);
                        }

                        eq.process_stereo(&mut resample_buf);
                        // Skip FFT/metering completely when mini-player visualizer is not visible.
                        if visualizer_active.load(Ordering::Relaxed) {
                            spectrum.push_stereo(&resample_buf);
                        }
                        limiter.process_stereo(&mut resample_buf);
                        ring.push_stereo(&resample_buf);

                        if !track.first_packet_logged {
                            track.first_packet_logged = true;
                            debug!(
                                video_id = %track.video_id,
                                first_audio_ms = track.open_started_at.elapsed().as_millis() as u64,
                                range_reqs = track.range_requests.load(Ordering::Relaxed),
                                frames,
                                "timing: first decoded audio packet pushed to OutputRing"
                            );
                        }

                        track.position_secs += frames as f64 / f64::from(track.src_rate);

                        if !track.prefetch_notified {
                            let should_prefetch = match track.duration_secs {
                                Some(dur) if dur > 0.0 => (dur - track.position_secs) <= 25.0,
                                _ => track.position_secs >= 10.0,
                            };
                            if should_prefetch {
                                track.prefetch_notified = true;
                                let generation = track.generation;
                                emit_snapshot(phase, &active, volume, muted, false, &on_event);
                                on_event(AudioEvent::PrefetchHint { generation });
                            }
                        }

                        if last_report.elapsed() >= SNAPSHOT_INTERVAL {
                            last_report = Instant::now();
                            emit_snapshot(phase, &active, volume, muted, false, &on_event);
                        }
                    }
                    Err(SymphoniaError::DecodeError(_)) => continue,
                    Err(e) => {
                        warn!("Decode error: {e}");
                        track.eof = true;
                    }
                }
            }
            Err(SymphoniaError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
                track.eof = true;
            }
            Err(SymphoniaError::ResetRequired) => {
                track.decoder.reset();
            }
            Err(e) => {
                if cancel_flag.load(Ordering::Relaxed) {
                    continue;
                }
                if track.forbidden.load(Ordering::Relaxed) {
                    let generation = track.generation;
                    let vid = track.video_id.clone();
                    let pos = track.position_secs;
                    active = None;
                    phase = PlaybackPhase::Loading;
                    draining_buffer = false;
                    ring.clear();
                    if let Some(out) = &mut output {
                        out.pause();
                    }
                    on_event(AudioEvent::StreamExpired {
                        generation,
                        video_id: vid,
                        position_secs: pos,
                    });
                } else {
                    let generation = track.generation;
                    active = None;
                    phase = PlaybackPhase::Stopped;
                    draining_buffer = false;
                    ring.clear();
                    spectrum.clear();
                    if let Some(out) = &mut output {
                        out.pause();
                    }
                    on_event(AudioEvent::Error {
                        generation,
                        message: format!("Stream interrupted: {e}"),
                    });
                    emit_snapshot(phase, &active, volume, muted, true, &on_event);
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn open_track(
    http: Client,
    generation: u64,
    video_id: String,
    url: String,
    content_length: Option<u64>,
    user_agent: Option<String>,
    start_secs: Option<f64>,
    out_rate: u32,
    cancel: Arc<AtomicBool>,
    forbidden: Arc<AtomicBool>,
    open_started_at: Instant,
    range_requests: Arc<AtomicUsize>,
) -> Result<ActiveTrack> {
    // Keep `is_seekable() == false` only during symphonia's initial probe so IsoMp4Reader stops
    // right after reading ftyp+moov+sidx instead of scanning every mdat/moof atom to EOF.
    let seekable_enabled = Arc::new(AtomicBool::new(false));
    let http_start = Instant::now();
    let source = HttpRangeSource::open(
        http.clone(),
        url.clone(),
        content_length,
        user_agent.clone(),
        cancel.clone(),
        forbidden.clone(),
        range_requests.clone(),
        seekable_enabled.clone(),
    )?;
    let mut open_http_ms = http_start.elapsed().as_millis() as u64;
    let mss = MediaSourceStream::new(Box::new(source), Default::default());

    let mut hint = Hint::new();
    hint.with_extension("m4a");

    let format_opts = FormatOptions {
        enable_gapless: true,
        ..Default::default()
    };

    let probe_start = Instant::now();
    let probed = match symphonia::default::get_probe().format(
        &hint,
        mss,
        &format_opts,
        &MetadataOptions::default(),
    ) {
        Ok(probed) => probed,
        Err(first_err)
            if !cancel.load(Ordering::Relaxed) && !forbidden.load(Ordering::Relaxed) =>
        {
            warn!(
                video_id = %video_id,
                "Fast non-seekable probe failed ({first_err}); retrying with seekable probe"
            );
            seekable_enabled.store(true, Ordering::Release);
            let retry_http_start = Instant::now();
            let retry_source = HttpRangeSource::open(
                http,
                url,
                content_length,
                user_agent,
                cancel,
                forbidden.clone(),
                range_requests.clone(),
                seekable_enabled.clone(),
            )?;
            open_http_ms += retry_http_start.elapsed().as_millis() as u64;
            let retry_mss = MediaSourceStream::new(Box::new(retry_source), Default::default());
            symphonia::default::get_probe().format(
                &hint,
                retry_mss,
                &format_opts,
                &MetadataOptions::default(),
            )?
        }
        Err(err) => return Err(err.into()),
    };
    seekable_enabled.store(true, Ordering::Release);
    let probe_ms = probe_start.elapsed().as_millis() as u64;
    let probe_range_reqs = range_requests.load(Ordering::Relaxed);
    debug!(
        video_id = %video_id,
        open_http_ms,
        probe_ms,
        probe_range_reqs,
        open_track_ms = open_started_at.elapsed().as_millis() as u64,
        "timing: open_track ready"
    );

    let mut format = probed.format;
    let track = format
        .tracks()
        .iter()
        .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
        .ok_or_else(|| anyhow!("No decodable audio track in stream"))?;

    let track_id = track.id;
    let src_rate = track.codec_params.sample_rate.unwrap_or(44_100);
    let src_channels = track
        .codec_params
        .channels
        .map(|c| c.count())
        .unwrap_or(2);
    let duration_secs = track
        .codec_params
        .n_frames
        .map(|n| n as f64 / f64::from(src_rate));

    let decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())?;

    let mut position_secs = 0.0;
    if let Some(pos) = start_secs {
        if pos > 0.5
            && format
                .seek(
                    SeekMode::Coarse,
                    SeekTo::Time {
                        time: Time::from(pos),
                        track_id: Some(track_id),
                    },
                )
                .is_ok()
        {
            position_secs = pos;
        }
    }

    Ok(ActiveTrack {
        generation,
        video_id,
        format,
        decoder,
        track_id,
        src_rate,
        src_channels,
        duration_secs,
        position_secs,
        forbidden,
        resampler: LinearResampler::new(src_rate, out_rate),
        eof: false,
        prefetch_notified: false,
        open_started_at,
        range_requests,
        first_packet_logged: false,
    })
}

fn to_stereo_into(raw: &[f32], channels: usize, out: &mut Vec<f32>) {
    out.clear();
    if channels == 2 {
        out.extend_from_slice(raw);
        return;
    }
    if channels == 1 {
        out.reserve(raw.len() * 2);
        for &s in raw {
            out.push(s);
            out.push(s);
        }
        return;
    }
    let ch = channels.max(1);
    out.reserve((raw.len() / ch) * 2);
    for frame in raw.chunks_exact(ch) {
        out.push(frame[0]);
        out.push(frame[1]);
    }
}

/// Fast stereo linear resampler for mismatched track vs. WASAPI sample rates (e.g. 44.1kHz -> 48kHz).
// shortcut: linear interpolation instead of sinc; upgrade to rubato if audiophile aliasing matters.
struct LinearResampler {
    ratio: f64,
    phase: f64,
    prev: [f32; 2],
}

impl LinearResampler {
    fn new(in_rate: u32, out_rate: u32) -> Self {
        Self {
            ratio: f64::from(in_rate.max(1)) / f64::from(out_rate.max(1)),
            phase: 0.0,
            prev: [0.0; 2],
        }
    }

    fn process_into(&mut self, stereo: &[f32], out: &mut Vec<f32>) {
        out.clear();
        if (self.ratio - 1.0).abs() < 1e-6 || stereo.len() < 2 {
            out.extend_from_slice(stereo);
            return;
        }
        let in_frames = stereo.len() / 2;
        let est_out = ((in_frames as f64) / self.ratio).ceil() as usize + 4;
        out.reserve(est_out * 2);

        while (self.phase as usize) < in_frames {
            let idx = self.phase as usize;
            let frac = (self.phase - idx as f64) as f32;
            let (l0, r0) = if idx == 0 {
                (self.prev[0], self.prev[1])
            } else {
                (stereo[(idx - 1) * 2], stereo[(idx - 1) * 2 + 1])
            };
            let l1 = stereo[idx * 2];
            let r1 = stereo[idx * 2 + 1];
            out.push(l0 + (l1 - l0) * frac);
            out.push(r0 + (r1 - r0) * frac);
            self.phase += self.ratio;
        }
        self.phase -= in_frames as f64;
        self.prev = [stereo[stereo.len() - 2], stereo[stereo.len() - 1]];
    }
}
