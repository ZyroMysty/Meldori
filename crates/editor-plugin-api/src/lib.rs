//! Plugin-Schnittstelle, API-Version 1 (siehe PLAN.md Abschnitt 6).
//!
//! - [`Manifest`]: Beschreibung eines Plugins (`manifest.json`).
//! - [`ParamSpec`]: Parameter; daraus entstehen Regler in der Oberfläche und das
//!   `Params`-Struct im Shader.
//! - [`shader_source`]: setzt Host-Vorspann + Plugin-Code + Host-Einstiegspunkte zusammen.
//!
//! Der Plugin-Shader schreibt nur `fn effect(uv: vec2<f32>) -> vec4<f32>` und kann dabei
//! `params.<id>`, `frame.*`, `sample_src(uv)` und (bei Übergängen) `sample_b(uv)` benutzen.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Vom Host unterstützte API-Versionen.
pub const SUPPORTED_API: &[u32] = &[1];
/// Höchstzahl an Render-Durchgängen pro Effekt.
pub const MAX_PASSES: u32 = 4;
pub const MAX_PARAMS: usize = 32;

pub type Localized = BTreeMap<String, String>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PluginKind {
    VideoEffect,
    Transition,
    /// Erzeugt ein Bild (Farbfläche, Verlauf, Form …); `sample_src` ist durchsichtig.
    Generator,
    /// Bearbeitet den Ton eines Clips (WASM).
    AudioEffect,
    /// Nur Daten: ein Modell für eine eingebaute Engine (z. B. Spracherkennung). Die große
    /// Modelldatei wird beim Installieren mit fester Prüfsumme heruntergeladen.
    Model,
}

/// Beschreibung der Modelldatei eines `model`-Plugins.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelSpec {
    /// Engine, die das Modell nutzt (derzeit nur „whisper“)
    pub engine: String,
    /// Dateiname im Plugin-Ordner
    pub file: String,
    /// Herkunft (https://…)
    pub url: String,
    pub sha256: String,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Author {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    /// WGSL-Shader (Effekte, Übergänge, Shader-Generatoren)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shader: Option<String>,
    /// WebAssembly-Modul (Audio-Effekte, WASM-Generatoren)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wasm: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnumOption {
    pub label: Localized,
}

/// Ein Parameter. Alle Werte sind intern Zahlen (f64), aufgeteilt in Komponenten:
/// Skalare 1, `point` 2 (x, y in 0–1), `color` 4 (r, g, b, a in 0–1).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum ParamKind {
    Float { min: f64, max: f64, default: f64, #[serde(default)] step: Option<f64> },
    Int { min: i64, max: i64, default: i64 },
    Bool { default: bool },
    /// Wert = Index der Option (0, 1, 2 …)
    Enum { options: Vec<EnumOption>, default: usize },
    /// Grad
    Angle { default: f64 },
    /// „#rrggbb“ oder „#rrggbbaa“
    Color { default: String },
    Point { default: [f64; 2] },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParamSpec {
    pub id: String,
    pub label: Localized,
    #[serde(flatten)]
    pub kind: ParamKind,
    #[serde(default = "yes")]
    pub animatable: bool,
}

fn yes() -> bool {
    true
}

fn one() -> u32 {
    1
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    pub id: String,
    pub name: Localized,
    pub version: String,
    pub api_version: u32,
    pub kind: PluginKind,
    pub author: Author,
    #[serde(default)]
    pub license: Option<String>,
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub entry: Entry,
    /// Nur bei `kind: model`
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<ModelSpec>,
    /// Anzahl Durchgänge; der Shader sieht den aktuellen in `frame.pass_index`.
    #[serde(default = "one")]
    pub passes: u32,
    /// In API 1 werden keine Rechte vergeben – die Liste muss leer sein.
    #[serde(default)]
    pub capabilities: Vec<String>,
    #[serde(default)]
    pub params: Vec<ParamSpec>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ManifestError {
    #[error("manifest.json ist kein gültiges JSON: {0}")]
    Json(String),
    #[error("Ungültige Plugin-ID „{0}“ (erwartet z. B. „dev.name.effekt“)")]
    Id(String),
    #[error("Ungültige Version „{0}“ (erwartet z. B. „1.2.0“)")]
    Version(String),
    #[error("API-Version {0} wird nicht unterstützt")]
    Api(u32),
    #[error("Name fehlt")]
    Name,
    #[error("Rechte werden in API 1 nicht vergeben: {0:?}")]
    Capabilities(Vec<String>),
    #[error("Ungültige Anzahl Durchgänge: {0}")]
    Passes(u32),
    #[error("Ungültiger Einstiegspunkt „{0}“")]
    Entry(String),
    #[error("Parameter „{0}“: {1}")]
    Param(String, String),
}

/// SemVer „MAJOR.MINOR.PATCH“ (optional mit „-vorab“), verglichen ohne Vorab-Teil.
pub fn parse_version(v: &str) -> Option<(u64, u64, u64)> {
    let core = v.split(['-', '+']).next()?;
    let mut it = core.split('.').map(|p| p.parse::<u64>().ok());
    let r = (it.next()??, it.next()??, it.next()??);
    it.next().is_none().then_some(r)
}

fn is_ident(s: &str) -> bool {
    let mut c = s.chars();
    matches!(c.next(), Some('a'..='z')) && c.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_') && s.len() <= 32
}

/// WGSL-Schlüsselwörter und Host-Namen, die als Parameter-ID verboten sind.
const RESERVED: &[&str] = &[
    "fn", "let", "var", "const", "if", "else", "for", "loop", "while", "return", "struct", "true", "false", "switch", "case", "default", "break",
    "continue", "discard", "enable", "override", "alias", "frame", "params", "src", "src_b", "src_sampler", "effect",
];

pub fn parse_color(hex: &str) -> Option<[f64; 4]> {
    let h = hex.strip_prefix('#')?;
    let byte = |i: usize| u8::from_str_radix(h.get(i..i + 2)?, 16).ok().map(|b| b as f64 / 255.0);
    match h.len() {
        6 => Some([byte(0)?, byte(2)?, byte(4)?, 1.0]),
        8 => Some([byte(0)?, byte(2)?, byte(4)?, byte(6)?]),
        _ => None,
    }
}

impl ParamSpec {
    /// Anzahl Zahlen-Komponenten.
    pub fn components(&self) -> usize {
        match self.kind {
            ParamKind::Point { .. } => 2,
            ParamKind::Color { .. } => 4,
            _ => 1,
        }
    }

    pub fn default_values(&self) -> Vec<f64> {
        match &self.kind {
            ParamKind::Float { default, .. } | ParamKind::Angle { default } => vec![*default],
            ParamKind::Int { default, .. } => vec![*default as f64],
            ParamKind::Bool { default } => vec![*default as u8 as f64],
            ParamKind::Enum { default, .. } => vec![*default as f64],
            ParamKind::Color { default } => parse_color(default).unwrap_or([0.0, 0.0, 0.0, 1.0]).to_vec(),
            ParamKind::Point { default } => default.to_vec(),
        }
    }

    /// Begrenzt einen Wert auf den erlaubten Bereich.
    pub fn clamp(&self, value: f64) -> f64 {
        match &self.kind {
            ParamKind::Float { min, max, .. } => value.clamp(*min, *max),
            ParamKind::Int { min, max, .. } => value.round().clamp(*min as f64, *max as f64),
            ParamKind::Bool { .. } => (value >= 0.5) as u8 as f64,
            ParamKind::Enum { options, .. } => value.round().clamp(0.0, options.len().saturating_sub(1) as f64),
            ParamKind::Angle { .. } => value.clamp(-36_000.0, 36_000.0),
            ParamKind::Color { .. } => value.clamp(0.0, 1.0),
            ParamKind::Point { .. } => value.clamp(-10.0, 10.0),
        }
    }

    fn wgsl_type(&self) -> &'static str {
        match self.components() {
            4 => "vec4<f32>",
            2 => "vec2<f32>",
            _ => "f32",
        }
    }

    fn validate(&self) -> Result<(), String> {
        if !is_ident(&self.id) || RESERVED.contains(&self.id.as_str()) {
            return Err("ID muss klein, mit Buchstaben beginnend und kein reserviertes Wort sein".into());
        }
        if self.label.is_empty() {
            return Err("Beschriftung fehlt".into());
        }
        match &self.kind {
            ParamKind::Float { min, max, default, .. } if !(min <= default && default <= max && min.is_finite() && max.is_finite()) => {
                Err("Standardwert außerhalb von min/max".into())
            }
            ParamKind::Int { min, max, default } if !(min <= default && default <= max) => Err("Standardwert außerhalb von min/max".into()),
            ParamKind::Enum { options, default } if options.is_empty() || *default >= options.len() => Err("Ungültige Auswahl".into()),
            ParamKind::Color { default } if parse_color(default).is_none() => Err("Farbe muss #rrggbb oder #rrggbbaa sein".into()),
            _ => Ok(()),
        }
    }
}

impl Manifest {
    pub fn parse(json: &str) -> Result<Self, ManifestError> {
        let m: Manifest = serde_json::from_str(json).map_err(|e| ManifestError::Json(e.to_string()))?;
        m.validate()?;
        Ok(m)
    }

    pub fn validate(&self) -> Result<(), ManifestError> {
        let parts: Vec<&str> = self.id.split('.').collect();
        if parts.len() < 2 || parts.iter().any(|p| p.is_empty() || !p.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')) || self.id.len() > 100 {
            return Err(ManifestError::Id(self.id.clone()));
        }
        if parse_version(&self.version).is_none() {
            return Err(ManifestError::Version(self.version.clone()));
        }
        if !SUPPORTED_API.contains(&self.api_version) {
            return Err(ManifestError::Api(self.api_version));
        }
        if self.name.values().all(|n| n.trim().is_empty()) {
            return Err(ManifestError::Name);
        }
        if !self.capabilities.is_empty() {
            return Err(ManifestError::Capabilities(self.capabilities.clone()));
        }
        if self.passes == 0 || self.passes > MAX_PASSES {
            return Err(ManifestError::Passes(self.passes));
        }
        let file_ok = |e: &str, ext: &str| !(e.contains("..") || e.contains(['/', '\\', ':']) || !e.ends_with(ext));
        let (shader, wasm) = (self.entry.shader.as_deref(), self.entry.wasm.as_deref());
        let fits = match self.kind {
            PluginKind::VideoEffect | PluginKind::Transition => shader.is_some() && wasm.is_none(),
            PluginKind::AudioEffect => shader.is_none() && wasm.is_some(),
            PluginKind::Generator => shader.is_some() != wasm.is_some(),
            PluginKind::Model => shader.is_none() && wasm.is_none(),
        };
        match (self.kind, &self.model) {
            (PluginKind::Model, Some(m)) => {
                let name_ok = !m.file.contains(['/', '\\', ':']) && !m.file.contains("..") && m.file.ends_with(".bin");
                let sha_ok = m.sha256.len() == 64 && m.sha256.chars().all(|c| c.is_ascii_hexdigit());
                if m.engine != "whisper" || !name_ok || !sha_ok || !m.url.starts_with("https://") || m.size == 0 || m.size > 4_000_000_000 {
                    return Err(ManifestError::Entry("Modell-Angaben ungültig (engine, file, url, sha256, size)".into()));
                }
            }
            (PluginKind::Model, None) => return Err(ManifestError::Entry("Modell-Plugin ohne „model“-Angaben".into())),
            (_, Some(_)) => return Err(ManifestError::Entry("„model“ nur bei kind: model".into())),
            _ => {}
        }
        if !fits {
            return Err(ManifestError::Entry("genau ein passender Einstiegspunkt nötig (shader oder wasm)".into()));
        }
        if let Some(e) = shader.filter(|e| !file_ok(e, ".wgsl")).or(wasm.filter(|e| !file_ok(e, ".wasm"))) {
            return Err(ManifestError::Entry(e.into()));
        }
        if self.params.len() > MAX_PARAMS {
            return Err(ManifestError::Param("*".into(), format!("höchstens {MAX_PARAMS} Parameter")));
        }
        let mut seen = std::collections::HashSet::new();
        for p in &self.params {
            p.validate().map_err(|msg| ManifestError::Param(p.id.clone(), msg))?;
            if !seen.insert(&p.id) {
                return Err(ManifestError::Param(p.id.clone(), "doppelt".into()));
            }
        }
        Ok(())
    }

    /// Name in der gewünschten Sprache (sonst Englisch, sonst irgendeiner).
    pub fn display_name(&self, lang: &str) -> &str {
        localized(&self.name, lang)
    }

    /// Reihenfolge der Felder im `Params`-Struct: vec4, dann vec2, dann f32. So liegen alle
    /// Felder ohne Lücken richtig ausgerichtet.
    fn field_order(&self) -> Vec<&ParamSpec> {
        let mut v: Vec<&ParamSpec> = self.params.iter().collect();
        v.sort_by_key(|p| std::cmp::Reverse(p.components()));
        v
    }

    /// Größe des Uniform-Puffers in Bytes (Vielfaches von 16).
    pub fn params_size(&self) -> usize {
        let floats: usize = self.params.iter().map(ParamSpec::components).sum::<usize>().max(1);
        (floats * 4).div_ceil(16) * 16
    }

    /// Packt Werte (pro Parameter die Komponenten) passend zum generierten `Params`-Struct.
    /// Fehlende Werte werden durch Standardwerte ersetzt.
    pub fn pack_params(&self, values: &BTreeMap<String, Vec<f64>>) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.params_size());
        for p in self.field_order() {
            let defaults = p.default_values();
            let given = values.get(&p.id);
            for (i, d) in defaults.iter().enumerate() {
                let v = given.and_then(|g| g.get(i)).copied().unwrap_or(*d);
                let v = if matches!(p.kind, ParamKind::Angle { .. }) { v.to_radians() } else { p.clamp(v) };
                out.extend_from_slice(&(v as f32).to_le_bytes());
            }
        }
        out.resize(self.params_size(), 0);
        out
    }

    /// Werte für WASM-Plugins: alle Komponenten in der Reihenfolge des Manifests, begrenzt
    /// (Winkel in Grad). Fehlende Werte werden durch Standardwerte ersetzt.
    pub fn flat_params(&self, values: &BTreeMap<String, Vec<f64>>) -> Vec<f32> {
        let mut out = vec![];
        for p in &self.params {
            let given = values.get(&p.id);
            for (i, d) in p.default_values().iter().enumerate() {
                out.push(p.clamp(given.and_then(|g| g.get(i)).copied().unwrap_or(*d)) as f32);
            }
        }
        out
    }

    pub fn param_count(&self) -> usize {
        self.params.iter().map(ParamSpec::components).sum()
    }

    /// WGSL-Struct für die Parameter.
    fn params_struct(&self) -> String {
        let mut s = String::from("struct Params {\n");
        let order = self.field_order();
        if order.is_empty() {
            s.push_str("    _unused: f32,\n");
        }
        for p in order {
            s.push_str(&format!("    {}: {},\n", p.id, p.wgsl_type()));
        }
        s.push('}');
        s
    }
}

pub fn localized<'a>(map: &'a Localized, lang: &str) -> &'a str {
    map.get(lang).or_else(|| map.get("en")).or_else(|| map.values().next()).map_or("", String::as_str)
}

/// Größe des `Frame`-Uniforms in Bytes.
pub const FRAME_SIZE: usize = 32;

/// Werte für das `Frame`-Uniform (Layout siehe [`shader_source`]).
pub fn pack_frame(width: u32, height: u32, time: f32, progress: f32, pass_index: u32) -> [u8; FRAME_SIZE] {
    let mut b = [0u8; FRAME_SIZE];
    b[0..4].copy_from_slice(&(width as f32).to_le_bytes());
    b[4..8].copy_from_slice(&(height as f32).to_le_bytes());
    b[8..12].copy_from_slice(&time.to_le_bytes());
    b[12..16].copy_from_slice(&progress.to_le_bytes());
    b[16..20].copy_from_slice(&pass_index.to_le_bytes());
    b
}

/// Kompletter Shader: Host-Vorspann, Plugin-Code, Host-Einstiegspunkte.
/// Zeilennummern in Fehlermeldungen lassen sich mit [`prelude_lines`] auf den Plugin-Code umrechnen.
pub fn shader_source(manifest: &Manifest, plugin_code: &str) -> String {
    format!("{}\n{}\n{}", prelude(manifest), plugin_code, HOST_SUFFIX)
}

/// Anzahl Zeilen vor dem Plugin-Code.
pub fn prelude_lines(manifest: &Manifest) -> usize {
    prelude(manifest).lines().count() + 1
}

fn prelude(manifest: &Manifest) -> String {
    format!(
        "{}
struct Frame {{
    resolution: vec2<f32>,
    time: f32,
    progress: f32,
    pass_index: u32,
    _pad0: u32,
    _pad1: u32,
    _pad2: u32,
}}
@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var src_sampler: sampler;
@group(0) @binding(2) var<uniform> params: Params;
@group(0) @binding(3) var<uniform> frame: Frame;
@group(0) @binding(4) var src_b: texture_2d<f32>;
fn sample_src(uv: vec2<f32>) -> vec4<f32> {{ return textureSampleLevel(src, src_sampler, uv, 0.0); }}
fn sample_b(uv: vec2<f32>) -> vec4<f32> {{ return textureSampleLevel(src_b, src_sampler, uv, 0.0); }}
// ---- Plugin-Code ----",
        manifest.params_struct()
    )
}

const HOST_SUFFIX: &str = "
// ---- Host ----
struct MeldoriVsOut { @builtin(position) pos: vec4<f32>, @location(0) uv: vec2<f32> }
@vertex
fn meldori_vs(@builtin(vertex_index) i: u32) -> MeldoriVsOut {
    // Ein Dreieck, das die ganze Fläche abdeckt
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    var o: MeldoriVsOut;
    o.pos = vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
    o.uv = vec2<f32>(p.x, 1.0 - p.y);
    return o;
}
@fragment
fn meldori_fs(in: MeldoriVsOut) -> @location(0) vec4<f32> {
    return effect(in.uv);
}
";

#[cfg(test)]
mod tests {
    use super::*;

    const VIGNETTE: &str = r##"{
        "id": "dev.beispiel.vignette",
        "name": { "de": "Vignette", "en": "Vignette" },
        "version": "1.2.0",
        "apiVersion": 1,
        "kind": "video-effect",
        "author": { "name": "Beispiel" },
        "entry": { "shader": "shader.wgsl" },
        "params": [
            { "id": "amount", "type": "float", "min": 0, "max": 1, "default": 0.5, "label": { "de": "Stärke" } },
            { "id": "color", "type": "color", "default": "#ff000080", "label": { "de": "Farbe" } },
            { "id": "center", "type": "point", "default": [0.5, 0.5], "label": { "de": "Mitte" } },
            { "id": "angle", "type": "angle", "default": 90, "label": { "de": "Winkel" } }
        ]
    }"##;

    #[test]
    fn parses_valid_manifest() {
        let m = Manifest::parse(VIGNETTE).unwrap();
        assert_eq!(m.kind, PluginKind::VideoEffect);
        assert_eq!(m.display_name("fr"), "Vignette");
        assert_eq!(m.params[1].default_values(), vec![1.0, 0.0, 0.0, 128.0 / 255.0]);
    }

    fn with(field: &str, value: serde_json::Value) -> Result<Manifest, ManifestError> {
        let mut v: serde_json::Value = serde_json::from_str(VIGNETTE).unwrap();
        v[field] = value;
        Manifest::parse(&v.to_string())
    }

    #[test]
    fn rejects_bad_fields() {
        assert!(matches!(with("id", "Böse ID".into()), Err(ManifestError::Id(_))));
        assert!(matches!(with("id", "einteilig".into()), Err(ManifestError::Id(_))));
        assert!(matches!(with("version", "1.2".into()), Err(ManifestError::Version(_))));
        assert!(matches!(with("apiVersion", 2.into()), Err(ManifestError::Api(2))));
        assert!(matches!(with("capabilities", serde_json::json!(["network"])), Err(ManifestError::Capabilities(_))));
        assert!(matches!(with("entry", serde_json::json!({"shader": "../x.wgsl"})), Err(ManifestError::Entry(_))));
        assert!(matches!(with("entry", serde_json::json!({"wasm": "x.wasm"})), Err(ManifestError::Entry(_))), "Effekt braucht Shader");
        assert!(matches!(with("entry", serde_json::json!({})), Err(ManifestError::Entry(_))));
        let mut audio: serde_json::Value = serde_json::from_str(VIGNETTE).unwrap();
        audio["kind"] = "audio-effect".into();
        audio["entry"] = serde_json::json!({"wasm": "plugin.wasm"});
        assert!(Manifest::parse(&audio.to_string()).is_ok());
        audio["entry"] = serde_json::json!({"wasm": "plugin.exe"});
        assert!(Manifest::parse(&audio.to_string()).is_err());
        assert!(matches!(with("passes", 9.into()), Err(ManifestError::Passes(9))));
        assert!(matches!(with("kind", "native-dll".into()), Err(ManifestError::Json(_))));
        let bad_param = serde_json::json!([{ "id": "fn", "type": "bool", "default": true, "label": {"de": "x"} }]);
        assert!(matches!(with("params", bad_param), Err(ManifestError::Param(..))));
        let bad_range = serde_json::json!([{ "id": "a", "type": "float", "min": 0, "max": 1, "default": 5, "label": {"de": "x"} }]);
        assert!(matches!(with("params", bad_range), Err(ManifestError::Param(..))));
    }

    #[test]
    fn versions() {
        assert_eq!(parse_version("1.2.3"), Some((1, 2, 3)));
        assert_eq!(parse_version("0.15.0-test.1"), Some((0, 15, 0)));
        assert_eq!(parse_version("1.2"), None);
        assert_eq!(parse_version("1.2.3.4"), None);
    }

    #[test]
    fn params_are_packed_in_struct_order() {
        let m = Manifest::parse(VIGNETTE).unwrap();
        // Reihenfolge: color (vec4), center (vec2), amount, angle (f32) = 8 Floats = 32 Bytes
        assert_eq!(m.params_size(), 32);
        let mut values = BTreeMap::new();
        values.insert("amount".to_string(), vec![2.0]); // wird auf 1 begrenzt
        let b = m.pack_params(&values);
        let f = |i: usize| f32::from_le_bytes(b[i * 4..i * 4 + 4].try_into().unwrap());
        assert_eq!((f(0), f(3)), (1.0, 128.0 / 255.0), "Farbe");
        assert_eq!((f(4), f(5)), (0.5, 0.5), "Mitte");
        assert_eq!(f(6), 1.0, "Stärke begrenzt");
        assert!((f(7) - std::f32::consts::FRAC_PI_2).abs() < 1e-6, "Winkel in Bogenmaß");
        let s = m.params_struct();
        assert!(s.find("color").unwrap() < s.find("center").unwrap() && s.find("center").unwrap() < s.find("amount").unwrap());
    }

    #[test]
    fn plugin_without_params_gets_placeholder() {
        let m = with("params", serde_json::json!([])).unwrap();
        assert!(m.params_struct().contains("_unused"));
        assert_eq!(m.params_size(), 16);
    }

    #[test]
    fn shader_source_wraps_plugin_code() {
        let m = Manifest::parse(VIGNETTE).unwrap();
        let src = shader_source(&m, "fn effect(uv: vec2<f32>) -> vec4<f32> { return sample_src(uv); }");
        assert!(src.contains("struct Params") && src.contains("fn meldori_fs"));
        let line = prelude_lines(&m);
        assert!(src.lines().nth(line - 1).unwrap().starts_with("fn effect"), "Plugin-Code beginnt in Zeile {line}");
    }
}
