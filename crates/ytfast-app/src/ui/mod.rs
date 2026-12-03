pub mod eq_panel;
pub mod mini_player;
pub mod sidebar;
pub mod theme;

use ytfast_core::{EqPreset, EqSettings, Track};

pub fn apply_theme(ctx: &egui::Context) {
    theme::init(ctx);
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ActiveView {
    Search,
    Liked,
    History,
    LocalPlaylist(i64),
}

#[derive(Clone, Debug)]
pub enum UiAction {
    SelectView(ActiveView),
    SubmitQuery(String),
    PlayFromList { tracks: Vec<Track>, index: usize },
    PlaySeedTrack(Track),
    StartRadio(Track),
    PlayNext(Track),
    Enqueue(Track),
    JumpToQueue(usize),
    RemoveFromQueue(usize),
    ClearQueue,
    ToggleLike(Track),
    CreatePlaylist(String),
    SaveImportedPlaylist,
    DeletePlaylist(i64),
    AddTrackToPlaylist { playlist_id: i64, track: Track },
    RemoveTrackFromPlaylist { playlist_id: i64, index: usize },
    TogglePlayPause,
    Stop,
    NextTrack,
    PreviousTrack,
    Seek(f64),
    SetVolume(f32),
    ToggleMute,
    CycleRepeat,
    ToggleAutoplay,
    ToggleCloseToTray,
    UpdateEq(EqSettings),
    ApplyEqPreset(EqPreset),
    SaveCustomEqPreset(String),
    ApplyCustomEqPreset(usize),
    DeleteCustomEqPreset(usize),
    CycleVisualizerMode,
    ToggleEqPanel,
    ToggleSidebar,
    ToggleQueue,
    ToggleMiniMode,
    ToggleMiniEq,
    ToggleMiniPl,
    ToggleShadeMode,
    ToggleAlwaysOnTop,
    UpdateYtDlp,
}
