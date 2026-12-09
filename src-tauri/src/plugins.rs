//! Plugins laden (mitgeliefert + Benutzerordner), abgesicherter Modus, Liste für die Oberfläche.
//!
//! Abgesicherter Modus: Beim Start wird `starting.lock` angelegt und gelöscht, sobald die
//! Oberfläche das erste Bild zeigt (`app_ready`). Liegt die Datei beim nächsten Start noch da,
//! ist die App beim letzten Mal abgestürzt → nur mitgelieferte Plugins laden.

use editor_media::timeline::SharedPlugins;
use editor_plugin_api::{Localized, ParamSpec, PluginKind};
use editor_plugins::{LoadError, Origin, Registry};
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};
use tauri::{AppHandle, Manager, State};

pub struct Plugins {
    pub registry: SharedPlugins,
    pub safe_mode: bool,
    lock_file: Option<PathBuf>,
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

impl Plugins {
    pub fn load(app: &AppHandle) -> Self {
        let lock_file = app.path().app_data_dir().ok().map(|d| {
            let _ = std::fs::create_dir_all(&d);
            d.join("starting.lock")
        });
        let safe_mode = lock_file.as_ref().is_some_and(|f| f.exists());
        if let Some(f) = &lock_file {
            let _ = std::fs::write(f, b"1");
        }
        let mut roots = vec![(builtin_dir(app), Origin::Builtin)];
        if !safe_mode && let Some(u) = user_dir(app) {
            roots.push((u, Origin::User));
        }
        let registry = Registry::load(&roots);
        for e in registry.errors() {
            eprintln!("Plugin {:?} nicht geladen: {}", e.dir, e.message);
        }
        Self { registry: Arc::new(RwLock::new(registry)), safe_mode, lock_file }
    }

    pub fn clear_lock(&self) {
        if let Some(f) = &self.lock_file {
            let _ = std::fs::remove_file(f);
        }
    }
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
                params: p.manifest.params.clone(),
                defaults: p.manifest.params.iter().map(|s| (s.id.clone(), s.default_values())).collect(),
            })
            .collect(),
        errors: r.errors().to_vec(),
        safe_mode: plugins.safe_mode,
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
