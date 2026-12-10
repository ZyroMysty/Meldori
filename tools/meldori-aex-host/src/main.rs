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
        (Some("serve"), Some(path)) => serve(path),
        _ => Err("Aufruf: meldori-aex-host describe|render|serve <plugin.aex> [ausgabe.png]".into()),
    };
    if let Err(e) = res {
        eprintln!("Fehler: {e}");
        std::process::exit(1);
    }
}

/// Dauerbetrieb für Meldori. Anfrage über stdin (Little Endian):
/// u32 Breite, u32 Höhe, i32 Bild (Zeit in 1/30 s), u32 Anzahl Werte, je Wert: u32 Regler, u32 n, n×f64;
/// danach Breite×Höhe×4 Byte RGBA. Antwort: u32 Status (0 = gut), danach RGBA bzw. u32 Länge + Fehlertext.
fn serve(path: &str) -> Result<(), String> {
    use std::io::{Read, Write};
    let mut p = host::Plugin::load(path)?;
    let (mut inp, mut out) = (std::io::stdin().lock(), std::io::stdout().lock());
    let mut u32r = |r: &mut dyn Read| -> Option<u32> {
        let mut b = [0u8; 4];
        r.read_exact(&mut b).ok().map(|_| u32::from_le_bytes(b))
    };
    loop {
        let Some(w) = u32r(&mut inp) else { return Ok(()) };
        let h = u32r(&mut inp).ok_or("Abbruch")?;
        let frame = u32r(&mut inp).ok_or("Abbruch")? as i32;
        let n = u32r(&mut inp).ok_or("Abbruch")?;
        let mut values = vec![];
        for _ in 0..n {
            let idx = u32r(&mut inp).ok_or("Abbruch")? as usize;
            let k = u32r(&mut inp).ok_or("Abbruch")?;
            let mut v = vec![];
            for _ in 0..k {
                let mut b = [0u8; 8];
                inp.read_exact(&mut b).map_err(|e| e.to_string())?;
                v.push(f64::from_le_bytes(b));
            }
            values.push((idx, v));
        }
        let mut rgba = vec![0u8; w as usize * h as usize * 4];
        inp.read_exact(&mut rgba).map_err(|e| e.to_string())?;
        p.set_values(&values, w as i32, h as i32);
        match p.render(&rgba, w as i32, h as i32, frame) {
            Ok(img) => {
                out.write_all(&0u32.to_le_bytes()).and_then(|_| out.write_all(&img)).map_err(|e| e.to_string())?;
            }
            Err(e) => {
                out.write_all(&1u32.to_le_bytes()).map_err(|e| e.to_string())?;
                out.write_all(&(e.len() as u32).to_le_bytes()).and_then(|_| out.write_all(e.as_bytes())).map_err(|e| e.to_string())?;
            }
        }
        out.flush().map_err(|e| e.to_string())?;
    }
}
