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
    match (args.get(1).map(String::as_str), args.get(2)) {
        (Some("describe"), Some(path)) => match host::describe(path) {
            Ok(v) => println!("{}", serde_json::to_string_pretty(&v).unwrap()),
            Err(e) => {
                eprintln!("Fehler: {e}");
                std::process::exit(1);
            }
        },
        _ => {
            eprintln!("Aufruf: meldori-aex-host describe <plugin.aex>");
            std::process::exit(2);
        }
    }
}
