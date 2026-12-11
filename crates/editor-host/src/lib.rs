//! Meldori ohne Oberfläche: der ganze App-Zustand (Projekt, Wiedergabe, Plugins, Katalog,
//! Einstellungen, Hintergrundaufgaben) und alle Befehle. Fenster (Tauri bzw. nativ), MCP und
//! der fensterlose Betrieb nutzen dieselbe Schicht.
//!
//! Meldungen an die Oberfläche laufen über [`Events`]; ihre Namen und Daten entsprechen den
//! bisherigen Tauri-Ereignissen.

pub mod analysis;
pub mod audiotools;
pub mod catalog;
pub mod editor;
pub mod export;
pub mod overview;
pub mod playback;
pub mod links;
pub mod plugins;
pub mod remote;
pub mod reverse;
pub mod scopes;
pub mod settings;
pub mod subtitles;

use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

pub use editor::{Editor, ImportResult, ProjectView};
pub use editor_media::FfmpegInfo;

/// Version der App (Testbuilds können sie beim Bauen mit `MELDORI_BUILD_VERSION` setzen).
pub const APP_VERSION: &str = match option_env!("MELDORI_BUILD_VERSION") {
    Some(v) => v,
    None => env!("CARGO_PKG_VERSION"),
};

/// Ordner der App.
#[derive(Debug, Clone)]
pub struct Paths {
    /// Einstellungen, Plugins, Wiederherstellung (`%APPDATA%\<identifier>`)
    pub data: PathBuf,
    /// Zwischenspeicher (`%LOCALAPPDATA%\<identifier>`)
    pub cache: PathBuf,
    /// Mitgelieferte Plugins
    pub builtin_plugins: PathBuf,
}

impl Paths {
    /// Standard-Ordner unter Windows für einen App-Bezeichner (wie Tauri sie wählt).
    pub fn for_identifier(identifier: &str) -> Option<Self> {
        let data = PathBuf::from(std::env::var_os("APPDATA")?).join(identifier);
        let cache = PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join(identifier);
        Some(Self {
            data,
            cache,
            builtin_plugins: default_builtin_plugins(),
        })
    }
}

/// Mitgelieferte Plugins: neben dem Programm, sonst (Entwicklung) aus dem Quellbaum.
pub fn default_builtin_plugins() -> PathBuf {
    let bundled = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(|d| d.join("plugins-builtin")));
    match bundled {
        Some(d) if d.is_dir() => d,
        _ => PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../plugins-builtin"),
    }
}

/// Empfänger für Meldungen aus Hintergrundaufgaben (Fortschritt, fertig, geändert …).
pub trait Events: Send + Sync {
    fn emit(&self, name: &str, payload: serde_json::Value);
}

/// Für fensterlosen Betrieb und Tests: Meldungen verwerfen.
pub struct NoEvents;
impl Events for NoEvents {
    fn emit(&self, _: &str, _: serde_json::Value) {}
}

/// Der laufende App-Zustand. Immer als `Arc<Host>` benutzen (Hintergrundaufgaben halten ihn).
pub struct Host {
    pub paths: Paths,
    events: Box<dyn Events>,
    pub editor: Editor,
    pub playback: playback::Playback,
    pub plugins: plugins::Plugins,
    pub catalog: catalog::Catalog,
    pub settings: settings::Settings,
    pub exports: export::Exports,
    pub subtitles: subtitles::Subtitles,
    pub links: links::Links,
    /// Beim Start übergebene Dateien (Doppelklick auf `.meld`/`.meldpack`)
    pub pending_files: Mutex<Vec<PathBuf>>,
}

impl Host {
    /// App-Zustand aufbauen. Mit `audio = false` ohne Tonausgabe (fensterlos, Tests).
    pub fn new(paths: Paths, events: Box<dyn Events>, audio: bool) -> Arc<Self> {
        let _ = std::fs::create_dir_all(&paths.data);
        let _ = std::fs::create_dir_all(&paths.cache);
        // Katalog zuerst: setzt die vertrauten Schlüssel, bevor Plugins geprüft werden
        let catalog = catalog::Catalog::init(&paths);
        let plugins = plugins::Plugins::load(&paths);
        let settings = settings::Settings::load(&paths);
        editor_media::proxy::configure(paths.cache.join("proxies"));
        editor_media::proxy::set_enabled(settings.get().use_proxies);
        let playback = playback::Playback::new(plugins.registry.clone(), audio);
        playback.set_quality(settings.get().preview_quality);
        let host = Arc::new(Self {
            paths,
            events,
            editor: Editor::default(),
            playback,
            plugins,
            catalog,
            settings,
            exports: export::Exports::default(),
            subtitles: subtitles::Subtitles::default(),
            links: links::Links::default(),
            pending_files: Mutex::new(vec![]),
        });
        host.playback.reload(host.editor.project());
        host
    }

    /// Hintergrundaufgaben starten: Schriften, Entwickler-Ordner, Katalog, Autosave.
    pub fn start_background(self: &Arc<Self>) {
        plugins::preload_fonts();
        plugins::watch_dev_folder(self.clone());
        catalog::start(self.clone());
        editor::start_autosave(self.clone());
    }

    /// Normales Beenden: keine Wiederherstellung und kein abgesicherter Modus nötig.
    pub fn shutdown(&self) {
        editor::clear_autosave(self);
        self.plugins.clear_lock();
    }

    pub fn emit<T: Serialize>(&self, name: &str, payload: T) {
        self.events.emit(
            name,
            serde_json::to_value(payload).unwrap_or(serde_json::Value::Null),
        );
    }

    pub fn crash_log(&self) -> PathBuf {
        self.paths.data.join("crash.log")
    }
}

pub fn ffmpeg_info() -> Result<FfmpegInfo, String> {
    editor_media::ffmpeg_info().map_err(|e| e.to_string())
}

/// Schreibt Abstürze (Rust-Panics, auch in Hintergrund-Threads) mit Ablauf in `path`.
/// Die Datei bleibt klein: über 1 MB wird sie neu begonnen.
pub fn install_crash_log(path: &Path) {
    let path = path.to_path_buf();
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        use std::io::Write;
        if std::fs::metadata(&path).is_ok_and(|m| m.len() > 1024 * 1024) {
            let _ = std::fs::remove_file(&path);
        }
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
        {
            let secs = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let thread = std::thread::current().name().unwrap_or("?").to_string();
            let trace = std::backtrace::Backtrace::force_capture();
            let _ = writeln!(
                f,
                "--- Meldori {APP_VERSION} · Unix-Zeit {secs} · Thread „{thread}“\n{info}\n{trace}"
            );
        }
        default(info);
    }));
}
