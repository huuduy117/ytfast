pub mod eq_panel;
pub mod mini_player;
pub mod sidebar;

use egui::{Color32, CornerRadius, Stroke, Visuals};
use ytfast_core::{EqPreset, EqSettings, Track};

pub const BG_BASE: Color32 = Color32::from_rgb(16, 17, 20);
pub const BG_SURFACE: Color32 = Color32::from_rgb(24, 26, 31);
pub const BG_ELEVATED: Color32 = Color32::from_rgb(33, 36, 43);
pub const ACCENT: Color32 = Color32::from_rgb(235, 77, 75);
pub const WINAMP_GREEN: Color32 = Color32::from_rgb(46, 224, 96);
pub const TEXT_MUTED: Color32 = Color32::from_rgb(152, 158, 171);

pub fn apply_theme(ctx: &egui::Context) {
    let mut visuals = Visuals::dark();
    visuals.panel_fill = BG_BASE;
    visuals.window_fill = BG_SURFACE;
    visuals.extreme_bg_color = Color32::from_rgb(12, 13, 16);
    visuals.selection.bg_fill = ACCENT.linear_multiply(0.35);
    visuals.selection.stroke = Stroke::new(1.0_f32, ACCENT);
    visuals.widgets.inactive.bg_fill = BG_ELEVATED;
    visuals.widgets.inactive.corner_radius = CornerRadius::same(6);
    visuals.widgets.hovered.bg_fill = Color32::from_rgb(44, 48, 58);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(6);
    visuals.widgets.active.bg_fill = ACCENT;
    visuals.widgets.active.corner_radius = CornerRadius::same(6);
    ctx.set_visuals(visuals);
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
    ToggleMiniMode,
    ToggleMiniEq,
    ToggleMiniPl,
    ToggleShadeMode,
    ToggleAlwaysOnTop,
    UpdateYtDlp,
}
