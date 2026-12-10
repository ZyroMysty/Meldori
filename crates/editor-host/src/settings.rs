//! App-Einstellungen (`settings.json` im App-Datenordner). Plugin- und Katalog-Einstellungen
//! liegen in eigenen Dateien bei ihren Modulen.

use crate::{Host, Paths};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Mutex;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum PreviewQuality {
    Full,
    #[default]
    Half,
    Quarter,
}

impl PreviewQuality {
    /// Größte Vorschau-Fläche; das Bild wird ins Projektformat eingepasst.
    pub fn size(self) -> (u32, u32) {
        match self {
            Self::Full => (1920, 1080),
            Self::Half => (960, 540),
            Self::Quarter => (480, 270),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AppSettings {
    pub preview_quality: PreviewQuality,
    /// Sekunden zwischen automatischen Sicherungen (0 = aus)
    pub autosave_seconds: u64,
    /// Beim Start nach App-Updates suchen
    pub check_updates: bool,
    /// Profi-Modus: Keyframes, Zahlenfelder, Export-Details, Entwickler-Ordner …
    pub pro_mode: bool,
    /// Der einmalige Hinweis auf den Profi-Modus wurde gezeigt
    pub pro_hint_shown: bool,
    /// Steuerung durch KI-Assistenten (MCP) über eine lokale Verbindung erlauben
    pub mcp_enabled: bool,
    /// Sprache der Oberfläche („de“/„en“; leer = wie das System)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            preview_quality: PreviewQuality::Half,
            autosave_seconds: 30,
            check_updates: true,
            pro_mode: false,
            pro_hint_shown: false,
            mcp_enabled: false,
            language: None,
        }
    }
}

pub struct Settings {
    file: PathBuf,
    current: Mutex<AppSettings>,
}

impl Settings {
    pub fn load(paths: &Paths) -> Self {
        let file = paths.data.join("settings.json");
        let current = std::fs::read(&file)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        Self {
            file,
            current: Mutex::new(current),
        }
    }

    pub fn get(&self) -> AppSettings {
        self.current.lock().unwrap().clone()
    }
}

impl Host {
    pub fn settings_set(&self, value: AppSettings) -> Result<(), String> {
        let old = self.settings.get();
        let mut value = value;
        value.autosave_seconds = value.autosave_seconds.clamp(0, 3600);
        *self.settings.current.lock().unwrap() = value.clone();
        if let Some(d) = self.settings.file.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        std::fs::write(
            &self.settings.file,
            serde_json::to_vec_pretty(&value).unwrap(),
        )
        .map_err(|e| e.to_string())?;
        if old.preview_quality != value.preview_quality {
            self.playback.set_quality(value.preview_quality);
            self.rebuild_preview();
        }
        Ok(())
    }
}
