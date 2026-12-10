//! Experimenteller Hilfsprozess: lädt ein After-Effects-Effekt-Plugin (.aex) und spricht es über
//! dessen Plug-in-Schnittstelle an. Die Strukturen sind anhand der öffentlichen Dokumentation
//! nachgebaut (keine Adobe-SDK-Dateien). Läuft als eigener Prozess, damit ein Absturz des Plugins
//! Meldori nicht mitreißt.
//!
//! Aufruf: `meldori-aex-host describe <plugin.aex>` → JSON mit Name und Reglern.

mod host;
mod stubs {
    include!(concat!(env!("OUT_DIR"), "/stubs.rs"));
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let res = match (args.get(1).map(String::as_str), args.get(2)) {
        (Some("describe"), Some(path)) => host::Plugin::load(path).map(|p| println!("{}", serde_json::to_string_pretty(&p.describe()).unwrap())),
        (Some("render"), Some(path)) => (|| {
            let out = args.get(3).ok_or("Ausgabedatei fehlt")?;
            let (w, h) = (960, 540);
            // Eingang: dunkelgrauer Hintergrund
            let input: Vec<u8> = (0..w * h).flat_map(|_| [40u8, 40, 48, 255]).collect();
            let mut p = host::Plugin::load(path)?;
            let img = p.render(&input, w, h, 0)?;
            image::save_buffer(out, &img, w as u32, h as u32, image::ColorType::Rgba8).map_err(|e| e.to_string())
        })(),
        _ => Err("Aufruf: meldori-aex-host describe|render <plugin.aex> [ausgabe.png]".into()),
    };
    if let Err(e) = res {
        eprintln!("Fehler: {e}");
        std::process::exit(1);
    }
}
