use std::ffi::c_void;
use std::sync::mpsc;
use std::time::Duration;

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use souvlaki::{MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, MediaPosition, PlatformConfig};
use tracing::warn;
use ytfast_core::{PlaybackPhase, PlaybackSnapshot, Track};

use crate::platform::{PlatformEvent, wake_ui};

pub struct MediaKeysHandle {
    controls: MediaControls,
    last_track_id: Option<String>,
    last_phase: PlaybackPhase,
}

impl MediaKeysHandle {
    pub fn init(
        cc: &eframe::CreationContext<'_>,
        tx: mpsc::Sender<PlatformEvent>,
        ctx: egui::Context,
        main_hwnd: Option<isize>,
    ) -> Option<Self> {
        let hwnd: Option<*mut c_void> = cc.window_handle().ok().and_then(|h| match h.as_raw() {
            #[cfg(target_os = "windows")]
            RawWindowHandle::Win32(win) => Some(win.hwnd.get() as *mut c_void),
            _ => None,
        });

        let config = PlatformConfig {
            dbus_name: "ytfast",
            display_name: "ytfast",
            hwnd,
        };

        let mut controls = match MediaControls::new(config) {
            Ok(c) => c,
            Err(e) => {
                warn!("OS media controls unavailable: {e:?}");
                return None;
            }
        };

        if let Err(e) = controls.attach(move |event: MediaControlEvent| {
            let mapped = match event {
                MediaControlEvent::Play => Some(PlatformEvent::Play),
                MediaControlEvent::Pause => Some(PlatformEvent::Pause),
                MediaControlEvent::Toggle => Some(PlatformEvent::TogglePlayPause),
                MediaControlEvent::Next => Some(PlatformEvent::NextTrack),
                MediaControlEvent::Previous => Some(PlatformEvent::PreviousTrack),
                MediaControlEvent::Stop => Some(PlatformEvent::Stop),
                MediaControlEvent::Raise => Some(PlatformEvent::ShowWindow),
                MediaControlEvent::Quit => Some(PlatformEvent::Quit),
                _ => None,
            };
            if let Some(ev) = mapped {
                let _ = tx.send(ev);
                wake_ui(&ctx, main_hwnd);
            }
        }) {
            warn!("Failed to attach OS media controls handler: {e:?}");
            return None;
        }

        Some(Self {
            controls,
            last_track_id: None,
            last_phase: PlaybackPhase::Stopped,
        })
    }

    pub fn sync(&mut self, track: Option<&Track>, snapshot: &PlaybackSnapshot) {
        let current_id = track.map(|t| t.id.as_str());
        if self.last_track_id.as_deref() != current_id {
            self.last_track_id = current_id.map(str::to_owned);
            if let Some(t) = track {
                let _ = self.controls.set_metadata(MediaMetadata {
                    title: Some(&t.title),
                    artist: Some(&t.channel),
                    album: Some("YouTube"),
                    cover_url: t.thumbnail_url.as_deref(),
                    duration: t.duration_secs.map(Duration::from_secs),
                });
            }
        }

        if self.last_phase != snapshot.phase {
            self.last_phase = snapshot.phase;
            let pos = Some(MediaPosition(Duration::from_secs_f64(
                snapshot.position_secs.max(0.0),
            )));
            let playback = match snapshot.phase {
                PlaybackPhase::Playing => MediaPlayback::Playing { progress: pos },
                PlaybackPhase::Paused => MediaPlayback::Paused { progress: pos },
                PlaybackPhase::Stopped | PlaybackPhase::Loading => MediaPlayback::Stopped,
            };
            let _ = self.controls.set_playback(playback);
        }
    }
}
