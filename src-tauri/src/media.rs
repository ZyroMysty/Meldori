//! Medienpool (Phase 1: nur im Speicher; ab Phase 2 Teil des Projektmodells).

use editor_media::probe::{MediaInfo, probe};
use serde::Serialize;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use tauri::State;
use tauri::ipc::Response;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaAsset {
    pub id: String,
    pub path: PathBuf,
    pub name: String,
    pub info: MediaInfo,
}

#[derive(Default)]
pub struct MediaPool {
    next_id: AtomicU64,
    assets: Mutex<Vec<MediaAsset>>,
    thumbs: Mutex<HashMap<String, Vec<u8>>>,
}

impl MediaPool {
    pub fn get(&self, id: &str) -> Option<MediaAsset> {
        self.assets.lock().unwrap().iter().find(|a| a.id == id).cloned()
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportFailure {
    path: PathBuf,
    error: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportResult {
    imported: Vec<MediaAsset>,
    failed: Vec<ImportFailure>,
}

#[tauri::command]
pub async fn import_media(paths: Vec<PathBuf>, pool: State<'_, MediaPool>) -> Result<ImportResult, String> {
    let probed = tauri::async_runtime::spawn_blocking(move || {
        paths.into_iter().map(|p| { let r = probe(&p); (p, r) }).collect::<Vec<_>>()
    })
    .await
    .map_err(|e| e.to_string())?;

    let mut result = ImportResult { imported: vec![], failed: vec![] };
    let mut assets = pool.assets.lock().unwrap();
    for (path, r) in probed {
        match r {
            Ok(info) if assets.iter().any(|a| a.path == path) => {
                let _ = info; // schon im Pool → nicht doppelt anlegen
            }
            Ok(info) => {
                let id = format!("m{}", pool.next_id.fetch_add(1, Ordering::Relaxed) + 1);
                let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let asset = MediaAsset { id, path, name, info };
                assets.push(asset.clone());
                result.imported.push(asset);
            }
            Err(e) => result.failed.push(ImportFailure { path, error: e.to_string() }),
        }
    }
    Ok(result)
}

/// JPEG-Vorschaubild (wird zwischengespeichert). Fehler bei reinen Audiodateien.
#[tauri::command]
pub async fn media_thumbnail(id: String, pool: State<'_, MediaPool>) -> Result<Response, String> {
    if let Some(jpeg) = pool.thumbs.lock().unwrap().get(&id) {
        return Ok(Response::new(jpeg.clone()));
    }
    let asset = pool.get(&id).ok_or("Unbekanntes Medium")?;
    let jpeg = tauri::async_runtime::spawn_blocking(move || {
        editor_media::thumbnail::thumbnail_jpeg(&asset.path, asset.info.duration, 320, 180)
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())?;
    pool.thumbs.lock().unwrap().insert(id, jpeg.clone());
    Ok(Response::new(jpeg))
}
