//! Plugin-Katalog in der App: Index laden (mit Zwischenspeicher für offline), Installieren und
//! Aktualisieren, Sperrliste anwenden, regelmäßig im Hintergrund prüfen.

use crate::plugins::{Plugins, changed, user_dir};
use editor_catalog::{self as cat, Entry, Index};
use editor_plugins::Origin;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, State};

const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
const CHECK_EVERY: Duration = Duration::from_secs(24 * 60 * 60);

#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Settings {
    /// Ordner oder Web-Adresse des Katalogs
    location: Option<String>,
    #[serde(default)]
    auto_update: bool,
}

#[derive(Default)]
pub struct Catalog {
    settings: Mutex<Settings>,
    index: Mutex<Option<Index>>,
    error: Mutex<Option<String>>,
    last_check: Mutex<Option<Instant>>,
    keys: Vec<String>,
}

fn data_dir(app: &AppHandle) -> Option<PathBuf> {
    app.path().app_data_dir().ok()
}

fn settings_file(app: &AppHandle) -> Option<PathBuf> {
    data_dir(app).map(|d| d.join("catalog-settings.json"))
}

fn cache_dir(app: &AppHandle) -> Option<PathBuf> {
    data_dir(app).map(|d| d.join("catalog-cache"))
}

impl Catalog {
    /// Vor dem Laden der Plugins aufrufen: setzt die vertrauten Schlüssel (für die Vertrauensstufe)
    /// und wendet die zuletzt bekannte Sperrliste an, auch ohne Internet.
    pub fn init(app: &AppHandle) -> Self {
        let keys = cat::builtin_keys();
        editor_plugins::pack::set_catalog_keys(keys.clone());
        let settings: Settings = settings_file(app).and_then(|f| std::fs::read(f).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let cached = cache_dir(app).and_then(|d| {
            let raw = std::fs::read(d.join(cat::INDEX)).ok()?;
            let sig = std::fs::read(d.join(cat::INDEX_SIG)).ok()?;
            cat::parse_signed(&raw, &sig, &keys).ok()
        });
        Self { settings: Mutex::new(settings), index: Mutex::new(cached), keys, ..Default::default() }
    }

    fn location(&self) -> Option<String> {
        self.settings.lock().unwrap().location.clone().filter(|l| !l.trim().is_empty())
    }

    fn save(&self, app: &AppHandle) {
        if let Some(f) = settings_file(app) {
            let _ = std::fs::write(f, serde_json::to_vec_pretty(&*self.settings.lock().unwrap()).unwrap());
        }
    }
}

/// Sperrliste aus dem Index an den Plugin-Lader geben und neu laden, falls sie etwas trifft.
fn apply_revoked(app: &AppHandle) {
    let catalog = app.state::<Catalog>();
    let plugins = app.state::<Plugins>();
    let list: Vec<_> = catalog.index.lock().unwrap().as_ref().map(|i| i.revoked.iter().map(|r| (r.id.clone(), r.versions.clone(), r.reason.clone())).collect()).unwrap_or_default();
    let before = plugins.blocked.lock().unwrap().clone();
    *plugins.blocked.lock().unwrap() = list.clone();
    let hits = {
        let r = plugins.registry.read().unwrap();
        list.iter().any(|(id, vs, _)| r.get(id).is_some_and(|p| p.origin != Origin::Builtin && vs.iter().any(|v| v == "*" || *v == p.manifest.version)))
    };
    if hits || before != list {
        plugins.reload();
        changed(app);
    }
}

/// Index neu laden. Bei Erfolg wird er für unterwegs zwischengespeichert.
fn refresh(app: &AppHandle) -> Result<(), String> {
    let catalog = app.state::<Catalog>();
    *catalog.last_check.lock().unwrap() = Some(Instant::now());
    let Some(loc) = catalog.location() else {
        *catalog.error.lock().unwrap() = None;
        return Ok(());
    };
    match cat::load(&loc, &catalog.keys) {
        Ok(loaded) => {
            if let Some(d) = cache_dir(app) {
                let _ = std::fs::create_dir_all(&d);
                let _ = std::fs::write(d.join(cat::INDEX), &loaded.raw);
                let _ = std::fs::write(d.join(cat::INDEX_SIG), &loaded.sig);
            }
            *catalog.index.lock().unwrap() = Some(loaded.index);
            *catalog.error.lock().unwrap() = None;
            apply_revoked(app);
            if catalog.settings.lock().unwrap().auto_update {
                for id in updates(app) {
                    if let Err(e) = install(app, &id) {
                        eprintln!("Automatisches Update von {id} fehlgeschlagen: {e}");
                    }
                }
            }
            let _ = app.emit("catalog-changed", ());
            Ok(())
        }
        Err(e) => {
            let msg = e.to_string();
            *catalog.error.lock().unwrap() = Some(msg.clone());
            let _ = app.emit("catalog-changed", ());
            Err(msg)
        }
    }
}

/// Installierte Plugins (aus dem Katalog oder manuell), für die es eine neuere Version gibt.
fn updates(app: &AppHandle) -> Vec<String> {
    let catalog = app.state::<Catalog>();
    let plugins = app.state::<Plugins>();
    let idx = catalog.index.lock().unwrap();
    let Some(idx) = idx.as_ref() else { return vec![] };
    let r = plugins.registry.read().unwrap();
    r.list()
        .filter(|p| p.origin == Origin::User)
        .filter(|p| {
            idx.best_version(p.id(), APP_VERSION)
                .is_some_and(|v| editor_plugin_api::parse_version(&v.version) > editor_plugin_api::parse_version(&p.manifest.version))
        })
        .map(|p| p.id().to_string())
        .collect()
}

fn install(app: &AppHandle, id: &str) -> Result<editor_plugins::pack::PackInfo, String> {
    let catalog = app.state::<Catalog>();
    let plugins = app.state::<Plugins>();
    let loc = catalog.location().ok_or("Kein Katalog eingerichtet")?;
    let idx = catalog.index.lock().unwrap().clone().ok_or("Katalog noch nicht geladen")?;
    let root = user_dir(app).ok_or("Kein Plugin-Ordner verfügbar")?;
    let scratch = app.path().app_cache_dir().map_err(|e| e.to_string())?;
    let info = cat::install(&loc, &idx, id, APP_VERSION, &root, &scratch).map_err(|e| e.to_string())?;
    plugins.reload();
    changed(app);
    if info.manifest.kind == editor_plugin_api::PluginKind::Model {
        crate::subtitles::start_model_download(app, &info.manifest.id)?;
    }
    Ok(info)
}

/// Startet die regelmäßige Prüfung (beim Start und danach alle 24 Stunden).
pub fn start(app: AppHandle) {
    apply_revoked(&app);
    std::thread::spawn(move || {
        loop {
            let due = app.state::<Catalog>().last_check.lock().unwrap().is_none_or(|t| t.elapsed() >= CHECK_EVERY);
            if due {
                let _ = refresh(&app);
            }
            std::thread::sleep(Duration::from_secs(60));
        }
    });
}

// ---------------------------------------------------------------- Befehle

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogView {
    location: Option<String>,
    auto_update: bool,
    generated: Option<String>,
    /// Ohne gesperrte Plugins und ohne Versionen, die diese App nicht laden kann
    plugins: Vec<Entry>,
    updates: Vec<String>,
    error: Option<String>,
}

#[tauri::command]
pub fn catalog_get(app: AppHandle, catalog: State<'_, Catalog>) -> CatalogView {
    let idx = catalog.index.lock().unwrap().clone();
    let settings = catalog.settings.lock().unwrap().clone();
    let plugins = idx
        .as_ref()
        .map(|i| i.plugins.iter().filter(|e| i.best_version(&e.id, APP_VERSION).is_some()).cloned().collect())
        .unwrap_or_default();
    CatalogView {
        location: settings.location,
        auto_update: settings.auto_update,
        generated: idx.map(|i| i.generated),
        plugins,
        updates: updates(&app),
        error: catalog.error.lock().unwrap().clone(),
    }
}

#[tauri::command]
pub async fn catalog_refresh(app: AppHandle) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || refresh(&app)).await.map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn catalog_set_location(location: Option<String>, app: AppHandle) -> Result<(), String> {
    {
        let catalog = app.state::<Catalog>();
        catalog.settings.lock().unwrap().location = location;
        *catalog.index.lock().unwrap() = None;
        catalog.save(&app);
    }
    tauri::async_runtime::spawn_blocking(move || refresh(&app)).await.map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn catalog_set_auto_update(enabled: bool, app: AppHandle, catalog: State<'_, Catalog>) {
    catalog.settings.lock().unwrap().auto_update = enabled;
    catalog.save(&app);
}

#[tauri::command]
pub async fn catalog_install(id: String, app: AppHandle) -> Result<editor_plugins::pack::PackInfo, String> {
    tauri::async_runtime::spawn_blocking(move || install(&app, &id)).await.map_err(|e| e.to_string())?
}

/// Bild aus dem Katalog (Symbol, Vorschau), höchstens 2 MB.
#[tauri::command]
pub async fn catalog_asset(url: String, app: AppHandle) -> Result<tauri::ipc::Response, String> {
    let loc = app.state::<Catalog>().location().ok_or("Kein Katalog")?;
    let lower = url.to_ascii_lowercase();
    if !(lower.ends_with(".png") || lower.ends_with(".webp") || lower.ends_with(".jpg")) {
        return Err("Nur Bilder".into());
    }
    let bytes = tauri::async_runtime::spawn_blocking(move || cat::fetch(&cat::resolve(&loc, &url), 2 * 1024 * 1024)).await.map_err(|e| e.to_string())?.map_err(|e| e.to_string())?;
    Ok(tauri::ipc::Response::new(bytes))
}
