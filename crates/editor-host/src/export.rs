//! Export im Hintergrund. Fortschritt kommt als Ereignis „export-progress“ (höchstens ~10× pro
//! Sekunde), am Ende „export-done“ oder „export-error“.

use crate::Host;
use editor_core::time::Time;
use editor_export::{ExportError, ExportSettings, export, export_frame, size_for};
use serde::Serialize;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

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

impl Host {
    pub fn export_start(self: &Arc<Self>, settings: ExportSettings) -> Result<(), String> {
        // Momentaufnahme: Bearbeitungen während des Exports ändern das Ergebnis nicht
        self.export_project(Arc::new(self.editor.project()), settings)
    }

    /// Wie [`Self::export_start`], aber mit einem festen Projektstand (Warteschlange).
    pub fn export_project(self: &Arc<Self>, project: Arc<editor_core::project::Project>, settings: ExportSettings) -> Result<(), String> {
        let mut slot = self.exports.cancel.lock().unwrap();
        if slot.is_some() {
            return Err("Es läuft schon ein Export".into());
        }
        let cancel = Arc::new(AtomicBool::new(false));
        *slot = Some(cancel.clone());
        let registry = self.plugins.registry.clone();
        let host = self.clone();
        std::thread::Builder::new()
            .name("export".into())
            .spawn(move || {
                let mut last = Instant::now() - std::time::Duration::from_secs(1);
                let result = export(project, registry, &settings, &cancel, |p| {
                    if last.elapsed().as_millis() >= 100 || p.done == p.total {
                        last = Instant::now();
                        host.emit("export-progress", p.clone());
                    }
                });
                match result {
                    Ok(report) => host.emit("export-done", report),
                    Err(e) => {
                        let cancelled = matches!(e, ExportError::Cancelled);
                        host.emit(
                            "export-error",
                            ExportFailed {
                                message: e.to_string(),
                                cancelled,
                            },
                        );
                    }
                }
                *host.exports.cancel.lock().unwrap() = None;
            })
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn export_cancel(&self) {
        if let Some(c) = self.exports.cancel.lock().unwrap().as_ref() {
            c.store(true, Ordering::Relaxed);
        }
    }

    /// Läuft gerade ein Export?
    pub fn export_running(&self) -> bool {
        self.exports.cancel.lock().unwrap().is_some()
    }

    /// Einzelbild als PNG; `short_side` z. B. 1080 (blockiert).
    pub fn export_frame_png(
        &self,
        path: &Path,
        seconds: f64,
        short_side: u32,
    ) -> Result<(), String> {
        let project = Arc::new(self.editor.project());
        let (w, h) = size_for(&project, short_side);
        export_frame(
            project,
            self.plugins.registry.clone(),
            Time::from_seconds_f64(seconds),
            w,
            h,
            path,
        )
        .map_err(|e| e.to_string())
    }

    /// Bild der Timeline als RGBA (Breite, Höhe), kürzere Seite `short_side`.
    pub fn frame_rgba(&self, seconds: f64, short_side: u32) -> Result<(Vec<u8>, u32, u32), String> {
        let project = Arc::new(self.editor.project());
        let (w, h) = size_for(&project, short_side);
        editor_export::render_frame(project, self.plugins.registry.clone(), Time::from_seconds_f64(seconds), w, h).map_err(|e| e.to_string())
    }
}
