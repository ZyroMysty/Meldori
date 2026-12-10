//! Plugin-Katalog in der App: Index laden (mit Zwischenspeicher für offline), Installieren und
//! Aktualisieren, Sperrliste anwenden, regelmäßig im Hintergrund prüfen.

use crate::plugins::user_dir;
use crate::{APP_VERSION, Host, Paths};
use editor_catalog::{self as cat, Entry, Index};
use editor_plugins::Origin;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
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

fn settings_file(paths: &Paths) -> Option<PathBuf> {
    Some(paths.data.join("catalog-settings.json"))
}

fn cache_dir(paths: &Paths) -> Option<PathBuf> {
    Some(paths.data.join("catalog-cache"))
}

impl Catalog {
    /// Vor dem Laden der Plugins aufrufen: setzt die vertrauten Schlüssel (für die Vertrauensstufe)
    /// und wendet die zuletzt bekannte Sperrliste an, auch ohne Internet.
    pub fn init(paths: &Paths) -> Self {
        let keys = cat::builtin_keys();
        editor_plugins::pack::set_catalog_keys(keys.clone());
        let settings: Settings = settings_file(paths)
            .and_then(|f| std::fs::read(f).ok())
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        let cached = cache_dir(paths).and_then(|d| {
            let raw = std::fs::read(d.join(cat::INDEX)).ok()?;
            let sig = std::fs::read(d.join(cat::INDEX_SIG)).ok()?;
            cat::parse_signed(&raw, &sig, &keys).ok()
        });
        Self {
            settings: Mutex::new(settings),
            index: Mutex::new(cached),
            keys,
            ..Default::default()
        }
    }

    fn location(&self) -> Option<String> {
        self.settings
            .lock()
            .unwrap()
            .location
            .clone()
            .filter(|l| !l.trim().is_empty())
    }

    fn save(&self, paths: &Paths) {
        if let Some(f) = settings_file(paths) {
            let _ = std::fs::write(
                f,
                serde_json::to_vec_pretty(&*self.settings.lock().unwrap()).unwrap(),
            );
        }
    }
}

/// Sperrliste aus dem Index an den Plugin-Lader geben und neu laden, falls sie etwas trifft.
fn apply_revoked(host: &Host) {
    let catalog = &host.catalog;
    let plugins = &host.plugins;
    let list: Vec<_> = catalog
        .index
        .lock()
        .unwrap()
        .as_ref()
        .map(|i| {
            i.revoked
                .iter()
                .map(|r| (r.id.clone(), r.versions.clone(), r.reason.clone()))
                .collect()
        })
        .unwrap_or_default();
    let before = plugins.blocked.lock().unwrap().clone();
    *plugins.blocked.lock().unwrap() = list.clone();
    let hits = {
        let r = plugins.registry.read().unwrap();
        list.iter().any(|(id, vs, _)| {
            r.get(id).is_some_and(|p| {
                p.origin != Origin::Builtin
                    && vs.iter().any(|v| v == "*" || *v == p.manifest.version)
            })
        })
    };
    if hits || before != list {
        plugins.reload();
        host.plugins_changed();
    }
}

/// Index neu laden. Bei Erfolg wird er für unterwegs zwischengespeichert.
fn refresh(host: &Arc<Host>) -> Result<(), String> {
    let catalog = &host.catalog;
    *catalog.last_check.lock().unwrap() = Some(Instant::now());
    let Some(loc) = catalog.location() else {
        *catalog.error.lock().unwrap() = None;
        return Ok(());
    };
    match cat::load(&loc, &catalog.keys) {
        Ok(loaded) => {
            if let Some(d) = cache_dir(&host.paths) {
                let _ = std::fs::create_dir_all(&d);
                let _ = std::fs::write(d.join(cat::INDEX), &loaded.raw);
                let _ = std::fs::write(d.join(cat::INDEX_SIG), &loaded.sig);
            }
            *catalog.index.lock().unwrap() = Some(loaded.index);
            *catalog.error.lock().unwrap() = None;
            apply_revoked(host);
            if catalog.settings.lock().unwrap().auto_update {
                for id in updates(host) {
                    if let Err(e) = install(host, &id) {
                        eprintln!("Automatisches Update von {id} fehlgeschlagen: {e}");
                    }
                }
            }
            host.emit("catalog-changed", ());
            Ok(())
        }
        Err(e) => {
            let msg = e.to_string();
            *catalog.error.lock().unwrap() = Some(msg.clone());
            host.emit("catalog-changed", ());
            Err(msg)
        }
    }
}

/// Installierte Plugins (aus dem Katalog oder manuell), für die es eine neuere Version gibt.
fn updates(host: &Host) -> Vec<String> {
    let catalog = &host.catalog;
    let plugins = &host.plugins;
    let idx = catalog.index.lock().unwrap();
    let Some(idx) = idx.as_ref() else {
        return vec![];
    };
    let r = plugins.registry.read().unwrap();
    r.list()
        .filter(|p| p.origin == Origin::User)
        .filter(|p| {
            idx.best_version(p.id(), APP_VERSION).is_some_and(|v| {
                editor_plugin_api::parse_version(&v.version)
                    > editor_plugin_api::parse_version(&p.manifest.version)
            })
        })
        .map(|p| p.id().to_string())
        .collect()
}

fn install(host: &Arc<Host>, id: &str) -> Result<editor_plugins::pack::PackInfo, String> {
    let catalog = &host.catalog;
    let plugins = &host.plugins;
    let loc = catalog.location().ok_or("Kein Katalog eingerichtet")?;
    let idx = catalog
        .index
        .lock()
        .unwrap()
        .clone()
        .ok_or("Katalog noch nicht geladen")?;
    let root = user_dir(&host.paths).ok_or("Kein Plugin-Ordner verfügbar")?;
    let scratch = host.paths.cache.clone();
    let info =
        cat::install(&loc, &idx, id, APP_VERSION, &root, &scratch).map_err(|e| e.to_string())?;
    plugins.reload();
    host.plugins_changed();
    if info.manifest.kind == editor_plugin_api::PluginKind::Model {
        host.model_download(&info.manifest.id)?;
    }
    Ok(info)
}

/// Startet die regelmäßige Prüfung (beim Start und danach alle 24 Stunden).
pub fn start(host: Arc<Host>) {
    apply_revoked(&host);
    std::thread::spawn(move || {
        loop {
            let due = host
                .catalog
                .last_check
                .lock()
                .unwrap()
                .is_none_or(|t| t.elapsed() >= CHECK_EVERY);
            if due {
                let _ = refresh(&host);
            }
            std::thread::sleep(Duration::from_secs(60));
        }
    });
}

// ---------------------------------------------------------------- Befehle

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogView {
    pub location: Option<String>,
    pub auto_update: bool,
    pub generated: Option<String>,
    /// Ohne gesperrte Plugins und ohne Versionen, die diese App nicht laden kann
    pub plugins: Vec<Entry>,
    pub updates: Vec<String>,
    pub error: Option<String>,
}

impl Host {
    pub fn catalog_get(&self) -> CatalogView {
        let catalog = &self.catalog;
        let idx = catalog.index.lock().unwrap().clone();
        let settings = catalog.settings.lock().unwrap().clone();
        let plugins = idx
            .as_ref()
            .map(|i| {
                i.plugins
                    .iter()
                    .filter(|e| i.best_version(&e.id, APP_VERSION).is_some())
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        CatalogView {
            location: settings.location,
            auto_update: settings.auto_update,
            generated: idx.map(|i| i.generated),
            plugins,
            updates: updates(self),
            error: catalog.error.lock().unwrap().clone(),
        }
    }

    /// Index neu laden (blockiert; Netz).
    pub fn catalog_refresh(self: &Arc<Self>) -> Result<(), String> {
        refresh(self)
    }

    pub fn catalog_set_location(self: &Arc<Self>, location: Option<String>) -> Result<(), String> {
        {
            self.catalog.settings.lock().unwrap().location = location;
            *self.catalog.index.lock().unwrap() = None;
            self.catalog.save(&self.paths);
        }
        refresh(self)
    }

    pub fn catalog_set_auto_update(&self, enabled: bool) {
        self.catalog.settings.lock().unwrap().auto_update = enabled;
        self.catalog.save(&self.paths);
    }

    pub fn catalog_install(
        self: &Arc<Self>,
        id: &str,
    ) -> Result<editor_plugins::pack::PackInfo, String> {
        install(self, id)
    }

    /// Bild aus dem Katalog (Symbol, Vorschau), höchstens 2 MB.
    pub fn catalog_asset(&self, url: &str) -> Result<Vec<u8>, String> {
        let loc = self.catalog.location().ok_or("Kein Katalog")?;
        let lower = url.to_ascii_lowercase();
        if !(lower.ends_with(".png") || lower.ends_with(".webp") || lower.ends_with(".jpg")) {
            return Err("Nur Bilder".into());
        }
        cat::fetch(&cat::resolve(&loc, url), 2 * 1024 * 1024).map_err(|e| e.to_string())
    }
}
