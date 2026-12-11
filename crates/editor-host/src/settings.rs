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
    /// Vorschau nutzt vorhandene Proxy-Dateien (Export immer das Original)
    pub use_proxies: bool,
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
            use_proxies: true,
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
        if old.use_proxies != value.use_proxies {
            editor_media::proxy::set_enabled(value.use_proxies);
            self.rebuild_preview();
        }
        if old.preview_quality != value.preview_quality {
            self.playback.set_quality(value.preview_quality);
            self.rebuild_preview();
        }
        Ok(())
    }
}

// ------------------------------------------------------------------ Proxys

impl Host {
    /// Proxy-Dateien für Videos erzeugen (blockiert). `None` = alle Videos des Projekts.
    /// Ergebnis: Zahl der neu erstellten Proxys. Danach nutzt die Vorschau sie.
    pub fn create_proxies(&self, media_ids: Option<Vec<String>>, mut progress: impl FnMut(usize, usize, f64)) -> Result<usize, String> {
        let p = self.editor.project();
        let jobs: Vec<_> = p
            .media
            .iter()
            .filter(|m| media_ids.as_ref().is_none_or(|ids| ids.contains(&m.id)))
            .filter(|m| !m.missing && m.info.video.as_ref().is_some_and(|v| !v.still))
            .filter(|m| editor_media::proxy::existing(&m.path).is_none())
            .cloned()
            .collect();
        let total = jobs.len();
        let cancel = std::sync::atomic::AtomicBool::new(false);
        for (i, m) in jobs.iter().enumerate() {
            let dest = editor_media::proxy::path_for(&m.path).ok_or("Kein Proxy-Ordner")?;
            let v = m.info.video.as_ref().unwrap();
            editor_export::proxy::make_proxy(&m.path, &dest, v.frame_rate, m.info.duration, &cancel, |pr| progress(i, total, pr.done as f64 / pr.total.max(1) as f64))
                .map_err(|e| format!("{}: {e}", m.path.display()))?;
        }
        if total > 0 {
            self.rebuild_preview();
        }
        Ok(total)
    }

    /// Wie viele Videos des Projekts schon einen Proxy haben (fertig, gesamt).
    pub fn proxy_status(&self) -> (usize, usize) {
        let p = self.editor.project();
        let videos: Vec<_> = p.media.iter().filter(|m| !m.missing && m.info.video.as_ref().is_some_and(|v| !v.still)).collect();
        (videos.iter().filter(|m| editor_media::proxy::existing(&m.path).is_some()).count(), videos.len())
    }
}
