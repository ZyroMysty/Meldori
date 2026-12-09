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
  new <effect|transition|generator> <id> [--name NAME] [--dir ORDNER]
                       Neues Plugin aus einer Vorlage anlegen (id z. B. dev.dein-name.mein-effekt)
  validate [ORDNER]    Manifest und Shader prüfen
  preview [ORDNER] [-o BILD.png] [--time S] [--set id=wert …]
                       Testbild mit dem Plugin rendern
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
        return Err("Aufruf: meldori-plugin new <effect|transition|generator> <id>".into());
    };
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
        other => return Err(format!("Unbekannte Art „{other}“ (effect, transition oder generator)")),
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
    let p = load(&a.dir(0))?;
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
    let dir = a.dir(0);
    let p = load(&dir)?;
    let m = &p.manifest;
    let values = parse_sets(a, m)?;
    let time: f32 = a.flag("time").map(|t| t.parse().map_err(|_| "--time braucht Sekunden")).transpose()?.unwrap_or(1.0);
    let mut c = Compositor::new().map_err(|e| e.to_string())?;
    let key = p.cache_key();
    let program = || EffectProgram { key: &key, shader: &p.shader, passes: m.passes, params: m.pack_params(&values) };
    let (a_img, b_img, empty) = (test_image(0), test_image(1), vec![0u8; (W * H * 4) as usize]);
    let layer = |rgba, effects| Layer { rgba, width: W, height: H, corners: full(), opacity: 1.0, effects };

    // Bilder nebeneinander: Effekt = vorher | nachher, Übergang = 0 % … 100 %, Generator = eins
    let frames: Vec<Vec<u8>> = match m.kind {
        PluginKind::AudioEffect => return preview_audio(&p, &values, &dir, a),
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
    let dir = a.dir(0);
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

fn preview_audio(_p: &editor_plugins::Plugin, _values: &BTreeMap<String, Vec<f64>>, _dir: &Path, _a: &Args) -> Result<(), String> {
    Err("Audio-Vorschau folgt".into())
}
