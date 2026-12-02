use serde::{Deserialize, Serialize};

/// Winamp 10-band center frequencies (Hz).
pub const EQ_BANDS_HZ: [f32; 10] = [
    60.0, 170.0, 310.0, 600.0, 1000.0, 3000.0, 6000.0, 12000.0, 14000.0, 16000.0,
];

pub const EQ_RANGE_DB: f32 = 12.0;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Track {
    pub id: String,
    pub title: String,
    pub channel: String,
    pub duration_secs: Option<u64>,
    pub thumbnail_url: Option<String>,
}

impl Track {
    pub fn watch_url(&self) -> String {
        format!("https://www.youtube.com/watch?v={}", self.id)
    }

    pub fn display_duration(&self) -> String {
        match self.duration_secs {
            Some(secs) => format_time(secs),
            None => "--:--".to_owned(),
        }
    }
}

pub fn format_time(total_secs: u64) -> String {
    let hours = total_secs / 3600;
    let mins = (total_secs % 3600) / 60;
    let secs = total_secs % 60;
    if hours > 0 {
        format!("{hours}:{mins:02}:{secs:02}")
    } else {
        format!("{mins}:{secs:02}")
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum RepeatMode {
    #[default]
    Off,
    All,
    One,
}

impl RepeatMode {
    pub fn cycle(self) -> Self {
        match self {
            Self::Off => Self::All,
            Self::All => Self::One,
            Self::One => Self::Off,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::All => "All",
            Self::One => "One",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PlaybackPhase {
    #[default]
    Stopped,
    Loading,
    Playing,
    Paused,
}

#[derive(Clone, Debug, Default)]
pub struct PlaybackSnapshot {
    pub phase: PlaybackPhase,
    pub position_secs: f64,
    pub duration_secs: Option<f64>,
    pub volume: f32,
    pub muted: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EqSettings {
    pub enabled: bool,
    pub preamp_db: f32,
    pub bands_db: [f32; 10],
    /// Stereo balance: -1.0 = full left, 0.0 = center, 1.0 = full right.
    pub balance: f32,
    /// Downmix stereo to mono (useful when gaming with one earbud).
    pub mono: bool,
}

impl Default for EqSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            preamp_db: 0.0,
            bands_db: [0.0; 10],
            balance: 0.0,
            mono: false,
        }
    }
}

impl EqSettings {
    pub fn clamped(mut self) -> Self {
        self.preamp_db = self.preamp_db.clamp(-EQ_RANGE_DB, EQ_RANGE_DB);
        for band in &mut self.bands_db {
            *band = band.clamp(-EQ_RANGE_DB, EQ_RANGE_DB);
        }
        self.balance = self.balance.clamp(-1.0, 1.0);
        self
    }

    pub fn apply_preset(&mut self, preset: EqPreset) {
        let (preamp, bands) = preset.gains();
        self.preamp_db = preamp;
        self.bands_db = bands;
        self.enabled = preset != EqPreset::Flat;
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CustomEqPreset {
    pub name: String,
    pub eq: EqSettings,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum VisualizerMode {
    #[default]
    Spectrum,
    Oscilloscope,
    Off,
}

impl VisualizerMode {
    pub fn cycle(self) -> Self {
        match self {
            Self::Spectrum => Self::Oscilloscope,
            Self::Oscilloscope => Self::Off,
            Self::Off => Self::Spectrum,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Spectrum => "SPEC",
            Self::Oscilloscope => "OSC",
            Self::Off => "OFF",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EqPreset {
    Flat,
    GamingClear,
    BassBoost,
    LoFi,
    Rock,
    Electronic,
}

impl EqPreset {
    pub const ALL: [Self; 6] = [
        Self::Flat,
        Self::GamingClear,
        Self::BassBoost,
        Self::LoFi,
        Self::Rock,
        Self::Electronic,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Flat => "Flat",
            Self::GamingClear => "Gaming (Clear)",
            Self::BassBoost => "Bass Boost",
            Self::LoFi => "Lo-Fi Warm",
            Self::Rock => "Rock",
            Self::Electronic => "Electronic",
        }
    }

    pub fn gains(self) -> (f32, [f32; 10]) {
        match self {
            Self::Flat => (0.0, [0.0; 10]),
            // Gentle bass cut so game footsteps/comms stay audible while music stays crisp.
            Self::GamingClear => (0.0, [-3.0, -2.0, -1.0, 0.0, 1.0, 2.0, 2.0, 1.5, 1.0, 0.5]),
            Self::BassBoost => (-2.0, [6.0, 5.0, 3.5, 1.5, 0.0, 0.0, 0.5, 1.0, 1.5, 1.5]),
            Self::LoFi => (0.0, [2.5, 2.0, 1.0, 0.5, 0.0, -1.5, -2.5, -3.5, -4.5, -5.0]),
            Self::Rock => (-1.0, [4.0, 2.5, 1.0, -1.0, -0.5, 1.5, 3.0, 4.0, 4.0, 3.5]),
            Self::Electronic => (-1.5, [5.0, 4.0, 1.5, 0.0, -1.0, 1.5, 2.5, 4.0, 4.5, 4.0]),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_mm_ss_and_hh_mm_ss() {
        assert_eq!(format_time(0), "0:00");
        assert_eq!(format_time(65), "1:05");
        assert_eq!(format_time(3661), "1:01:01");
    }

    #[test]
    fn eq_clamps_out_of_range_values() {
        let mut eq = EqSettings {
            enabled: true,
            preamp_db: 50.0,
            bands_db: [-30.0, 25.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            balance: 3.5,
            mono: true,
        };
        eq = eq.clamped();
        assert_eq!(eq.preamp_db, EQ_RANGE_DB);
        assert_eq!(eq.bands_db[0], -EQ_RANGE_DB);
        assert_eq!(eq.bands_db[1], EQ_RANGE_DB);
        assert_eq!(eq.balance, 1.0);
        assert!(eq.mono);
    }
}
