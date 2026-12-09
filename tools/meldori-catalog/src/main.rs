//! `meldori-catalog` – Werkzeug für die Pflege des Plugin-Katalogs (Meldori Hub).
//!
//! Der private Katalog-Schlüssel liegt nur bei der Katalog-Betreiberin
//! (Standard: `~/.meldori/catalog-key.json`), nie im Repository.

use editor_catalog as cat;
use editor_plugins::pack::DeveloperKey;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const HELP: &str = "\
meldori-catalog – Pflege des Meldori-Plugin-Katalogs

  keygen                         Katalog-Schlüssel erzeugen (~/.meldori/catalog-key.json)
  pubkey                         Öffentlichen Schlüssel ausgeben (für die App)
  init <katalog>                 Leeren Katalog in einem Ordner anlegen
  add <katalog> <paket.meldpack> Paket prüfen, gegenzeichnen und aufnehmen
  revoke <katalog> <id> [version …] --reason TEXT
                                 Plugin oder Versionen sperren
  list <katalog>                 Index prüfen und anzeigen
Optionen: --key DATEI (anderer Schlüssel)
";

fn key_path(args: &[String]) -> Result<PathBuf, String> {
    if let Some(i) = args.iter().position(|a| a == "--key") {
        return args.get(i + 1).map(PathBuf::from).ok_or("--key braucht einen Pfad".into());
    }
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).ok_or("Kein Benutzerordner, bitte --key angeben")?;
    Ok(PathBuf::from(home).join(".meldori").join("catalog-key.json"))
}

fn load_key(args: &[String]) -> Result<DeveloperKey, String> {
    let p = key_path(args)?;
    DeveloperKey::load(&p).map_err(|e| format!("Katalog-Schlüssel {}: {e} (zuerst `meldori-catalog keygen`)", p.display()))
}

/// Positionsargumente ohne Optionen und ihre Werte.
fn positional(args: &[String]) -> Vec<String> {
    let mut out = vec![];
    let mut skip = false;
    for a in args {
        if skip {
            skip = false;
        } else if a == "--key" || a == "--reason" {
            skip = true;
        } else {
            out.push(a.clone());
        }
    }
    out
}

fn run(args: Vec<String>) -> Result<(), String> {
    let pos = positional(&args);
    let need = |i: usize, what: &str| pos.get(i).cloned().ok_or(format!("{what} fehlt\n\n{HELP}"));
    match pos.first().map(String::as_str) {
        Some("keygen") => {
            let p = key_path(&args)?;
            if p.exists() {
                return Err(format!("Schlüssel existiert schon: {}", p.display()));
            }
            let k = DeveloperKey::generate();
            k.save(&p).map_err(|e| e.to_string())?;
            println!("Katalog-Schlüssel: {}\nÖffentlich: {}\nFingerabdruck: {}", p.display(), k.public_hex(), k.fingerprint());
            println!("Wichtig: sicher aufbewahren und sichern. Wer ihn hat, kann Plugins als geprüft ausgeben.");
        }
        Some("pubkey") => println!("{}", load_key(&args)?.public_hex()),
        Some("init") => {
            let dir = PathBuf::from(need(1, "Katalog-Ordner")?);
            cat::init(&dir, &load_key(&args)?).map_err(|e| e.to_string())?;
            println!("Leerer Katalog angelegt: {}", dir.display());
        }
        Some("add") => {
            let dir = PathBuf::from(need(1, "Katalog-Ordner")?);
            let file = PathBuf::from(need(2, "Paket")?);
            let e = cat::add(&dir, &file, &load_key(&args)?).map_err(|e| e.to_string())?;
            println!("Aufgenommen: {} {} von {} (Schlüssel {})", e.id, e.latest, e.author, e.developer);
        }
        Some("revoke") => {
            let dir = PathBuf::from(need(1, "Katalog-Ordner")?);
            let id = need(2, "Plugin-ID")?;
            let reason = args.iter().position(|a| a == "--reason").and_then(|i| args.get(i + 1)).ok_or("--reason fehlt")?;
            cat::revoke(&dir, &id, pos[3..].to_vec(), reason, &load_key(&args)?).map_err(|e| e.to_string())?;
            println!("Gesperrt: {id}");
        }
        Some("list") => list(Path::new(&need(1, "Katalog-Ordner")?), &args)?,
        _ => print!("{HELP}"),
    }
    Ok(())
}

fn list(dir: &Path, args: &[String]) -> Result<(), String> {
    let key = load_key(args)?.public_hex();
    let loaded = cat::load(&dir.to_string_lossy(), &[key]).map_err(|e| e.to_string())?;
    let idx = loaded.index;
    println!("Katalog vom {} – Signatur gültig, {} Plugins", idx.generated, idx.plugins.len());
    for e in &idx.plugins {
        let versions: Vec<_> = e.versions.iter().map(|v| v.version.as_str()).collect();
        println!("  {} ({:?}) {} – {}", e.id, e.kind, versions.join(", "), e.author);
    }
    for r in &idx.revoked {
        println!("  GESPERRT {} {:?}: {}", r.id, r.versions, r.reason);
    }
    Ok(())
}

fn main() -> ExitCode {
    match run(std::env::args().skip(1).collect()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("Fehler: {e}");
            ExitCode::FAILURE
        }
    }
}
