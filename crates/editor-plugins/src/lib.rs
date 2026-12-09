//! Plugin-Host: findet Plugins in Ordnern, prüft Manifest und Shader und hält sie bereit.
//!
//! Ein kaputtes Plugin führt nie zum Absturz: es landet mit Fehlermeldung in [`Registry::errors`].
//! Plugins enthalten keinen nativen Code – nur WGSL, das hier mit naga geprüft wird, bevor die
//! Grafikkarte es je sieht.

pub mod pack;

use editor_plugin_api::{Manifest, parse_version, prelude_lines, shader_source};
use pack::Trust;
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const MAX_MANIFEST: u64 = 64 * 1024;
const MAX_SHADER: u64 = 256 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Origin {
    /// Mit der App ausgeliefert
    Builtin,
    /// Vom Benutzer installiert (Katalog oder Datei)
    User,
    /// Entwickler-Ordner (wird bei Änderungen neu geladen)
    Dev,
}

#[derive(Debug, Clone)]
pub struct Plugin {
    pub manifest: Manifest,
    pub dir: PathBuf,
    pub origin: Origin,
    /// Fertiger Shader (Vorspann + Plugin-Code + Host-Teil), bereits geprüft.
    pub shader: String,
    pub trust: Trust,
}

impl Plugin {
    pub fn id(&self) -> &str {
        &self.manifest.id
    }

    /// Eindeutiger Schlüssel für Shader-Caches: ändert sich mit Version und Shader-Inhalt.
    pub fn cache_key(&self) -> String {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.shader.hash(&mut h);
        format!("{}@{}#{:x}", self.manifest.id, self.manifest.version, h.finish())
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LoadError {
    pub dir: PathBuf,
    pub id: Option<String>,
    pub message: String,
}

#[derive(Default)]
pub struct Registry {
    plugins: BTreeMap<String, Plugin>,
    errors: Vec<LoadError>,
}

impl Registry {
    /// Lädt alle Plugins aus den Ordnern (jeder Unterordner = ein Plugin). Bei gleicher ID gewinnt
    /// die höhere Version; bei gleicher Version die spätere Quelle (Benutzer vor eingebaut).
    pub fn load(roots: &[(PathBuf, Origin)]) -> Self {
        let mut r = Registry::default();
        for (root, origin) in roots {
            let Ok(entries) = std::fs::read_dir(root) else { continue };
            let hidden = |p: &PathBuf| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.'));
            let mut dirs: Vec<PathBuf> = entries.flatten().map(|e| e.path()).filter(|p| p.is_dir() && !hidden(p)).collect();
            dirs.sort();
            // Der Ordner ist selbst ein Plugin (z. B. Entwickler-Ordner direkt auf ein Plugin gesetzt)
            if root.join("manifest.json").is_file() {
                dirs = vec![root.clone()];
            }
            for dir in dirs {
                // Auch ein unerwarteter Fehler in einem Plugin darf das Laden der anderen nicht stoppen.
                let result = std::panic::catch_unwind(|| load_plugin(&dir, *origin)).unwrap_or_else(|_| Err((None, "Interner Fehler beim Prüfen".into())));
                match result {
                    Ok(p) => r.insert(p),
                    Err((id, message)) => r.errors.push(LoadError { dir, id, message }),
                }
            }
        }
        r
    }

    fn insert(&mut self, p: Plugin) {
        let newer = |old: &Plugin| parse_version(&p.manifest.version) >= parse_version(&old.manifest.version);
        // Entwickler-Ordner gewinnt immer: dort wird gerade am Plugin gearbeitet.
        if p.origin == Origin::Dev || self.plugins.get(p.id()).is_none_or(|old| old.origin != Origin::Dev && newer(old)) {
            self.plugins.insert(p.id().to_string(), p);
        }
    }

    pub fn get(&self, id: &str) -> Option<&Plugin> {
        self.plugins.get(id)
    }

    pub fn list(&self) -> impl Iterator<Item = &Plugin> {
        self.plugins.values()
    }

    pub fn errors(&self) -> &[LoadError] {
        &self.errors
    }

    /// Plugin abschalten (z. B. vom Wächter nach wiederholten Problemen).
    pub fn disable(&mut self, id: &str, reason: &str) {
        if let Some(p) = self.plugins.remove(id) {
            self.errors.push(LoadError { dir: p.dir, id: Some(id.into()), message: reason.into() });
        }
    }
}

type LoadResult = Result<Plugin, (Option<String>, String)>;

fn read_limited(path: &Path, limit: u64) -> Result<String, String> {
    let meta = std::fs::metadata(path).map_err(|_| format!("{} fehlt", path.file_name().unwrap_or_default().to_string_lossy()))?;
    if meta.len() > limit {
        return Err(format!("{} ist zu groß", path.file_name().unwrap_or_default().to_string_lossy()));
    }
    std::fs::read_to_string(path).map_err(|e| e.to_string())
}

fn load_plugin(dir: &Path, origin: Origin) -> LoadResult {
    let json = read_limited(&dir.join("manifest.json"), MAX_MANIFEST).map_err(|e| (None, e))?;
    let manifest = Manifest::parse(&json).map_err(|e| (None, e.to_string()))?;
    let id = Some(manifest.id.clone());
    let code = read_limited(&dir.join(&manifest.entry.shader), MAX_SHADER).map_err(|e| (id.clone(), e))?;
    let shader = validate_shader(&manifest, &code).map_err(|e| (id.clone(), e))?;
    let trust = match origin {
        Origin::Builtin => Trust::Builtin,
        Origin::Dev => Trust::Dev,
        Origin::User => pack::verify_dir(dir).map_err(|e| (id, e.to_string()))?,
    };
    Ok(Plugin { manifest, dir: dir.to_path_buf(), origin, shader, trust })
}

/// Lädt und prüft einen einzelnen Plugin-Ordner (für das SDK und den Entwickler-Ordner).
pub fn load_dir(dir: &Path, origin: Origin) -> Result<Plugin, String> {
    load_plugin(dir, origin).map_err(|(_, e)| e)
}

/// Prüft den Plugin-Shader mit naga. Fehlerzeilen beziehen sich auf die Plugin-Datei.
pub fn validate_shader(manifest: &Manifest, code: &str) -> Result<String, String> {
    const MISSING: &str = "Es fehlt `fn effect(uv: vec2<f32>) -> vec4<f32>`";
    if !code.contains("fn effect") {
        return Err(MISSING.into());
    }
    let source = shader_source(manifest, code);
    let offset = prelude_lines(manifest);
    let module = naga::front::wgsl::parse_str(&source).map_err(|e| {
        let line = e.location(&source).map(|l| l.line_number as usize);
        match line {
            Some(l) if l >= offset => format!("Shader-Fehler in Zeile {}: {}", l + 1 - offset, e.message()),
            _ => format!("Shader-Fehler: {}", e.message()),
        }
    })?;
    let effect = module.functions.iter().find(|(_, f)| f.name.as_deref() == Some("effect")).map(|(_, f)| f);
    let ok_signature = effect.is_some_and(|f| {
        let is = |h: naga::Handle<naga::Type>, size| matches!(module.types[h].inner, naga::TypeInner::Vector { size: s, scalar } if s == size && scalar == naga::Scalar::F32);
        f.arguments.len() == 1 && is(f.arguments[0].ty, naga::VectorSize::Bi) && f.result.as_ref().is_some_and(|r| is(r.ty, naga::VectorSize::Quad))
    });
    if !ok_signature {
        return Err(MISSING.into());
    }
    naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::empty())
        .validate(&module)
        .map_err(|e| format!("Shader ungültig: {}", e.as_inner()))?;
    Ok(source)
}

/// Ordner der mitgelieferten Plugins im Quellbaum (für Tests und Entwicklung).
pub fn builtin_dir_in_repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../plugins-builtin")
}

#[cfg(test)]
mod tests {
    use super::*;
    use editor_plugin_api::PluginKind;

    fn temp_root(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("meldori-plugins-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn write_plugin(root: &Path, slug: &str, version: &str, code: &str) {
        let d = root.join(slug);
        std::fs::create_dir_all(&d).unwrap();
        let m = format!(
            r#"{{"id":"test.{slug}","name":{{"de":"Test"}},"version":"{version}","apiVersion":1,"kind":"video-effect","author":{{"name":"T"}},"entry":{{"shader":"shader.wgsl"}},
            "params":[{{"id":"amount","type":"float","min":0,"max":1,"default":0.5,"label":{{"de":"Stärke"}}}}]}}"#
        );
        std::fs::write(d.join("manifest.json"), m).unwrap();
        std::fs::write(d.join("shader.wgsl"), code).unwrap();
    }

    const GOOD: &str = "fn effect(uv: vec2<f32>) -> vec4<f32> { return sample_src(uv) * params.amount; }";

    #[test]
    fn all_builtin_plugins_load_without_errors() {
        let r = Registry::load(&[(builtin_dir_in_repo(), Origin::Builtin)]);
        assert!(r.errors().is_empty(), "{:#?}", r.errors());
        let effects = r.list().filter(|p| p.manifest.kind == PluginKind::VideoEffect).count();
        let transitions = r.list().filter(|p| p.manifest.kind == PluginKind::Transition).count();
        let generators = r.list().filter(|p| p.manifest.kind == PluginKind::Generator).count();
        assert_eq!((effects, transitions, generators), (12, 6, 3));
    }

    #[test]
    fn broken_plugins_are_reported_not_fatal() {
        let root = temp_root("broken");
        write_plugin(&root, "good", "1.0.0", GOOD);
        write_plugin(&root, "syntax", "1.0.0", "fn effect(uv: vec2<f32>) -> vec4<f32> {\n  return sample_src(uv) +;\n}");
        write_plugin(&root, "nofn", "1.0.0", "fn other(uv: vec2<f32>) -> vec4<f32> { return vec4<f32>(1.0); }");
        write_plugin(&root, "types", "1.0.0", "fn effect(uv: vec2<f32>) -> vec4<f32> { return params.amount; }");
        write_plugin(&root, "hostname", "1.0.0", &format!("{GOOD}\nfn meldori_fs() {{}}"));
        std::fs::create_dir_all(root.join("leer")).unwrap();
        std::fs::create_dir_all(root.join("riesig")).unwrap();
        std::fs::write(root.join("riesig/manifest.json"), vec![b' '; 70_000]).unwrap();

        let r = Registry::load(&[(root, Origin::User)]);
        assert_eq!(r.list().map(Plugin::id).collect::<Vec<_>>(), ["test.good"]);
        let msg = |id: &str| r.errors().iter().find(|e| e.id.as_deref() == Some(id)).map(|e| e.message.clone()).unwrap();
        assert!(msg("test.syntax").contains("Zeile 2"), "{}", msg("test.syntax"));
        assert!(msg("test.nofn").contains("fn effect"));
        assert!(msg("test.types").starts_with("Shader"));
        assert!(msg("test.hostname").starts_with("Shader"));
        assert_eq!(r.errors().len(), 6, "{:#?}", r.errors());
    }

    #[test]
    fn newer_version_wins_and_disable_works() {
        let a = temp_root("v-a");
        let b = temp_root("v-b");
        write_plugin(&a, "x", "1.2.0", GOOD);
        write_plugin(&b, "x", "1.10.0", GOOD);
        let mut r = Registry::load(&[(a, Origin::Builtin), (b, Origin::User)]);
        let p = r.get("test.x").unwrap();
        assert_eq!((p.manifest.version.as_str(), p.origin), ("1.10.0", Origin::User));
        r.disable("test.x", "zu langsam");
        assert!(r.get("test.x").is_none());
        assert_eq!(r.errors()[0].message, "zu langsam");
    }
}
