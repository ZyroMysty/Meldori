//! Übersetzungen: dieselben Dateien wie die bisherige Oberfläche (`src/lib/i18n/*.json`).
//! Fehlende Schlüssel fallen auf Deutsch zurück, dann auf den Schlüssel selbst.

use std::collections::HashMap;
use std::sync::OnceLock;

static DE: OnceLock<HashMap<String, String>> = OnceLock::new();
static EN: OnceLock<HashMap<String, String>> = OnceLock::new();
/// 0 = noch nicht bestimmt, 1 = Deutsch, 2 = Englisch
static LANG: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

fn load(raw: &str) -> HashMap<String, String> {
    serde_json::from_str(raw).unwrap_or_default()
}

fn de() -> &'static HashMap<String, String> {
    DE.get_or_init(|| load(include_str!("../i18n/de.json")))
}

fn en() -> &'static HashMap<String, String> {
    EN.get_or_init(|| load(include_str!("../i18n/en.json")))
}

use std::sync::atomic::Ordering;

/// Sprache: gespeicherte Wahl, sonst wie bisher die Systemsprache (Deutsch → Deutsch, sonst Englisch).
pub fn english() -> bool {
    match LANG.load(Ordering::Relaxed) {
        1 => false,
        2 => true,
        _ => {
            let en = !sys_locale::get_locale()
                .unwrap_or_default()
                .to_lowercase()
                .starts_with("de");
            set_english(en);
            en
        }
    }
}

pub fn set_english(en: bool) {
    LANG.store(if en { 2 } else { 1 }, Ordering::Relaxed);
}

/// Gespeicherte Sprache übernehmen („de“/„en“)
pub fn init(saved: Option<&str>) {
    match saved {
        Some("de") => set_english(false),
        Some("en") => set_english(true),
        _ => {}
    }
}

pub fn t(key: &str) -> String {
    let primary = if english() { en() } else { de() };
    primary
        .get(key)
        .or_else(|| de().get(key))
        .cloned()
        .unwrap_or_else(|| key.to_string())
}
