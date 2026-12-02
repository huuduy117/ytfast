pub mod hotkeys;
pub mod media_keys;
pub mod tray;

use std::sync::mpsc;

use ytfast_core::{PlaybackSnapshot, Track};

#[derive(Clone, Debug)]
pub enum PlatformEvent {
    ShowWindow,
    TogglePlayPause,
    Play,
    Pause,
    Stop,
    NextTrack,
    PreviousTrack,
    VolumeDelta(f32),
    ToggleMiniMode,
    Quit,
}

/// Holds OS-level handles (System Tray, SMTC Media Controls, Global Hotkeys) alive for the app.
pub struct PlatformHost {
    _tray: Option<tray::TrayHandle>,
    media: Option<media_keys::MediaKeysHandle>,
    _hotkeys: Option<hotkeys::HotkeysHandle>,
    rx: mpsc::Receiver<PlatformEvent>,
}

impl PlatformHost {
    pub fn init(cc: &eframe::CreationContext<'_>) -> Self {
        let (tx, rx) = mpsc::channel();
        let ctx = cc.egui_ctx.clone();

        let tray = tray::TrayHandle::init(tx.clone(), ctx.clone());
        let media = media_keys::MediaKeysHandle::init(cc, tx.clone(), ctx.clone());
        let hotkeys = hotkeys::HotkeysHandle::init(tx, ctx);

        Self {
            _tray: tray,
            media,
            _hotkeys: hotkeys,
            rx,
        }
    }

    pub fn poll_events(&self) -> Vec<PlatformEvent> {
        let mut out = Vec::new();
        while let Ok(ev) = self.rx.try_recv() {
            out.push(ev);
        }
        out
    }

    pub fn sync_media(&mut self, track: Option<&Track>, snapshot: &PlaybackSnapshot) {
        if let Some(media) = &mut self.media {
            media.sync(track, snapshot);
        }
    }
}
