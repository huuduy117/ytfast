pub mod autoplay;
pub mod db;
pub mod link;
pub mod model;
pub mod queue;
pub mod settings;

pub use autoplay::{
    AutoplayFilterConfig, MAX_AUTOPLAY_DURATION_SECS, MAX_CONSECUTIVE_SAME_CHANNEL,
    MIN_AUTOPLAY_DURATION_SECS, filter_radio_candidates, normalize_channel,
};
pub use db::{CachedStreamRow, LibraryDb, LibrarySnapshot, PlaylistSummary};
pub use link::{YouTubeLink, parse_youtube_link};
pub use model::{
    CustomEqPreset, EQ_BANDS_HZ, EQ_RANGE_DB, EqPreset, EqSettings, PlaybackPhase,
    PlaybackSnapshot, RepeatMode, Track, VisualizerMode,
};
pub use queue::PlayQueue;
pub use settings::{AppDirs, Settings};
