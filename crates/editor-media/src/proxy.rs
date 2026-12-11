//! Proxy-Dateien: kleine Kopien großer Videos für eine flüssige Vorschau. Der Export nimmt
//! immer das Original. Der Name einer Proxy-Datei hängt an Pfad, Größe und Änderungszeit des
//! Originals; ändert sich das Original, gilt die alte Kopie nicht mehr.

use std::path::{Path, PathBuf};
use std::sync::RwLock;
use std::sync::atomic::{AtomicBool, Ordering};

static DIR: RwLock<Option<PathBuf>> = RwLock::new(None);
static ENABLED: AtomicBool = AtomicBool::new(true);

/// Ordner für Proxys festlegen (einmal beim Start).
pub fn configure(dir: PathBuf) {
    *DIR.write().unwrap() = Some(dir);
}

/// Vorschau nutzt vorhandene Proxys (Standard: ja).
pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
}

pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

fn fnv(bytes: &[u8], mut h: u64) -> u64 {
    for b in bytes {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// Wo die Proxy-Datei zu `src` liegt bzw. liegen würde.
pub fn path_for(src: &Path) -> Option<PathBuf> {
    let dir = DIR.read().unwrap().clone()?;
    let meta = std::fs::metadata(src).ok()?;
    let mtime = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
    let mut h = fnv(src.to_string_lossy().as_bytes(), 0xcbf29ce484222325);
    h = fnv(&meta.len().to_le_bytes(), h);
    h = fnv(&mtime.to_le_bytes(), h);
    let stem = src.file_stem().map(|s| s.to_string_lossy().chars().take(40).collect::<String>()).unwrap_or_default();
    Some(dir.join(format!("{stem}-{h:016x}.mp4")))
}

/// Fertige Proxy-Datei zu `src`, falls vorhanden.
pub fn existing(src: &Path) -> Option<PathBuf> {
    path_for(src).filter(|p| p.is_file())
}

/// Datei, die die Vorschau öffnen soll: Proxy (wenn eingeschaltet und vorhanden) oder das Original.
pub fn preview_path(src: &Path) -> PathBuf {
    if enabled() && let Some(p) = existing(src) {
        return p;
    }
    src.to_path_buf()
}
