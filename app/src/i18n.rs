//! Übersetzungen: dieselben Dateien wie die bisherige Oberfläche (`src/lib/i18n/*.json`).
//! Fehlende Schlüssel fallen auf Deutsch zurück, dann auf den Schlüssel selbst.

use std::collections::HashMap;
use std::sync::OnceLock;

static DE: OnceLock<HashMap<String, String>> = OnceLock::new();
static EN: OnceLock<HashMap<String, String>> = OnceLock::new();
static ENGLISH: OnceLock<bool> = OnceLock::new();

fn load(raw: &str) -> HashMap<String, String> {
    serde_json::from_str(raw).unwrap_or_default()
}

fn de() -> &'static HashMap<String, String> {
    DE.get_or_init(|| load(include_str!("../../src/lib/i18n/de.json")))
}

fn en() -> &'static HashMap<String, String> {
    EN.get_or_init(|| load(include_str!("../../src/lib/i18n/en.json")))
}

/// Sprache wie bisher: Systemsprache Deutsch → Deutsch, sonst Englisch.
pub fn english() -> bool {
    *ENGLISH.get_or_init(|| !sys_locale::get_locale().unwrap_or_default().to_lowercase().starts_with("de"))
}

pub fn t(key: &str) -> String {
    let primary = if english() { en() } else { de() };
    primary.get(key).or_else(|| de().get(key)).cloned().unwrap_or_else(|| key.to_string())
}
