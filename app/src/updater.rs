//! App-Updates (Zustand). Prüfen und Installieren folgen mit dem neuen Installer (Phase N6).

#[derive(Default)]
pub struct Updater {
    pub checking: bool,
    pub error: Option<String>,
    /// Neuere Version, falls gefunden
    pub available: Option<String>,
}
