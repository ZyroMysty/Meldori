//! Plugins laden (mitgeliefert + Benutzerordner), abgesicherter Modus, Liste für die Oberfläche.
//!
//! Abgesicherter Modus: Beim Start wird `starting.lock` angelegt und gelöscht, sobald die
//! Oberfläche das erste Bild zeigt (`app_ready`). Liegt die Datei beim nächsten Start noch da,
//! ist die App beim letzten Mal abgestürzt → nur mitgelieferte Plugins laden.

use editor_media::timeline::SharedPlugins;
use editor_plugin_api::{Localized, ParamSpec, PluginKind};
use crate::editor::Editor;
use crate::playback::Playback;
use editor_plugins::pack::{self, PackInfo, Trust};
use editor_plugins::{LoadError, Origin, Registry};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};
use tauri::{AppHandle, Emitter, Manager, State};

pub struct Plugins {
    pub registry: SharedPlugins,
    pub safe_mode: bool,
    lock_file: Option<PathBuf>,
    builtin: PathBuf,
    user: Option<PathBuf>,
    settings_file: Option<PathBuf>,
    /// Entwickler-Ordner (wird beobachtet und bei Änderungen neu geladen)
    dev: Mutex<Option<PathBuf>>,
    /// Vom Katalog gesperrt: (ID, Versionen oder „*“, Grund) – wird bei jedem Laden angewendet
    pub blocked: Mutex<Vec<(String, Vec<String>, String)>>,
}

fn builtin_dir(app: &AppHandle) -> PathBuf {
    let bundled = app.path().resource_dir().map(|d| d.join("plugins-builtin")).ok();
    match bundled {
        Some(d) if d.is_dir() => d,
        // Entwicklung: direkt aus dem Quellbaum
        _ => PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../plugins-builtin"),
    }
}

/// Ordner für vom Benutzer installierte Plugins.
pub fn user_dir(app: &AppHandle) -> Option<PathBuf> {
    let d = app.path().app_data_dir().ok()?.join("plugins");
    std::fs::create_dir_all(&d).ok()?;
    Some(d)
}

#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Settings {
    dev_folder: Option<PathBuf>,
}

impl Plugins {
    pub fn load(app: &AppHandle) -> Self {
        let data = app.path().app_data_dir().ok();
        if let Some(d) = &data {
            let _ = std::fs::create_dir_all(d);
        }
        let lock_file = data.as_ref().map(|d| d.join("starting.lock"));
        let settings_file = data.as_ref().map(|d| d.join("plugin-settings.json"));
        let safe_mode = lock_file.as_ref().is_some_and(|f| f.exists());
        if let Some(f) = &lock_file {
            let _ = std::fs::write(f, b"1");
        }
        let settings: Settings = settings_file.as_ref().and_then(|f| std::fs::read(f).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let p = Self {
            registry: Arc::default(),
            safe_mode,
            lock_file,
            builtin: builtin_dir(app),
            user: user_dir(app),
            settings_file,
            dev: Mutex::new(settings.dev_folder),
            blocked: Mutex::new(vec![]),
        };
        p.reload();
        p
    }

    fn roots(&self) -> Vec<(PathBuf, Origin)> {
        let mut roots = vec![(self.builtin.clone(), Origin::Builtin)];
        // Abgesicherter Modus: nur Mitgeliefertes
        if !self.safe_mode {
            roots.extend(self.user.clone().map(|u| (u, Origin::User)));
            roots.extend(self.dev.lock().unwrap().clone().map(|d| (d, Origin::Dev)));
        }
        roots
    }

    /// Alle Plugins neu einlesen (nach Installieren/Entfernen/Änderungen im Entwickler-Ordner).
    pub fn reload(&self) {
        let mut registry = Registry::load(&self.roots());
        for (id, versions, reason) in self.blocked.lock().unwrap().iter() {
            let hit = registry.get(id).is_some_and(|p| p.origin != Origin::Builtin && versions.iter().any(|v| v == "*" || *v == p.manifest.version));
            if hit {
                registry.disable(id, &format!("Vom Katalog gesperrt: {reason}"));
            }
        }
        for e in registry.errors() {
            eprintln!("Plugin {:?} nicht geladen: {}", e.dir, e.message);
        }
        *self.registry.write().unwrap() = registry;
    }

    pub fn clear_lock(&self) {
        if let Some(f) = &self.lock_file {
            let _ = std::fs::remove_file(f);
        }
    }

    fn save_settings(&self) {
        let s = Settings { dev_folder: self.dev.lock().unwrap().clone() };
        if let Some(f) = &self.settings_file {
            let _ = std::fs::write(f, serde_json::to_vec_pretty(&s).unwrap());
        }
    }
}

/// Nach jeder Änderung an den Plugins: Vorschau neu zeichnen und Oberfläche informieren.
pub fn changed(app: &AppHandle) {
    let editor = app.state::<Editor>();
    app.state::<Playback>().update(editor.project());
    let _ = app.emit("plugins-changed", ());
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginInfo {
    id: String,
    version: String,
    kind: PluginKind,
    name: Localized,
    category: Option<String>,
    origin: Origin,
    trust: Trust,
    author: String,
    /// Modell-Plugins: Größe der Modelldatei und ob sie schon geladen ist
    model_size: Option<u64>,
    model_ready: bool,
    params: Vec<ParamSpec>,
    /// Standardwerte pro Parameter (für „Effekt hinzufügen“).
    defaults: BTreeMap<String, Vec<f64>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginList {
    plugins: Vec<PluginInfo>,
    errors: Vec<LoadError>,
    safe_mode: bool,
    dev_folder: Option<PathBuf>,
}

#[tauri::command]
pub fn plugins_list(plugins: State<'_, Plugins>) -> PluginList {
    let r = plugins.registry.read().unwrap();
    PluginList {
        plugins: r
            .list()
            .map(|p| PluginInfo {
                id: p.manifest.id.clone(),
                version: p.manifest.version.clone(),
                kind: p.manifest.kind,
                name: p.manifest.name.clone(),
                category: p.manifest.category.clone(),
                origin: p.origin,
                trust: p.trust.clone(),
                author: p.manifest.author.name.clone(),
                model_size: p.manifest.model.as_ref().map(|m| m.size),
                model_ready: p.model_ready(),
                params: p.manifest.params.clone(),
                defaults: p.manifest.params.iter().map(|s| (s.id.clone(), s.default_values())).collect(),
            })
            .collect(),
        errors: r.errors().to_vec(),
        safe_mode: plugins.safe_mode,
        dev_folder: plugins.dev.lock().unwrap().clone(),
    }
}

/// Installierte Schriftfamilien (einmal im Hintergrund ermittelt, dauert beim ersten Mal etwas).
static FONTS: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();

pub fn preload_fonts() {
    std::thread::spawn(|| {
        FONTS.get_or_init(|| editor_render::text::TextRenderer::new().families());
    });
}

#[tauri::command]
pub async fn fonts_list() -> Vec<String> {
    tauri::async_runtime::spawn_blocking(|| FONTS.get_or_init(|| editor_render::text::TextRenderer::new().families()).clone())
        .await
        .unwrap_or_default()
}

/// Die Oberfläche läuft: Start war erfolgreich, kein abgesicherter Modus beim nächsten Mal nötig.
#[tauri::command]
pub fn app_ready(plugins: State<'_, Plugins>) {
    plugins.clear_lock();
}

// ---------------------------------------------------------------- Installieren

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallPreview {
    #[serde(flatten)]
    info: PackInfo,
    /// Bereits installierte Version dieses Plugins (falls vorhanden)
    installed: Option<String>,
    installed_origin: Option<Origin>,
}

/// Paket prüfen und anzeigen, was installiert würde.
#[tauri::command]
pub async fn plugin_inspect(path: PathBuf, app: AppHandle) -> Result<InstallPreview, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let scratch = app.path().app_cache_dir().map_err(|e| e.to_string())?;
        std::fs::create_dir_all(&scratch).map_err(|e| e.to_string())?;
        let info = pack::inspect(&path, &scratch).map_err(|e| e.to_string())?;
        let plugins = app.state::<Plugins>();
        let r = plugins.registry.read().unwrap();
        let existing = r.get(&info.manifest.id);
        Ok(InstallPreview { installed: existing.map(|p| p.manifest.version.clone()), installed_origin: existing.map(|p| p.origin), info })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn plugin_install(path: PathBuf, app: AppHandle) -> Result<PackInfo, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let plugins = app.state::<Plugins>();
        let root = plugins.user.clone().ok_or("Kein Plugin-Ordner verfügbar")?;
        let info = pack::install(&path, &root).map_err(|e| e.to_string())?;
        plugins.reload();
        changed(&app);
        if info.manifest.kind == PluginKind::Model {
            crate::subtitles::start_model_download(&app, &info.manifest.id)?;
        }
        Ok(info)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn plugin_uninstall(id: String, app: AppHandle, plugins: State<'_, Plugins>) -> Result<(), String> {
    let root = plugins.user.clone().ok_or("Kein Plugin-Ordner verfügbar")?;
    pack::uninstall(&root, &id).map_err(|e| e.to_string())?;
    plugins.reload();
    changed(&app);
    Ok(())
}

// ---------------------------------------------------------------- Entwickler-Ordner

#[tauri::command]
pub fn dev_folder_set(path: Option<PathBuf>, app: AppHandle, plugins: State<'_, Plugins>) -> Result<(), String> {
    if let Some(p) = &path
        && !p.is_dir()
    {
        return Err("Ordner nicht gefunden".into());
    }
    *plugins.dev.lock().unwrap() = path;
    plugins.save_settings();
    plugins.reload();
    changed(&app);
    Ok(())
}

/// Fingerabdruck aller Dateien im Ordner (Pfad, Größe, Änderungszeit), um Änderungen zu bemerken.
fn snapshot(dir: &Path) -> Vec<(PathBuf, u64, Option<SystemTime>)> {
    let mut out = vec![];
    let mut stack = vec![(dir.to_path_buf(), 0)];
    while let Some((d, depth)) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&d) else { continue };
        for e in entries.flatten() {
            let Ok(meta) = e.metadata() else { continue };
            if meta.is_dir() {
                if depth < 3 && !e.file_name().to_string_lossy().starts_with('.') {
                    stack.push((e.path(), depth + 1));
                }
            } else if out.len() < 2000 {
                out.push((e.path(), meta.len(), meta.modified().ok()));
            }
        }
    }
    out.sort();
    out
}

/// Beobachtet den Entwickler-Ordner und lädt die Plugins bei Änderungen neu. Meldet außerdem,
/// wenn der Wächter (Vorschau, Ton, Export) ein Plugin abgeschaltet hat.
pub fn watch_dev_folder(app: AppHandle) {
    std::thread::spawn(move || {
        let mut last: Option<(PathBuf, Vec<_>)> = None;
        let mut errors = usize::MAX;
        loop {
            std::thread::sleep(Duration::from_millis(500));
            let plugins = app.state::<Plugins>();
            let n = plugins.registry.read().unwrap().errors().len();
            if errors != usize::MAX && n != errors {
                let _ = app.emit("plugins-changed", ());
            }
            errors = n;
            let Some(dir) = plugins.dev.lock().unwrap().clone() else {
                last = None;
                continue;
            };
            let snap = snapshot(&dir);
            let differs = last.as_ref().is_some_and(|(d, s)| *d == dir && *s != snap);
            let first = last.as_ref().is_none_or(|(d, _)| *d != dir);
            last = Some((dir, snap));
            if differs && !first {
                // Kurz warten, falls der Editor die Datei in mehreren Schritten schreibt
                std::thread::sleep(Duration::from_millis(150));
                plugins.reload();
                changed(&app);
            }
        }
    });
}

// ---------------------------------------------------------------- Dateien beim Start

/// `.meldpack`- und `.meld`-Dateien aus der Befehlszeile (Doppelklick im Explorer).
pub fn files_in_args(args: &[String]) -> Vec<PathBuf> {
    args.iter()
        .skip(1)
        .map(PathBuf::from)
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case(pack::EXTENSION) || e.eq_ignore_ascii_case("meld")))
        .collect()
}

#[derive(Default)]
pub struct PendingOpen(pub Mutex<Vec<PathBuf>>);

/// Beim Start übergebene Dateien abholen (die Oberfläche fragt einmal, wenn sie bereit ist).
#[tauri::command]
pub fn pending_files(pending: State<'_, PendingOpen>) -> Vec<PathBuf> {
    std::mem::take(&mut *pending.0.lock().unwrap())
}
