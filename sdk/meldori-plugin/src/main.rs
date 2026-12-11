//! `meldori-plugin` – Werkzeug für Plugin-Entwickler (Meldori SDK).

use editor_plugin_api::{Manifest, PluginKind};
use editor_plugins::pack::{self, DeveloperKey, Trust};
use editor_plugins::{Origin, load_dir};
use editor_render::{Compositor, EffectProgram, Item, Layer};
use serde_json::json;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const HELP: &str = "\
meldori-plugin – Meldori SDK

Befehle:
  new <art> <id> [--name NAME] [--dir ORDNER]
                       Neues Plugin aus einer Vorlage anlegen (id z. B. dev.dein-name.mein-effekt)
                       Arten: effect, transition, generator (Shader)
                              audio-effect, wasm-generator (Rust → WebAssembly)
  build [ORDNER]       WASM-Plugin bauen (Rust) und nach plugin/plugin.wasm kopieren
  validate [ORDNER]    Manifest, Shader bzw. WASM-Modul prüfen
  preview [ORDNER] [-o DATEI] [--time S] [--set id=wert …]
                       Testbild (PNG) bzw. Testton (WAV) mit dem Plugin erzeugen
  pack [ORDNER] [-o DATEI.meldpack] [--sign] [--key DATEI]
                       Prüfen und als .meldpack packen
  keygen [--key DATEI] Entwickler-Schlüssel erzeugen (Standard: ~/.meldori/developer-key.json)
  sign DATEI.meldpack [--key DATEI]
                       Paket mit deinem Entwickler-Schlüssel signieren
  inspect DATEI.meldpack
                       Paket prüfen und Inhalt anzeigen
";

struct Args {
    positional: Vec<String>,
    flags: BTreeMap<String, Vec<String>>,
}

impl Args {
    fn parse(raw: impl Iterator<Item = String>) -> Result<Self, String> {
        let mut a = Args { positional: vec![], flags: BTreeMap::new() };
        let mut it = raw.peekable();
        while let Some(s) = it.next() {
            if let Some(name) = s.strip_prefix("--").or_else(|| s.strip_prefix('-').filter(|n| n.len() == 1)) {
                let name = if name == "o" { "out" } else { name };
                let takes_value = !matches!(name, "sign" | "help");
                let value = if takes_value { it.next().ok_or(format!("--{name} braucht einen Wert"))? } else { String::new() };
                a.flags.entry(name.to_string()).or_default().push(value);
            } else {
                a.positional.push(s);
            }
        }
        Ok(a)
    }
    fn flag(&self, name: &str) -> Option<&str> {
        self.flags.get(name).and_then(|v| v.last()).map(String::as_str)
    }
    fn has(&self, name: &str) -> bool {
        self.flags.contains_key(name)
    }
    fn dir(&self, i: usize) -> PathBuf {
        PathBuf::from(self.positional.get(i).map(String::as_str).unwrap_or("."))
    }
    /// Plugin-Ordner: bei Rust-Plugins liegt er in `plugin/` neben `Cargo.toml`.
    fn plugin_dir(&self, i: usize) -> PathBuf {
        let d = self.dir(i);
        if !d.join("manifest.json").exists() && d.join("plugin").join("manifest.json").exists() { d.join("plugin") } else { d }
    }
    fn key_path(&self) -> Result<PathBuf, String> {
        self.flag("key").map(PathBuf::from).or_else(pack::default_key_path).ok_or_else(|| "Kein Benutzerordner gefunden, bitte --key angeben".into())
    }
}

fn main() -> ExitCode {
    let mut raw = std::env::args().skip(1);
    let Some(cmd) = raw.next() else {
        print!("{HELP}");
        return ExitCode::SUCCESS;
    };
    let result = Args::parse(raw).and_then(|a| match cmd.as_str() {
        "new" => cmd_new(&a),
        "validate" => cmd_validate(&a),
        "preview" => cmd_preview(&a),
        "pack" => cmd_pack(&a),
        "keygen" => cmd_keygen(&a),
        "sign" => cmd_sign(&a),
        "inspect" => cmd_inspect(&a),
        "build" => cmd_build(&a),
        "help" | "--help" | "-h" => {
            print!("{HELP}");
            Ok(())
        }
        other => Err(format!("Unbekannter Befehl „{other}“\n\n{HELP}")),
    });
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("Fehler: {e}");
            ExitCode::FAILURE
        }
    }
}

// ---------------------------------------------------------------- new

fn label(de: &str, en: &str) -> serde_json::Value {
    json!({ "de": de, "en": en })
}

fn cmd_new(a: &Args) -> Result<(), String> {
    let [kind, id] = [0, 1].map(|i| a.positional.get(i).cloned());
    let (Some(kind), Some(id)) = (kind, id) else {
        return Err("Aufruf: meldori-plugin new <art> <id>  (effect, transition, generator, audio-effect, wasm-generator)".into());
    };
    if matches!(kind.as_str(), "audio-effect" | "audio" | "wasm-generator") {
        return new_rust(a, &kind, &id);
    }
    let slug = id.rsplit('.').next().unwrap_or(&id).to_string();
    let name = a.flag("name").map(str::to_string).unwrap_or_else(|| {
        let mut n = slug.replace('-', " ");
        n[..1].make_ascii_uppercase();
        n
    });
    let (kind_str, shader, category, params) = match kind.as_str() {
        "effect" | "video-effect" => (
            "video-effect",
            include_str!("../templates/effect.wgsl"),
            "color",
            json!([
                { "id": "amount", "type": "float", "min": 0, "max": 1, "default": 0.5, "label": label("Stärke", "Amount") },
                { "id": "color", "type": "color", "default": "#ff8ea8", "label": label("Farbe", "Color") }
            ]),
        ),
        "transition" => (
            "transition",
            include_str!("../templates/transition.wgsl"),
            "transition",
            json!([{ "id": "softness", "type": "float", "min": 0.01, "max": 1, "default": 0.2, "label": label("Weichheit", "Softness") }]),
        ),
        "generator" => (
            "generator",
            include_str!("../templates/generator.wgsl"),
            "generator",
            json!([
                { "id": "count", "type": "float", "min": 1, "max": 40, "default": 8, "label": label("Streifen", "Stripes") },
                { "id": "speed", "type": "float", "min": -2, "max": 2, "default": 0.2, "label": label("Tempo", "Speed") },
                { "id": "color", "type": "color", "default": "#aa8bff", "label": label("Farbe", "Color") },
                { "id": "background", "type": "color", "default": "#19152a", "label": label("Hintergrund", "Background") }
            ]),
        ),
        other => return Err(format!("Unbekannte Art „{other}“ (effect, transition, generator, audio-effect, wasm-generator)")),
    };
    let manifest = json!({
        "id": id,
        "name": { "de": name, "en": name },
        "version": "0.1.0",
        "apiVersion": 1,
        "kind": kind_str,
        "author": { "name": "Dein Name" },
        "license": "MIT",
        "category": category,
        "tags": [],
        "entry": { "shader": "shader.wgsl" },
        "passes": 1,
        "params": params
    });
    // Erst prüfen, ob die ID gültig ist, bevor etwas angelegt wird.
    Manifest::parse(&manifest.to_string()).map_err(|e| e.to_string())?;
    let dir = a.flag("dir").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(&slug));
    if dir.exists() && std::fs::read_dir(&dir).map_err(|e| e.to_string())?.next().is_some() {
        return Err(format!("Ordner {} ist nicht leer", dir.display()));
    }
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    std::fs::write(dir.join("manifest.json"), serde_json::to_string_pretty(&manifest).unwrap() + "\n").map_err(|e| e.to_string())?;
    std::fs::write(dir.join("shader.wgsl"), shader).map_err(|e| e.to_string())?;
    println!("Plugin angelegt in {}", dir.display());
    println!("Weiter: Ordner in Meldori als Entwickler-Ordner wählen (Plugins → Entwickler) und shader.wgsl bearbeiten.");
    Ok(())
}

// ---------------------------------------------------------------- validate

fn load(dir: &Path) -> Result<editor_plugins::Plugin, String> {
    load_dir(dir, Origin::Dev)
}

fn cmd_validate(a: &Args) -> Result<(), String> {
    let p = load(&a.plugin_dir(0))?;
    let m = &p.manifest;
    println!("OK: {} {} ({:?}, {} Parameter)", m.id, m.version, m.kind, m.params.len());
    Ok(())
}

// ---------------------------------------------------------------- preview

const W: u32 = 480;
const H: u32 = 270;

/// Buntes Testbild: Verlauf, Schachbrett und ein Kreis – zeigt Farbe, Kanten und Verläufe.
fn test_image(variant: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity((W * H * 4) as usize);
    for y in 0..H {
        for x in 0..W {
            let (u, v) = (x as f32 / W as f32, y as f32 / H as f32);
            let checker = ((x / 30) + (y / 30)) % 2 == 0;
            let (dx, dy) = (u - 0.5, (v - 0.5) * H as f32 / W as f32);
            let circle = (dx * dx + dy * dy).sqrt() < 0.18;
            let mut c = if variant == 0 { [u, v, 1.0 - u] } else { [1.0 - v, 0.55, u] };
            if checker {
                c = c.map(|k| k * 0.75);
            }
            if circle {
                c = if variant == 0 { [1.0, 0.9, 0.74] } else { [0.1, 0.08, 0.16] };
            }
            out.extend(c.map(|k| (k.clamp(0.0, 1.0) * 255.0) as u8));
            out.push(255);
        }
    }
    out
}

fn full() -> [[f32; 2]; 4] {
    [[0.0, 0.0], [W as f32, 0.0], [W as f32, H as f32], [0.0, H as f32]]
}

fn parse_sets(a: &Args, m: &Manifest) -> Result<BTreeMap<String, Vec<f64>>, String> {
    let mut values: BTreeMap<String, Vec<f64>> = m.params.iter().map(|s| (s.id.clone(), s.default_values())).collect();
    for s in a.flags.get("set").into_iter().flatten() {
        let (k, v) = s.split_once('=').ok_or(format!("--set erwartet id=wert, nicht „{s}“"))?;
        let spec = m.params.iter().find(|p| p.id == k).ok_or(format!("Unbekannter Parameter „{k}“"))?;
        let nums = if let Some(c) = editor_plugin_api::parse_color(v) {
            c.to_vec()
        } else if v == "true" || v == "false" {
            vec![if v == "true" { 1.0 } else { 0.0 }]
        } else {
            v.split(',').map(|n| n.trim().parse::<f64>().map_err(|_| format!("„{v}“ ist keine Zahl"))).collect::<Result<_, _>>()?
        };
        if nums.len() != spec.components() {
            return Err(format!("{k} braucht {} Wert(e)", spec.components()));
        }
        values.insert(k.to_string(), nums.into_iter().map(|n| spec.clamp(n)).collect());
    }
    Ok(values)
}

fn cmd_preview(a: &Args) -> Result<(), String> {
    let dir = a.plugin_dir(0);
    let p = load(&dir)?;
    let m = &p.manifest;
    let values = parse_sets(a, m)?;
    let time: f32 = a.flag("time").map(|t| t.parse().map_err(|_| "--time braucht Sekunden")).transpose()?.unwrap_or(1.0);
    if m.kind == PluginKind::AudioEffect {
        return preview_audio(&p, &values, &dir, a);
    }
    if let Some(module) = &p.wasm {
        let mut g = editor_wasm::WasmGenerator::new(module, m.param_count(), std::time::Duration::from_secs(5)).map_err(|e| e.to_string())?;
        let px = g.render(W, H, time, &m.flat_params(&values)).map_err(|e| e.to_string())?;
        let out = a.flag("out").map(PathBuf::from).unwrap_or_else(|| dir.join("preview.png"));
        write_strip(&out, &[px])?;
        println!("Vorschau gespeichert: {}", out.display());
        return Ok(());
    }
    let mut c = Compositor::new().map_err(|e| e.to_string())?;
    let key = p.cache_key();
    let program = || EffectProgram { key: &key, shader: &p.shader, passes: m.passes, params: m.pack_params(&values) };
    let (a_img, b_img, empty) = (test_image(0), test_image(1), vec![0u8; (W * H * 4) as usize]);
    let layer = |rgba, effects| Layer { rgba, width: W, height: H, corners: full(), opacity: 1.0, crop: editor_render::NO_CROP, effects, blend: 0, adjust: false };

    // Bilder nebeneinander: Effekt = vorher | nachher, Übergang = 0 % … 100 %, Generator = eins
    let frames: Vec<Vec<u8>> = match m.kind {
        PluginKind::AudioEffect => unreachable!(),
        PluginKind::Model => return Err("Modelle haben keine Vorschau".into()),
        PluginKind::VideoEffect => vec![
            c.compose(W, H, &[Item::Layer(layer(&a_img, vec![]))], time).map_err(|e| e.to_string())?,
            c.compose(W, H, &[Item::Layer(layer(&a_img, vec![program()]))], time).map_err(|e| e.to_string())?,
        ],
        PluginKind::Transition => [0.0, 0.25, 0.5, 0.75, 1.0]
            .iter()
            .map(|&progress| {
                let item = Item::Transition { a: Some(layer(&a_img, vec![])), b: Some(layer(&b_img, vec![])), program: program(), progress };
                c.compose(W, H, &[item], time).map_err(|e| e.to_string())
            })
            .collect::<Result<_, _>>()?,
        PluginKind::Generator => vec![c.compose(W, H, &[Item::Layer(layer(&empty, vec![program()]))], time).map_err(|e| e.to_string())?],
    };
    if let Some((_, err)) = c.rejected.first() {
        return Err(format!("Die Grafikkarte hat den Shader abgelehnt: {err}"));
    }
    let out = a.flag("out").map(PathBuf::from).unwrap_or_else(|| dir.join("preview.png"));
    write_strip(&out, &frames)?;
    println!("Vorschau gespeichert: {}", out.display());
    Ok(())
}

fn write_strip(path: &Path, frames: &[Vec<u8>]) -> Result<(), String> {
    let n = frames.len() as u32;
    let gap = 8;
    let width = W * n + gap * (n - 1);
    let mut img = vec![0u8; (width * H * 4) as usize];
    for (i, f) in frames.iter().enumerate() {
        let x0 = i as u32 * (W + gap);
        for y in 0..H {
            let src = &f[(y * W * 4) as usize..((y + 1) * W * 4) as usize];
            let dst = ((y * width + x0) * 4) as usize;
            img[dst..dst + src.len()].copy_from_slice(src);
        }
    }
    let file = std::fs::File::create(path).map_err(|e| e.to_string())?;
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), width, H);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header().and_then(|mut w| w.write_image_data(&img)).map_err(|e| e.to_string())
}

// ---------------------------------------------------------------- pack / sign

fn load_key(a: &Args) -> Result<DeveloperKey, String> {
    let path = a.key_path()?;
    DeveloperKey::load(&path).map_err(|e| format!("Schlüssel {}: {e}\nTipp: zuerst `meldori-plugin keygen` ausführen", path.display()))
}

fn cmd_pack(a: &Args) -> Result<(), String> {
    let dir = a.plugin_dir(0);
    let key = if a.has("sign") { Some(load_key(a)?) } else { None };
    let m = load(&dir)?.manifest;
    let out = a.flag("out").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(format!("{}-{}.{}", m.id, m.version, pack::EXTENSION)));
    pack::pack_dir(&dir, &out, key.as_ref()).map_err(|e| e.to_string())?;
    let size = std::fs::metadata(&out).map(|m| m.len()).unwrap_or(0);
    println!("Gepackt: {} ({:.1} KB{})", out.display(), size as f64 / 1024.0, if key.is_some() { ", signiert" } else { ", nicht signiert" });
    Ok(())
}

fn cmd_keygen(a: &Args) -> Result<(), String> {
    let path = a.key_path()?;
    if path.exists() {
        let k = load_key(a)?;
        println!("Schlüssel existiert schon: {}\nFingerabdruck: {}", path.display(), k.fingerprint());
        return Ok(());
    }
    let k = DeveloperKey::generate();
    k.save(&path).map_err(|e| e.to_string())?;
    println!("Neuer Entwickler-Schlüssel: {}\nFingerabdruck: {}", path.display(), k.fingerprint());
    println!("Wichtig: Diese Datei geheim halten und sichern – nie in ein Repository legen.");
    Ok(())
}

fn cmd_sign(a: &Args) -> Result<(), String> {
    let file = a.positional.first().ok_or("Aufruf: meldori-plugin sign DATEI.meldpack")?;
    let key = load_key(a)?;
    pack::sign_pack(Path::new(file), &key).map_err(|e| e.to_string())?;
    println!("Signiert mit {}", key.fingerprint());
    Ok(())
}

fn cmd_inspect(a: &Args) -> Result<(), String> {
    let file = a.positional.first().ok_or("Aufruf: meldori-plugin inspect DATEI.meldpack")?;
    let info = pack::inspect(Path::new(file), &std::env::temp_dir()).map_err(|e| e.to_string())?;
    let m = &info.manifest;
    println!("{} {} – {} ({:?})", m.id, m.version, m.display_name("de"), m.kind);
    println!("{} Dateien, {:.1} KB", info.files, info.size as f64 / 1024.0);
    match info.trust {
        Trust::Developer { fingerprint } => println!("Signiert vom Entwickler {fingerprint}"),
        _ => println!("Nicht signiert"),
    }
    Ok(())
}

// ---------------------------------------------------------------- Rust/WASM

/// Pfad zum Rust-SDK-Crate (aus dem Repository, in dem die CLI gebaut wurde).
fn sdk_crate_path() -> String {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("rust").join("meldori-plugin-sdk");
    std::fs::canonicalize(&p).unwrap_or(p).to_string_lossy().trim_start_matches(r"\\?\").replace('\\', "/")
}

fn new_rust(a: &Args, kind: &str, id: &str) -> Result<(), String> {
    let slug = id.rsplit('.').next().unwrap_or(id).to_string();
    let name = a.flag("name").map(str::to_string).unwrap_or_else(|| {
        let mut n = slug.replace('-', " ");
        n[..1].make_ascii_uppercase();
        n
    });
    let audio = kind != "wasm-generator";
    let (kind_str, code, category, params) = if audio {
        (
            "audio-effect",
            include_str!("../templates/audio.rs"),
            "audio",
            json!([
                { "id": "gain", "type": "float", "min": -24, "max": 12, "default": 0, "step": 0.5, "label": label("Lautstärke (dB)", "Gain (dB)") },
                { "id": "pan", "type": "float", "min": -1, "max": 1, "default": 0, "label": label("Panorama", "Pan") }
            ]),
        )
    } else {
        (
            "generator",
            include_str!("../templates/wasm-generator.rs"),
            "generator",
            json!([
                { "id": "rings", "type": "float", "min": 1, "max": 10, "default": 3, "label": label("Ringe", "Rings") },
                { "id": "color", "type": "color", "default": "#aa8bff", "label": label("Farbe", "Color") }
            ]),
        )
    };
    let manifest = json!({
        "id": id, "name": { "de": name, "en": name }, "version": "0.1.0", "apiVersion": 1, "kind": kind_str,
        "author": { "name": "Dein Name" }, "license": "MIT", "category": category, "tags": [],
        "entry": { "wasm": "plugin.wasm" }, "params": params
    });
    Manifest::parse(&manifest.to_string()).map_err(|e| e.to_string())?;
    let dir = a.flag("dir").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(&slug));
    if dir.exists() && std::fs::read_dir(&dir).map_err(|e| e.to_string())?.next().is_some() {
        return Err(format!("Ordner {} ist nicht leer", dir.display()));
    }
    let crate_name = format!("meldori-plugin-{slug}");
    let cargo = format!(
        "[package]\nname = \"{crate_name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\npublish = false\n\n[lib]\ncrate-type = [\"cdylib\"]\n\n\
         [dependencies]\nmeldori-plugin-sdk = {{ path = \"{}\" }}\n\n\
         [profile.release]\nopt-level = 3\nlto = true\ncodegen-units = 1\npanic = \"abort\"\nstrip = true\n\n\
         # Eigenständig, nicht Teil eines umgebenden Workspaces\n[workspace]\n",
        sdk_crate_path()
    );
    let w = |p: PathBuf, c: &str| std::fs::write(p, c).map_err(|e| e.to_string());
    std::fs::create_dir_all(dir.join("src")).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(dir.join("plugin")).map_err(|e| e.to_string())?;
    w(dir.join("Cargo.toml"), &cargo)?;
    w(dir.join("src").join("lib.rs"), code)?;
    w(dir.join(".gitignore"), "/target\n")?;
    w(dir.join("plugin").join("manifest.json"), &(serde_json::to_string_pretty(&manifest).unwrap() + "\n"))?;
    println!("Plugin angelegt in {}", dir.display());
    println!("Weiter: `meldori-plugin build {}` (einmalig vorher: rustup target add wasm32-unknown-unknown)", dir.display());
    println!("Als Entwickler-Ordner in Meldori: {}", dir.join("plugin").display());
    Ok(())
}

fn cmd_build(a: &Args) -> Result<(), String> {
    let dir = a.dir(0);
    let toml = std::fs::read_to_string(dir.join("Cargo.toml")).map_err(|_| format!("Keine Cargo.toml in {}", dir.display()))?;
    let name = toml
        .lines()
        .find_map(|l| l.trim().strip_prefix("name").map(|r| r.trim_start_matches([' ', '=']).trim().trim_matches('"').to_string()))
        .ok_or("Paketname in Cargo.toml nicht gefunden")?;
    let status = std::process::Command::new("cargo")
        .args(["build", "--release", "--target", "wasm32-unknown-unknown"])
        .current_dir(&dir)
        .status()
        .map_err(|e| format!("cargo nicht gefunden: {e}"))?;
    if !status.success() {
        return Err("Bauen fehlgeschlagen".into());
    }
    let wasm = dir.join("target").join("wasm32-unknown-unknown").join("release").join(format!("{}.wasm", name.replace('-', "_")));
    let dest = dir.join("plugin").join("plugin.wasm");
    std::fs::copy(&wasm, &dest).map_err(|e| format!("{}: {e}", wasm.display()))?;
    let p = load(&dir.join("plugin"))?;
    println!("OK: {} ({:.1} KB) → {}", p.manifest.id, std::fs::metadata(&dest).map(|m| m.len()).unwrap_or(0) as f64 / 1024.0, dest.display());
    Ok(())
}

/// Testton: Klicks (zeigen Hall/Echo), ein Akkord (zeigt Klangfarbe) und Rauschen, 4 s Stereo.
fn test_sound(rate: usize) -> Vec<f32> {
    let mut out = vec![0f32; rate * 4 * 2];
    let mut seed = 1u32;
    for i in 0..rate * 4 {
        let t = i as f32 / rate as f32;
        let mut v = 0.0;
        if (0.5..1.5).contains(&t) {
            let env = ((t - 0.5) * 20.0).min(1.0) * (1.5 - t).min(0.1) * 10.0;
            v += [220.0, 277.18, 329.63].iter().map(|f| (t * f * std::f32::consts::TAU).sin()).sum::<f32>() * 0.2 * env;
        }
        if (2.0..2.6).contains(&t) {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            v += ((seed >> 9) as f32 / (1u32 << 23) as f32 - 0.5) * 0.4;
        }
        if i == 0 || i == rate * 3 {
            v = 0.9;
        }
        out[i * 2] = v;
        out[i * 2 + 1] = v;
    }
    out
}

fn write_wav(path: &Path, samples: &[f32], rate: u32) -> Result<(), String> {
    let data: Vec<u8> = samples.iter().flat_map(|s| ((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes()).collect();
    let mut f = Vec::with_capacity(44 + data.len());
    f.extend_from_slice(b"RIFF");
    f.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
    f.extend_from_slice(b"WAVEfmt ");
    f.extend_from_slice(&16u32.to_le_bytes());
    f.extend_from_slice(&1u16.to_le_bytes());
    f.extend_from_slice(&2u16.to_le_bytes());
    f.extend_from_slice(&rate.to_le_bytes());
    f.extend_from_slice(&(rate * 4).to_le_bytes());
    f.extend_from_slice(&4u16.to_le_bytes());
    f.extend_from_slice(&16u16.to_le_bytes());
    f.extend_from_slice(b"data");
    f.extend_from_slice(&(data.len() as u32).to_le_bytes());
    f.extend_from_slice(&data);
    std::fs::write(path, f).map_err(|e| e.to_string())
}

fn preview_audio(p: &editor_plugins::Plugin, values: &BTreeMap<String, Vec<f64>>, dir: &Path, a: &Args) -> Result<(), String> {
    const RATE: u32 = 48_000;
    let module = p.wasm.as_ref().ok_or("Audio-Effekt ohne WASM-Modul")?;
    let mut fx = editor_wasm::AudioEffect::new(module, RATE, 2, 1024, p.manifest.param_count(), std::time::Duration::from_secs(1)).map_err(|e| e.to_string())?;
    let dry = test_sound(RATE as usize);
    let mut wet = dry.clone();
    let params = p.manifest.flat_params(values);
    let started = std::time::Instant::now();
    for block in wet.chunks_mut(2048) {
        fx.process(block, &params).map_err(|e| e.to_string())?;
    }
    let took = started.elapsed();
    let rms = |s: &[f32]| (s.iter().map(|x| x * x).sum::<f32>() / s.len() as f32).sqrt();
    let peak = |s: &[f32]| s.iter().fold(0f32, |m, x| m.max(x.abs()));
    let out = a.flag("out").map(PathBuf::from).unwrap_or_else(|| dir.join("preview.wav"));
    // Erst trocken, dann mit Effekt – so hört man den Unterschied direkt
    let mut both = dry.clone();
    both.extend_from_slice(&wet);
    write_wav(&out, &both, RATE)?;
    println!("Testton gespeichert: {} (erst ohne, dann mit Effekt)", out.display());
    println!("Pegel ohne: Spitze {:.2}, RMS {:.3}   mit: Spitze {:.2}, RMS {:.3}", peak(&dry), rms(&dry), peak(&wet), rms(&wet));
    println!("Rechenzeit: {:.1} ms für 4 s Ton ({:.0}× schneller als Echtzeit)", took.as_secs_f64() * 1000.0, 4.0 / took.as_secs_f64().max(1e-6));
    Ok(())
}
