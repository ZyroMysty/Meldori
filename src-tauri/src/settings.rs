//! App-Einstellungen (`settings.json` im App-Datenordner). Plugin- und Katalog-Einstellungen
//! liegen in eigenen Dateien bei ihren Modulen.

use crate::editor::Editor;
use crate::playback::Playback;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Mutex;
use tauri::{AppHandle, Manager, State};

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

#[derive(Debug, Clone, Serialize, Deserialize)]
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
}

impl Default for AppSettings {
    fn default() -> Self {
        Self { preview_quality: PreviewQuality::Half, autosave_seconds: 30, check_updates: true, pro_mode: false, pro_hint_shown: false }
    }
}

pub struct Settings {
    file: Option<PathBuf>,
    pub current: Mutex<AppSettings>,
}

impl Settings {
    pub fn load(app: &AppHandle) -> Self {
        let file = app.path().app_data_dir().ok().map(|d| d.join("settings.json"));
        let current = file.as_ref().and_then(|f| std::fs::read(f).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        Self { file, current: Mutex::new(current) }
    }

    pub fn get(&self) -> AppSettings {
        self.current.lock().unwrap().clone()
    }
}

#[tauri::command]
pub fn settings_get(settings: State<'_, Settings>) -> AppSettings {
    settings.get()
}

#[tauri::command]
pub fn settings_set(value: AppSettings, app: AppHandle, settings: State<'_, Settings>) -> Result<(), String> {
    let old = settings.get();
    let mut value = value;
    value.autosave_seconds = value.autosave_seconds.clamp(0, 3600);
    *settings.current.lock().unwrap() = value.clone();
    if let Some(f) = &settings.file {
        if let Some(d) = f.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        std::fs::write(f, serde_json::to_vec_pretty(&value).unwrap()).map_err(|e| e.to_string())?;
    }
    if old.preview_quality != value.preview_quality {
        let pb = app.state::<Playback>();
        pb.set_quality(value.preview_quality);
        pb.reload(app.state::<Editor>().project());
    }
    Ok(())
}
