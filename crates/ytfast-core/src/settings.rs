use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use directories::ProjectDirs;
use serde::{Deserialize, Serialize};

use crate::model::{CustomEqPreset, EqSettings, RepeatMode, VisualizerMode};

#[derive(Clone, Debug)]
pub struct AppDirs {
    pub data_dir: PathBuf,
}

impl AppDirs {
    pub fn resolve() -> Self {
        if let Ok(custom) = std::env::var("YTFAST_DATA_DIR") {
            if !custom.trim().is_empty() {
                return Self {
                    data_dir: PathBuf::from(custom),
                };
            }
        }
        // Portable mode: if `ytfast-data` exists next to the executable, store everything there.
        if let Ok(exe) = std::env::current_exe() {
            if let Some(parent) = exe.parent() {
                let portable = parent.join("ytfast-data");
                if portable.is_dir() {
                    return Self { data_dir: portable };
                }
            }
        }
        let data_dir = ProjectDirs::from("dev", "ytfast", "ytfast")
            .map(|d| d.data_local_dir().to_path_buf())
            .unwrap_or_else(|| PathBuf::from("ytfast-data"));
        Self { data_dir }
    }

    pub fn settings_path(&self) -> PathBuf {
        self.data_dir.join("settings.json")
    }

    pub fn library_db_path(&self) -> PathBuf {
        self.data_dir.join("library.db")
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub volume: f32,
    pub muted: bool,
    pub eq: EqSettings,
    pub custom_eq_presets: Vec<CustomEqPreset>,
    pub visualizer_mode: VisualizerMode,
    pub autoplay: bool,
    pub repeat: RepeatMode,
    pub close_to_tray: bool,
    pub always_on_top: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            volume: 0.8,
            muted: false,
            eq: EqSettings::default(),
            custom_eq_presets: Vec::new(),
            visualizer_mode: VisualizerMode::Spectrum,
            autoplay: true,
            repeat: RepeatMode::Off,
            close_to_tray: true,
            always_on_top: false,
        }
    }
}

impl Settings {
    pub fn load(path: &Path) -> Self {
        let Ok(bytes) = fs::read(path) else {
            return Self::default();
        };
        serde_json::from_slice(&bytes).unwrap_or_default()
    }

    /// Writes `settings.json` atomically via temp file + fsync + rename so crashes never corrupt it.
    pub fn save_atomic(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("create settings dir {}", parent.display()))?;
        }
        let json = serde_json::to_vec_pretty(self)?;
        let tmp = path.with_extension("json.tmp");
        {
            let mut file = File::create(&tmp)
                .with_context(|| format!("create temp settings {}", tmp.display()))?;
            file.write_all(&json)?;
            file.sync_all()?;
        }
        fs::rename(&tmp, path)
            .with_context(|| format!("replace settings file {}", path.display()))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip_atomic_save() {
        let dir = std::env::temp_dir().join(format!("ytfast-test-{}", std::process::id()));
        let path = dir.join("settings.json");
        let original = Settings {
            volume: 0.42,
            muted: true,
            close_to_tray: false,
            always_on_top: true,
            repeat: RepeatMode::All,
            ..Default::default()
        };
        original.save_atomic(&path).unwrap();
        let loaded = Settings::load(&path);
        assert_eq!(loaded, original);
        let _ = fs::remove_dir_all(&dir);
    }
}
