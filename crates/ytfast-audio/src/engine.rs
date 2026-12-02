use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use reqwest::blocking::Client;
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{CODEC_TYPE_NULL, DecoderOptions};
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::{FormatOptions, SeekMode, SeekTo};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;
use symphonia::core::units::Time;
use tracing::{error, info, warn};
use ytfast_core::{EqSettings, PlaybackPhase, PlaybackSnapshot};

use crate::eq::EqProcessor;
use crate::limiter::LookaheadLimiter;
use crate::stream::HttpRangeSource;
use crate::vis::SpectrumTap;

/// Keep ~0.5 seconds of stereo float PCM queued between decoder and audio callback (~192 KiB).
const MAX_QUEUED_FRAMES: usize = 24_000;
/// Default output buffer length (100 ms) so gaming CPU spikes never cause crackles.
const TARGET_BUFFER_MS: u32 = 100;

#[derive(Debug)]
pub enum AudioCommand {
    PlayUrl {
        generation: u64,
        video_id: String,
        url: String,
        content_length: Option<u64>,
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
    TrackFinished { generation: u64, video_id: String },
    StreamExpired { generation: u64, video_id: String, position_secs: f64 },
    Error { generation: u64, message: String },
}

struct OutputRing {
    samples: Mutex<VecDeque<f32>>,
    target_volume: AtomicU32,
    muted: AtomicBool,
    played_frames: AtomicU64,
}

impl OutputRing {
    fn new(volume: f32) -> Arc<Self> {
        Arc::new(Self {
            samples: Mutex::new(VecDeque::with_capacity(MAX_QUEUED_FRAMES * 2)),
            target_volume: AtomicU32::new(volume.clamp(0.0, 1.0).to_bits()),
            muted: AtomicBool::new(false),
            played_frames: AtomicU64::new(0),
        })
    }

    fn clear(&self) {
        if let Ok(mut q) = self.samples.lock() {
            q.clear();
        }
    }

    fn queued_frames(&self) -> usize {
        self.samples.lock().map(|q| q.len() / 2).unwrap_or(0)
    }

    fn push_stereo(&self, data: &[f32]) {
        if let Ok(mut q) = self.samples.lock() {
            q.extend(data.iter().copied());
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
}

impl AudioEngine {
    pub fn spawn(on_event: impl Fn(AudioEvent) + Send + 'static) -> Self {
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let cancel_flag = Arc::new(AtomicBool::new(false));
        let spectrum = SpectrumTap::new();

        let thread_cancel = cancel_flag.clone();
        let thread_spectrum = spectrum.clone();
        thread::Builder::new()
            .name("ytfast-audio".into())
            .spawn(move || run_audio_thread(cmd_rx, thread_cancel, thread_spectrum, on_event))
            .expect("spawn audio thread");

        Self {
            cmd_tx,
            cancel_flag,
            spectrum,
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
}

fn run_audio_thread(
    cmd_rx: mpsc::Receiver<AudioCommand>,
    cancel_flag: Arc<AtomicBool>,
    spectrum: Arc<SpectrumTap>,
    on_event: impl Fn(AudioEvent) + Send + 'static,
) {
    let http = Client::builder()
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36")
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

    let emit_snapshot = |phase: PlaybackPhase,
                         active: &Option<ActiveTrack>,
                         volume: f32,
                         muted: bool,
                         on_event: &dyn Fn(AudioEvent)| {
        let (position_secs, duration_secs) = active
            .as_ref()
            .map(|a| (a.position_secs, a.duration_secs))
            .unwrap_or((0.0, None));
        on_event(AudioEvent::Snapshot(PlaybackSnapshot {
            phase,
            position_secs,
            duration_secs,
            volume,
            muted,
        }));
    };

    loop {
        // When idle or paused, block cleanly on cmd_rx -> 0% CPU.
        let cmd = if phase == PlaybackPhase::Playing && active.is_some() {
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
                    emit_snapshot(phase, &active, volume, muted, &on_event);
                }
                AudioCommand::SetMuted(m) => {
                    muted = m;
                    ring.muted.store(m, Ordering::Relaxed);
                    emit_snapshot(phase, &active, volume, muted, &on_event);
                }
                AudioCommand::SetEq(settings) => {
                    eq.update(settings);
                }
                AudioCommand::Pause => {
                    if phase == PlaybackPhase::Playing {
                        phase = PlaybackPhase::Paused;
                        if let Some(out) = &mut output {
                            out.pause();
                        }
                        spectrum.clear();
                        emit_snapshot(phase, &active, volume, muted, &on_event);
                    }
                }
                AudioCommand::Resume => {
                    if phase == PlaybackPhase::Paused && active.is_some() {
                        phase = PlaybackPhase::Playing;
                        if let Some(out) = &mut output {
                            out.play();
                        }
                        emit_snapshot(phase, &active, volume, muted, &on_event);
                    }
                }
                AudioCommand::Stop => {
                    active = None;
                    phase = PlaybackPhase::Stopped;
                    ring.clear();
                    eq.reset();
                    limiter.reset();
                    spectrum.clear();
                    if let Some(out) = &mut output {
                        out.pause();
                    }
                    emit_snapshot(phase, &active, volume, muted, &on_event);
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
                                ring.clear();
                                eq.reset();
                                limiter.reset();
                                emit_snapshot(phase, &active, volume, muted, &on_event);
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
                    start_secs,
                } => {
                    cancel_flag.store(false, Ordering::Relaxed);
                    ring.clear();
                    eq.reset();
                    limiter.reset();
                    spectrum.clear();
                    active = None;
                    phase = PlaybackPhase::Loading;
                    emit_snapshot(phase, &active, volume, muted, &on_event);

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
                                emit_snapshot(phase, &active, volume, muted, &on_event);
                                continue;
                            }
                        }
                    }
                    let out_rate = output.as_ref().map(|o| o.sample_rate).unwrap_or(48_000);

                    match open_track(
                        http.clone(),
                        generation,
                        video_id.clone(),
                        url,
                        content_length,
                        start_secs,
                        out_rate,
                        cancel_flag.clone(),
                    ) {
                        Ok(track) => {
                            active = Some(track);
                            phase = PlaybackPhase::Playing;
                            if let Some(out) = &mut output {
                                out.play();
                            }
                            emit_snapshot(phase, &active, volume, muted, &on_event);
                        }
                        Err(e) => {
                            if cancel_flag.load(Ordering::Relaxed) {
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
                            emit_snapshot(phase, &active, volume, muted, &on_event);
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
                spectrum.clear();
                if let Some(out) = &mut output {
                    out.pause();
                }
                emit_snapshot(phase, &active, volume, muted, &on_event);
                on_event(AudioEvent::TrackFinished {
                    generation,
                    video_id: vid,
                });
            } else {
                thread::sleep(Duration::from_millis(20));
            }
            continue;
        }

        if ring.queued_frames() >= MAX_QUEUED_FRAMES {
            if last_report.elapsed() >= Duration::from_millis(200) {
                last_report = Instant::now();
                emit_snapshot(phase, &active, volume, muted, &on_event);
            }
            thread::sleep(Duration::from_millis(12));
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
                        let mut sample_buf =
                            SampleBuffer::<f32>::new(decoded.capacity() as u64, *decoded.spec());
                        sample_buf.copy_interleaved_ref(decoded);
                        let raw = sample_buf.samples();
                        let mut stereo = to_stereo(raw, track.src_channels);
                        let mut resampled = track.resampler.process(&stereo);
                        stereo.clear();
                        eq.process_stereo(&mut resampled);
                        // Tap spectrum & oscilloscope post-EQ and pre-volume (0% volume still animates).
                        spectrum.push_stereo(&resampled);
                        limiter.process_stereo(&mut resampled);
                        ring.push_stereo(&resampled);

                        track.position_secs += frames as f64 / f64::from(track.src_rate);
                        if last_report.elapsed() >= Duration::from_millis(200) {
                            last_report = Instant::now();
                            emit_snapshot(phase, &active, volume, muted, &on_event);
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
                    ring.clear();
                    spectrum.clear();
                    if let Some(out) = &mut output {
                        out.pause();
                    }
                    on_event(AudioEvent::Error {
                        generation,
                        message: format!("Stream interrupted: {e}"),
                    });
                    emit_snapshot(phase, &active, volume, muted, &on_event);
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
    start_secs: Option<f64>,
    out_rate: u32,
    cancel: Arc<AtomicBool>,
) -> Result<ActiveTrack> {
    let forbidden = Arc::new(AtomicBool::new(false));
    let source = HttpRangeSource::open(http, url, content_length, cancel, forbidden.clone())?;
    let mss = MediaSourceStream::new(Box::new(source), Default::default());

    let mut hint = Hint::new();
    hint.with_extension("m4a");

    let probed = symphonia::default::get_probe().format(
        &hint,
        mss,
        &FormatOptions {
            enable_gapless: true,
            ..Default::default()
        },
        &MetadataOptions::default(),
    )?;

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
    })
}

fn to_stereo(raw: &[f32], channels: usize) -> Vec<f32> {
    if channels == 2 {
        return raw.to_vec();
    }
    if channels == 1 {
        let mut out = Vec::with_capacity(raw.len() * 2);
        for &s in raw {
            out.push(s);
            out.push(s);
        }
        return out;
    }
    let ch = channels.max(1);
    let mut out = Vec::with_capacity((raw.len() / ch) * 2);
    for frame in raw.chunks_exact(ch) {
        out.push(frame[0]);
        out.push(frame[1]);
    }
    out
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

    fn process(&mut self, stereo: &[f32]) -> Vec<f32> {
        if (self.ratio - 1.0).abs() < 1e-6 || stereo.len() < 2 {
            return stereo.to_vec();
        }
        let in_frames = stereo.len() / 2;
        let est_out = ((in_frames as f64) / self.ratio).ceil() as usize + 4;
        let mut out = Vec::with_capacity(est_out * 2);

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
        out
    }
}
