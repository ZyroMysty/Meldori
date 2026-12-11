//! Plugin-Host: findet Plugins in Ordnern, prüft Manifest und Shader und hält sie bereit.
//!
//! Ein kaputtes Plugin führt nie zum Absturz: es landet mit Fehlermeldung in [`Registry::errors`].
//! Plugins enthalten keinen nativen Code – nur WGSL, das hier mit naga geprüft wird, bevor die
//! Grafikkarte es je sieht.

pub mod aex;
pub mod lut;
pub mod pack;

use editor_plugin_api::{Manifest, PluginKind, parse_version, prelude_lines, shader_source};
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
    /// Fertiger Shader (Vorspann + Plugin-Code + Host-Teil), bereits geprüft. Leer bei WASM-Plugins.
    pub shader: String,
    /// Übersetztes, geprüftes WASM-Modul (Audio-Effekte, WASM-Generatoren)
    pub wasm: Option<editor_wasm::WasmModule>,
    pub trust: Trust,
    content_hash: u64,
    /// After-Effects-Plugin (.aex): läuft im Hilfsprozess statt als Shader
    pub aex: Option<PathBuf>,
    /// Farb-LUT (.cube): wird auf der CPU angewendet
    pub lut: Option<std::sync::Arc<lut::Lut>>,
}

/// Ordner (versteckt, zählt nicht zur Paket-Signatur) für die heruntergeladene Modelldatei.
pub const MODEL_DIR: &str = ".model";

impl Plugin {
    /// Pfad der Modelldatei eines `model`-Plugins (ob sie schon da ist: [`Plugin::model_ready`]).
    pub fn model_path(&self) -> Option<PathBuf> {
        self.manifest.model.as_ref().map(|m| self.dir.join(MODEL_DIR).join(&m.file))
    }

    /// Modelldatei vollständig vorhanden (Größe stimmt; die Prüfsumme wurde beim Laden geprüft).
    pub fn model_ready(&self) -> bool {
        match (&self.manifest.model, self.model_path()) {
            (Some(m), Some(p)) => std::fs::metadata(p).is_ok_and(|md| md.len() == m.size),
            _ => false,
        }
    }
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
        self.content_hash.hash(&mut h);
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

    /// After-Effects-Plugins aus den Ordnern dazunehmen (experimentell).
    pub fn add_aex(&mut self, dirs: &[PathBuf], cache: &Path) {
        for r in aex::scan(dirs, cache) {
            match r {
                Ok(p) => self.insert(p),
                Err((dir, message)) => self.errors.push(LoadError { dir, id: None, message }),
            }
        }
    }

    /// LUT-Dateien (.cube) aus dem Ordner als Effekte dazunehmen.
    pub fn add_luts(&mut self, dir: &Path) {
        for r in lut::scan(dir) {
            match r {
                Ok(p) => self.insert(p),
                Err((dir, message)) => self.errors.push(LoadError { dir, id: None, message }),
            }
        }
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
    let (mut shader, mut wasm, mut content_hash) = (String::new(), None, 0);
    if let Some(file) = &manifest.entry.shader {
        let code = read_limited(&dir.join(file), MAX_SHADER).map_err(|e| (id.clone(), e))?;
        shader = validate_shader(&manifest, &code).map_err(|e| (id.clone(), e))?;
    }
    if let Some(file) = &manifest.entry.wasm {
        let path = dir.join(file);
        let size = std::fs::metadata(&path).map_err(|_| (id.clone(), format!("{file} fehlt")))?.len();
        if size > editor_wasm::MAX_WASM_SIZE {
            return Err((id, format!("{file} ist zu groß")));
        }
        let bytes = std::fs::read(&path).map_err(|e| (id.clone(), e.to_string()))?;
        let kind = if manifest.kind == PluginKind::AudioEffect { editor_wasm::Kind::AudioEffect } else { editor_wasm::Kind::Generator };
        wasm = Some(editor_wasm::WasmModule::compile(&bytes, kind).map_err(|e| (id.clone(), e.to_string()))?);
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        bytes.hash(&mut h);
        content_hash = h.finish();
    }
    let trust = match origin {
        Origin::Builtin => Trust::Builtin,
        Origin::Dev => Trust::Dev,
        Origin::User => pack::verify_dir(dir).map_err(|e| (id, e.to_string()))?,
    };
    Ok(Plugin { manifest, dir: dir.to_path_buf(), origin, shader, wasm, trust, content_hash, aex: None, lut: None })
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
        let audio = r.list().filter(|p| p.manifest.kind == PluginKind::AudioEffect).count();
        assert_eq!((effects, transitions, generators, audio), (16, 6, 5, 5));
    }

    fn audio_fx(id: &str) -> (Plugin, editor_wasm::AudioEffect) {
        let r = Registry::load(&[(builtin_dir_in_repo(), Origin::Builtin)]);
        let p = r.get(id).unwrap().clone();
        let fx = editor_wasm::AudioEffect::new(p.wasm.as_ref().unwrap(), 48_000, 2, 1024, p.manifest.param_count(), std::time::Duration::from_millis(200)).unwrap();
        (p, fx)
    }

    #[test]
    fn builtin_audio_effects_work() {
        // Hall: ein Klick bekommt einen Nachhall, der wieder abklingt
        let (p, mut fx) = audio_fx("meldori.reverb");
        let params = p.manifest.flat_params(&[("mix".to_string(), vec![1.0])].into());
        let mut buf = vec![0f32; 48_000 * 2];
        buf[0] = 1.0;
        buf[1] = 1.0;
        fx.process(&mut buf, &params).unwrap();
        let energy = |r: std::ops::Range<usize>| buf[r].iter().map(|s| s * s).sum::<f32>();
        let (early, late) = (energy(2_000..20_000), energy(80_000..96_000));
        assert!(early > 1e-4, "kein Hall: {early}");
        assert!(late < early, "Hall klingt nicht ab");
        assert!(buf.iter().all(|s| s.is_finite()));
        fx.reset().unwrap();
        let mut silence = vec![0f32; 2048];
        fx.process(&mut silence, &params).unwrap();
        assert!(silence.iter().all(|s| *s == 0.0), "Reset löscht den Nachhall");

        // Rauschentfernung: reines Rauschen wird deutlich leiser, ein später einsetzender Ton bleibt
        // (ein Dauerton von Anfang an gilt dagegen als Brummen)
        let noise = |n: usize| -> Vec<f32> {
            let mut x = 12345u32;
            (0..n * 2)
                .map(|_| {
                    x ^= x << 13;
                    x ^= x >> 17;
                    x ^= x << 5;
                    (x as f32 / u32::MAX as f32 - 0.5) * 0.06
                })
                .collect()
        };
        let rms = |b: &[f32]| (b.iter().map(|s| s * s).sum::<f32>() / b.len() as f32).sqrt();
        let (p, mut fx) = audio_fx("meldori.denoise");
        let params = p.manifest.flat_params(&Default::default());
        let mut buf = noise(96_000);
        let before = rms(&buf[96_000..]);
        fx.process(&mut buf, &params).unwrap();
        let after = rms(&buf[96_000..]);
        assert!(after < before * 0.35, "Rauschen {before} → {after}");
        let (p, mut fx) = audio_fx("meldori.denoise");
        let mut buf: Vec<f32> = noise(96_000).iter().enumerate().map(|(i, n)| n + if i < 48_000 { 0.0 } else { 1.0 } * ((i / 2) as f32 * 440.0 * std::f32::consts::TAU / 48_000.0).sin() * 0.3).collect();
        fx.process(&mut buf, &p.manifest.flat_params(&Default::default())).unwrap();
        let out = rms(&buf[96_000..]);
        assert!(out > 0.3 / 2f32.sqrt() * 0.85, "Ton zu leise: {out}");
        assert!(buf.iter().all(|s| s.is_finite()));

        // Kompressor: lauter Sinus wird leiser
        let (p, mut fx) = audio_fx("meldori.compressor");
        let params = p.manifest.flat_params(&[("threshold".to_string(), vec![-30.0]), ("ratio".to_string(), vec![10.0])].into());
        let mut buf: Vec<f32> = (0..48_000).flat_map(|i| [(i as f32 * 0.05).sin() * 0.9; 2]).collect();
        fx.process(&mut buf, &params).unwrap();
        let peak = buf[60_000..].iter().fold(0f32, |m, s| m.max(s.abs()));
        assert!(peak < 0.3, "{peak}");

        // Equalizer: Höhen absenken dämpft einen hohen Ton
        let (p, mut fx) = audio_fx("meldori.equalizer");
        let params = p.manifest.flat_params(&[("high".to_string(), vec![-12.0])].into());
        let tone = |f: f32| -> Vec<f32> { (0..9600).flat_map(|i| [(i as f32 * f * std::f32::consts::TAU / 48_000.0).sin() * 0.5; 2]).collect() };
        let mut hi = tone(12_000.0);
        fx.process(&mut hi, &params).unwrap();
        let peak = hi[9600..].iter().fold(0f32, |m, s| m.max(s.abs()));
        assert!(peak < 0.25, "{peak}");

        // Echo: Wiederholung nach der eingestellten Zeit
        let (p, mut fx) = audio_fx("meldori.echo");
        let params = p.manifest.flat_params(&[("time".to_string(), vec![100.0])].into());
        let mut buf = vec![0f32; 48_000];
        buf[0] = 1.0;
        fx.process(&mut buf, &params).unwrap();
        assert!(buf[4800 * 2] > 0.2, "{}", buf[4800 * 2]);
    }

    #[test]
    fn wasm_generator_renders_stars() {
        let r = Registry::load(&[(builtin_dir_in_repo(), Origin::Builtin)]);
        let p = r.get("meldori.starfield").unwrap();
        let mut g = editor_wasm::WasmGenerator::new(p.wasm.as_ref().unwrap(), p.manifest.param_count(), std::time::Duration::from_millis(500)).unwrap();
        let params = p.manifest.flat_params(&Default::default());
        let px = g.render(640, 360, 1.0, &params).unwrap();
        let bright = px.chunks_exact(4).filter(|c| c[0] > 150).count();
        assert!(bright > 20 && bright < 640 * 360 / 10, "{bright}");
        assert!(px.chunks_exact(4).all(|c| c[3] == 255));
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
