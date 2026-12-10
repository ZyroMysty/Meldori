//! Plugins laden (mitgeliefert + Benutzerordner), abgesicherter Modus, Liste für die Oberfläche.
//!
//! Abgesicherter Modus: Beim Start wird `starting.lock` angelegt und gelöscht, sobald die
//! Oberfläche das erste Bild zeigt (`app_ready`). Liegt die Datei beim nächsten Start noch da,
//! ist die App beim letzten Mal abgestürzt → nur mitgelieferte Plugins laden.

use crate::{Host, Paths};
use editor_media::timeline::SharedPlugins;
use editor_plugin_api::{Localized, ParamSpec, PluginKind};
use editor_plugins::pack::{self, PackInfo, Trust};
use editor_plugins::{LoadError, Origin, Registry};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

pub struct Plugins {
    pub registry: SharedPlugins,
    pub safe_mode: bool,
    lock_file: Option<PathBuf>,
    builtin: PathBuf,
    pub user: Option<PathBuf>,
    settings_file: Option<PathBuf>,
    /// Entwickler-Ordner (wird beobachtet und bei Änderungen neu geladen)
    dev: Mutex<Option<PathBuf>>,
    /// Vom Katalog gesperrt: (ID, Versionen oder „*“, Grund) – wird bei jedem Laden angewendet
    pub blocked: Mutex<Vec<(String, Vec<String>, String)>>,
}

/// Ordner für vom Benutzer installierte Plugins.
pub fn user_dir(paths: &Paths) -> Option<PathBuf> {
    let d = paths.data.join("plugins");
    std::fs::create_dir_all(&d).ok()?;
    Some(d)
}

#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Settings {
    dev_folder: Option<PathBuf>,
}

impl Plugins {
    pub fn load(paths: &Paths) -> Self {
        let data = Some(paths.data.clone());
        if let Some(d) = &data {
            let _ = std::fs::create_dir_all(d);
        }
        let lock_file = data.as_ref().map(|d| d.join("starting.lock"));
        let settings_file = data.as_ref().map(|d| d.join("plugin-settings.json"));
        let safe_mode = lock_file.as_ref().is_some_and(|f| f.exists());
        if let Some(f) = &lock_file {
            let _ = std::fs::write(f, b"1");
        }
        let settings: Settings = settings_file
            .as_ref()
            .and_then(|f| std::fs::read(f).ok())
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        let p = Self {
            registry: Arc::default(),
            safe_mode,
            lock_file,
            builtin: paths.builtin_plugins.clone(),
            user: user_dir(paths),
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

    /// LUT-Datei (.cube) in den LUT-Ordner kopieren und als Effekt laden. Ergebnis: Effekt-Kennung.
    pub fn import_lut(&self, file: &Path) -> Result<String, String> {
        editor_plugins::lut::load(file)?; // erst prüfen
        let dir = self.user.as_ref().and_then(|u| u.parent()).ok_or("Kein Datenordner")?.join("luts");
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let dest = dir.join(file.file_name().ok_or("Kein Dateiname")?);
        if dest != file {
            std::fs::copy(file, &dest).map_err(|e| e.to_string())?;
        }
        self.reload();
        Ok(editor_plugins::lut::plugin_id(&dest))
    }

    /// Alle Plugins neu einlesen (nach Installieren/Entfernen/Änderungen im Entwickler-Ordner).
    pub fn reload(&self) {
        let mut registry = Registry::load(&self.roots());
        // After-Effects-Plugins (experimentell): eigener Ordner und Adobes gemeinsamer Plugin-Ordner
        if !self.safe_mode
            && let Some(data) = self.user.as_ref().and_then(|u| u.parent())
        {
            let dirs = [data.join("ae-plugins"), PathBuf::from(r"C:\Program Files\Adobe\Common\Plug-ins\7.0\MediaCore")];
            registry.add_aex(&dirs, &data.join("ae-cache"));
            registry.add_luts(&data.join("luts"));
        }
        for (id, versions, reason) in self.blocked.lock().unwrap().iter() {
            let hit = registry.get(id).is_some_and(|p| {
                p.origin != Origin::Builtin
                    && versions
                        .iter()
                        .any(|v| v == "*" || *v == p.manifest.version)
            });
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
        let s = Settings {
            dev_folder: self.dev.lock().unwrap().clone(),
        };
        if let Some(f) = &self.settings_file {
            let _ = std::fs::write(f, serde_json::to_vec_pretty(&s).unwrap());
        }
    }
}

impl Host {
    /// Nach jeder Änderung an den Plugins: Vorschau neu zeichnen und Oberfläche informieren.
    pub fn plugins_changed(&self) {
        self.refresh_preview();
        self.emit("plugins-changed", ());
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginInfo {
    pub id: String,
    pub version: String,
    pub kind: PluginKind,
    pub name: Localized,
    pub category: Option<String>,
    pub origin: Origin,
    pub trust: Trust,
    pub author: String,
    /// Modell-Plugins: Größe der Modelldatei und ob sie schon geladen ist
    pub model_size: Option<u64>,
    pub model_ready: bool,
    pub params: Vec<ParamSpec>,
    /// Standardwerte pro Parameter (für „Effekt hinzufügen“).
    pub defaults: BTreeMap<String, Vec<f64>>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginList {
    pub plugins: Vec<PluginInfo>,
    pub errors: Vec<LoadError>,
    pub safe_mode: bool,
    pub dev_folder: Option<PathBuf>,
}

pub fn plugins_list(plugins: &Plugins) -> PluginList {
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
                defaults: p
                    .manifest
                    .params
                    .iter()
                    .map(|s| (s.id.clone(), s.default_values()))
                    .collect(),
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

/// Installierte Schriftfamilien (blockiert beim ersten Mal kurz).
pub fn fonts_list() -> Vec<String> {
    FONTS
        .get_or_init(|| editor_render::text::TextRenderer::new().families())
        .clone()
}

// ---------------------------------------------------------------- Installieren

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallPreview {
    #[serde(flatten)]
    pub info: PackInfo,
    /// Bereits installierte Version dieses Plugins (falls vorhanden)
    pub installed: Option<String>,
    pub installed_origin: Option<Origin>,
}

impl Host {
    /// Paket prüfen und anzeigen, was installiert würde.
    pub fn plugin_inspect(&self, path: &Path) -> Result<InstallPreview, String> {
        let scratch = &self.paths.cache;
        std::fs::create_dir_all(scratch).map_err(|e| e.to_string())?;
        let info = pack::inspect(path, scratch).map_err(|e| e.to_string())?;
        let r = self.plugins.registry.read().unwrap();
        let existing = r.get(&info.manifest.id);
        Ok(InstallPreview {
            installed: existing.map(|p| p.manifest.version.clone()),
            installed_origin: existing.map(|p| p.origin),
            info,
        })
    }

    pub fn plugin_install(self: &Arc<Self>, path: &Path) -> Result<PackInfo, String> {
        let root = self
            .plugins
            .user
            .clone()
            .ok_or("Kein Plugin-Ordner verfügbar")?;
        let info = pack::install(path, &root).map_err(|e| e.to_string())?;
        self.plugins.reload();
        self.plugins_changed();
        if info.manifest.kind == PluginKind::Model {
            self.model_download(&info.manifest.id)?;
        }
        Ok(info)
    }

    pub fn plugin_uninstall(&self, id: &str) -> Result<(), String> {
        let root = self
            .plugins
            .user
            .clone()
            .ok_or("Kein Plugin-Ordner verfügbar")?;
        pack::uninstall(&root, id).map_err(|e| e.to_string())?;
        self.plugins.reload();
        self.plugins_changed();
        Ok(())
    }

    // ------------------------------------------------------------ Entwickler-Ordner

    pub fn dev_folder_set(&self, path: Option<PathBuf>) -> Result<(), String> {
        if let Some(p) = &path
            && !p.is_dir()
        {
            return Err("Ordner nicht gefunden".into());
        }
        *self.plugins.dev.lock().unwrap() = path;
        self.plugins.save_settings();
        self.plugins.reload();
        self.plugins_changed();
        Ok(())
    }
}

/// Fingerabdruck aller Dateien im Ordner (Pfad, Größe, Änderungszeit), um Änderungen zu bemerken.
fn snapshot(dir: &Path) -> Vec<(PathBuf, u64, Option<SystemTime>)> {
    let mut out = vec![];
    let mut stack = vec![(dir.to_path_buf(), 0)];
    while let Some((d, depth)) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&d) else {
            continue;
        };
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
pub fn watch_dev_folder(host: Arc<Host>) {
    std::thread::spawn(move || {
        let mut last: Option<(PathBuf, Vec<_>)> = None;
        let mut errors = usize::MAX;
        loop {
            std::thread::sleep(Duration::from_millis(500));
            let plugins = &host.plugins;
            let n = plugins.registry.read().unwrap().errors().len();
            if errors != usize::MAX && n != errors {
                host.emit("plugins-changed", ());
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
                host.plugins_changed();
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
        .filter(|p| {
            p.extension().is_some_and(|e| {
                e.eq_ignore_ascii_case(pack::EXTENSION) || e.eq_ignore_ascii_case("meld")
            })
        })
        .collect()
}

impl Host {
    /// Beim Start übergebene Dateien abholen (die Oberfläche fragt einmal, wenn sie bereit ist).
    pub fn take_pending_files(&self) -> Vec<PathBuf> {
        std::mem::take(&mut *self.pending_files.lock().unwrap())
    }
}
