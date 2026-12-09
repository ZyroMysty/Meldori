//! Export im Hintergrund. Fortschritt kommt als Ereignis „export-progress“ (höchstens ~10× pro
//! Sekunde), am Ende „export-done“ oder „export-error“.

use crate::editor::Editor;
use crate::plugins::Plugins;
use editor_core::time::Time;
use editor_export::{ExportError, ExportSettings, export, export_frame, size_for};
use serde::Serialize;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use tauri::{AppHandle, Emitter, State};

#[derive(Default)]
pub struct Exports {
    cancel: Mutex<Option<Arc<AtomicBool>>>,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct ExportFailed {
    message: String,
    cancelled: bool,
}

#[tauri::command]
pub fn export_start(settings: ExportSettings, app: AppHandle, editor: State<'_, Editor>, plugins: State<'_, Plugins>, exports: State<'_, Exports>) -> Result<(), String> {
    let mut slot = exports.cancel.lock().unwrap();
    if slot.is_some() {
        return Err("Es läuft schon ein Export".into());
    }
    let cancel = Arc::new(AtomicBool::new(false));
    *slot = Some(cancel.clone());
    // Momentaufnahme: Bearbeitungen während des Exports ändern das Ergebnis nicht
    let project = Arc::new(editor.project());
    let registry = plugins.registry.clone();
    std::thread::Builder::new()
        .name("export".into())
        .spawn(move || {
            let mut last = Instant::now() - std::time::Duration::from_secs(1);
            let result = export(project, registry, &settings, &cancel, |p| {
                if last.elapsed().as_millis() >= 100 || p.done == p.total {
                    last = Instant::now();
                    let _ = app.emit("export-progress", p.clone());
                }
            });
            match result {
                Ok(report) => {
                    let _ = app.emit("export-done", report);
                }
                Err(e) => {
                    let cancelled = matches!(e, ExportError::Cancelled);
                    let _ = app.emit("export-error", ExportFailed { message: e.to_string(), cancelled });
                }
            }
            let exports: State<Exports> = tauri::Manager::state(&app);
            *exports.cancel.lock().unwrap() = None;
        })
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
pub fn export_cancel(exports: State<'_, Exports>) {
    if let Some(c) = exports.cancel.lock().unwrap().as_ref() {
        c.store(true, Ordering::Relaxed);
    }
}

/// Einzelbild als PNG; `short_side` z. B. 1080.
#[tauri::command]
pub async fn export_frame_png(path: PathBuf, seconds: f64, short_side: u32, editor: State<'_, Editor>, plugins: State<'_, Plugins>) -> Result<(), String> {
    let project = Arc::new(editor.project());
    let registry = plugins.registry.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let (w, h) = size_for(&project, short_side);
        export_frame(project, registry, Time::from_seconds_f64(seconds), w, h, &path).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}
