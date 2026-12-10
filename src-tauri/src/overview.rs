//! Filmstreifen und Wellenform für die Timeline, mit Zwischenspeicher im Cache-Ordner.
//! Schlüssel = Pfad + Größe + Änderungszeit; ändert sich die Datei, wird neu berechnet.

use crate::editor::Editor;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use tauri::ipc::Response;
use tauri::{AppHandle, Manager, State};

const CACHE_LIMIT: u64 = 500 * 1024 * 1024;
const STRIP_HEIGHT: u32 = 54;
/// Erhöhen, wenn sich das Format ändert (alte Einträge werden dann nicht mehr benutzt).
const FORMAT: u32 = 1;

fn cache_file(app: &AppHandle, path: &Path, kind: &str) -> Option<PathBuf> {
    let meta = std::fs::metadata(path).ok()?;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (path, meta.len(), meta.modified().ok(), FORMAT, kind).hash(&mut h);
    let dir = app.path().app_cache_dir().ok()?.join("overview");
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir.join(format!("{:016x}.{kind}", h.finish())))
}

/// Cache klein halten: älteste Dateien löschen, bis die Grenze unterschritten ist.
fn trim_cache(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut files: Vec<_> = entries.flatten().filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.metadata().ok()?.len(), e.path()))).collect();
    let mut total: u64 = files.iter().map(|f| f.1).sum();
    files.sort();
    for (_, len, p) in files {
        if total <= CACHE_LIMIT {
            break;
        }
        if std::fs::remove_file(&p).is_ok() {
            total -= len;
        }
    }
}

async fn cached(app: AppHandle, editor: &Editor, id: &str, kind: &'static str, make: fn(&Path, editor_core::time::Time) -> Result<Vec<u8>, String>) -> Result<Response, String> {
    let media = editor.project().media(id).cloned().ok_or("Unbekanntes Medium")?;
    if media.missing {
        return Err("Datei fehlt".into());
    }
    let bytes = tauri::async_runtime::spawn_blocking(move || {
        let file = cache_file(&app, &media.path, kind);
        if let Some(b) = file.as_ref().and_then(|f| std::fs::read(f).ok()) {
            return Ok(b);
        }
        let b = make(&media.path, media.info.duration)?;
        if let Some(f) = file {
            let _ = std::fs::write(&f, &b);
            if let Some(d) = f.parent() {
                trim_cache(d);
            }
        }
        Ok::<_, String>(b)
    })
    .await
    .map_err(|e| e.to_string())??;
    Ok(Response::new(bytes))
}

/// Filmstreifen: `[Anzahl u32][Breite u32][Höhe u32][Zeiten f32 × Anzahl][JPEG]` (Little Endian).
#[tauri::command]
pub async fn media_filmstrip(id: String, app: AppHandle, editor: State<'_, Editor>) -> Result<Response, String> {
    cached(app, &editor, &id, "strip", |path, duration| {
        let fs = editor_media::overview::filmstrip(path, duration, STRIP_HEIGHT).map_err(|e| e.to_string())?;
        let mut out = Vec::with_capacity(12 + fs.times.len() * 4 + fs.jpeg.len());
        for v in [fs.times.len() as u32, fs.width, fs.height] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        for t in &fs.times {
            out.extend_from_slice(&t.to_le_bytes());
        }
        out.extend_from_slice(&fs.jpeg);
        Ok(out)
    })
    .await
}

/// Wellenform: Spitzenwerte 0–255, [`editor_media::overview::PEAKS_PER_SECOND`] pro Sekunde.
#[tauri::command]
pub async fn media_waveform(id: String, app: AppHandle, editor: State<'_, Editor>) -> Result<Response, String> {
    cached(app, &editor, &id, "wave", |path, _| editor_media::overview::waveform(path).map_err(|e| e.to_string())).await
}
