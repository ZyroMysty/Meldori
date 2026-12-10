//! Geöffnetes Projekt: Bearbeitungen, Rückgängig, Speichern, Autosave, Vorschaubilder.

use crate::Host;
use editor_core::document::{Document, HistoryState};
use editor_core::file;
use editor_core::project::{Edit, Project};
use editor_media::probe::probe;
use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const AUTOSAVE_EVERY: Duration = Duration::from_secs(30);

pub struct Editor {
    pub doc: Mutex<Document>,
    file: Mutex<Option<PathBuf>>,
    thumbs: Mutex<HashMap<String, Vec<u8>>>,
    autosaved_revision: Mutex<u64>,
}

impl Default for Editor {
    fn default() -> Self {
        Self {
            doc: Mutex::new(Document::new(Project::new())),
            file: Mutex::new(None),
            thumbs: Mutex::default(),
            autosaved_revision: Mutex::new(0),
        }
    }
}

/// Alles, was die Oberfläche zum Zeichnen braucht.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectView {
    pub project: Project,
    pub history: HistoryState,
    pub file: Option<PathBuf>,
}

impl Editor {
    pub fn view(&self) -> ProjectView {
        let doc = self.doc.lock().unwrap();
        ProjectView {
            project: doc.project.clone(),
            history: doc.state(),
            file: self.file.lock().unwrap().clone(),
        }
    }

    fn replace(&self, doc: Document, file: Option<PathBuf>) {
        *self.doc.lock().unwrap() = doc;
        *self.file.lock().unwrap() = file;
        self.thumbs.lock().unwrap().clear();
    }

    pub fn project(&self) -> Project {
        self.doc.lock().unwrap().project.clone()
    }

    pub fn file(&self) -> Option<PathBuf> {
        self.file.lock().unwrap().clone()
    }
}

fn autosave_path(host: &Host) -> PathBuf {
    host.paths.data.join("autosave.meld")
}

/// Löscht die Wiederherstellungsdatei (nach Speichern, Öffnen, Neu und beim normalen Beenden).
pub fn clear_autosave(host: &Host) {
    let _ = std::fs::remove_file(autosave_path(host));
}

/// Speichert regelmäßig, falls sich seit dem letzten Autosave etwas geändert hat und ungespeichert ist.
pub fn start_autosave(host: Arc<Host>) {
    std::thread::spawn(move || {
        loop {
            // Abstand aus den Einstellungen (0 = aus; dann nur selten nachsehen, ob es wieder an ist)
            let every = host.settings.get().autosave_seconds;
            std::thread::sleep(if every == 0 {
                AUTOSAVE_EVERY
            } else {
                Duration::from_secs(every.max(5))
            });
            if every == 0 {
                continue;
            }
            let (project, state) = {
                let doc = host.editor.doc.lock().unwrap();
                (doc.project.clone(), doc.state())
            };
            let mut last = host.editor.autosaved_revision.lock().unwrap();
            if !state.dirty || state.revision == *last {
                continue;
            }
            match file::save(&project, &autosave_path(&host)) {
                Ok(()) => *last = state.revision,
                Err(e) => eprintln!("Autosave fehlgeschlagen: {e}"),
            }
        }
    });
}

impl Host {
    /// Nach einer Bearbeitung: Vorschau live aktualisieren.
    pub fn refresh_preview(&self) {
        self.playback.update(self.editor.project());
    }

    /// Nach Öffnen/Neu: Vorschau komplett neu aufbauen (andere Medien, Decoder freigeben).
    pub fn rebuild_preview(&self) {
        self.playback.reload(self.editor.project());
    }

    pub fn project_view(&self) -> ProjectView {
        self.editor.view()
    }

    /// Dateien prüfen und als Medien aufnehmen (blockiert, bis alle geprüft sind).
    pub fn import_media(&self, paths: Vec<PathBuf>) -> ImportResult {
        let probed: Vec<_> = paths
            .into_iter()
            .map(|p| {
                let r = probe(&p);
                (p, r)
            })
            .collect();
        let (mut imported, mut failed) = (vec![], vec![]);
        {
            let mut doc = self.editor.doc.lock().unwrap();
            for (path, r) in probed {
                match r {
                    Ok(info) => imported.push(doc.project.add_media(path, info).id.clone()),
                    Err(e) => failed.push(ImportFailure {
                        path,
                        error: e.to_string(),
                    }),
                }
            }
            if !imported.is_empty() {
                doc.touch();
            }
        }
        self.refresh_preview();
        ImportResult {
            view: self.editor.view(),
            imported,
            failed,
        }
    }

    pub fn edit(&self, edit: &Edit, group: Option<String>) -> Result<ProjectView, String> {
        self.editor
            .doc
            .lock()
            .unwrap()
            .edit_grouped(edit, group)
            .map_err(|e| e.to_string())?;
        self.refresh_preview();
        Ok(self.editor.view())
    }

    pub fn undo(&self) -> ProjectView {
        if self.editor.doc.lock().unwrap().undo() {
            self.refresh_preview();
        }
        self.editor.view()
    }

    pub fn redo(&self) -> ProjectView {
        if self.editor.doc.lock().unwrap().redo() {
            self.refresh_preview();
        }
        self.editor.view()
    }

    pub fn project_new(&self) -> ProjectView {
        self.editor.replace(Document::new(Project::new()), None);
        clear_autosave(self);
        self.rebuild_preview();
        self.editor.view()
    }

    pub fn project_open(&self, path: PathBuf) -> Result<ProjectView, String> {
        let project = file::load(&path).map_err(|e| e.to_string())?;
        self.editor.replace(Document::new(project), Some(path.clone()));
        self.remember_project(&path);
        clear_autosave(self);
        self.rebuild_preview();
        Ok(self.editor.view())
    }

    /// Speichert unter `path` oder (ohne Pfad) unter dem bisherigen Dateinamen.
    pub fn project_save(&self, path: Option<PathBuf>) -> Result<ProjectView, String> {
        let path = path
            .or_else(|| self.editor.file())
            .ok_or("Noch kein Dateiname")?;
        let path = if path.extension().is_none() {
            path.with_extension("meld")
        } else {
            path
        };
        {
            let mut doc = self.editor.doc.lock().unwrap();
            file::save(&doc.project, &path).map_err(|e| e.to_string())?;
            doc.mark_saved();
        }
        self.remember_project(&path);
        *self.editor.file.lock().unwrap() = Some(path);
        clear_autosave(self);
        Ok(self.editor.view())
    }

    /// Zuletzt geöffnete/gespeicherte Projekte, neueste zuerst (höchstens 8).
    pub fn recent_projects(&self) -> Vec<PathBuf> {
        std::fs::read(self.paths.data.join("recent.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    fn remember_project(&self, path: &std::path::Path) {
        let mut list = self.recent_projects();
        list.retain(|p| p != path);
        list.insert(0, path.to_path_buf());
        list.truncate(8);
        let _ = std::fs::create_dir_all(&self.paths.data);
        let _ = std::fs::write(self.paths.data.join("recent.json"), serde_json::to_vec_pretty(&list).unwrap_or_default());
    }

    /// Eintrag aus der Liste entfernen (z. B. Datei gibt es nicht mehr).
    pub fn forget_project(&self, path: &std::path::Path) {
        let mut list = self.recent_projects();
        list.retain(|p| p != path);
        let _ = std::fs::write(self.paths.data.join("recent.json"), serde_json::to_vec_pretty(&list).unwrap_or_default());
    }

    /// Projektformat ändern (Seitenverhältnis/Auflösung, Bildrate). Gehört nicht zur Rückgängig-Historie.
    pub fn project_set_format(
        &self,
        width: u32,
        height: u32,
        fps_num: u32,
        fps_den: u32,
    ) -> Result<ProjectView, String> {
        if !(16..=8192).contains(&width)
            || !(16..=8192).contains(&height)
            || fps_num == 0
            || fps_den == 0
        {
            return Err("Ungültiges Format".into());
        }
        {
            let mut doc = self.editor.doc.lock().unwrap();
            let s = &mut doc.project.settings;
            s.width = width & !1;
            s.height = height & !1;
            s.frame_rate = editor_core::time::FrameRate::new(fps_num, fps_den);
            doc.touch();
        }
        // Leinwandgröße ändert sich → Vorschau neu aufbauen
        self.rebuild_preview();
        Ok(self.editor.view())
    }

    /// Medium aus dem Projekt entfernen (nur wenn kein Clip es benutzt). Gehört nicht zur Rückgängig-Historie.
    pub fn media_remove(&self, id: &str) -> Result<ProjectView, String> {
        {
            let mut doc = self.editor.doc.lock().unwrap();
            doc.project.remove_media(id).map_err(|e| e.to_string())?;
            doc.touch();
        }
        Ok(self.editor.view())
    }

    /// Gibt es eine Wiederherstellungsdatei von einem Absturz?
    pub fn recovery_available(&self) -> bool {
        autosave_path(self).exists()
    }

    pub fn recovery_restore(&self) -> Result<ProjectView, String> {
        let project = file::load(&autosave_path(self)).map_err(|e| e.to_string())?;
        let mut doc = Document::new(project);
        doc.touch(); // wiederhergestellt = ungespeichert
        self.editor.replace(doc, None);
        clear_autosave(self);
        self.rebuild_preview();
        Ok(self.editor.view())
    }

    pub fn recovery_discard(&self) {
        clear_autosave(self);
    }

    /// JPEG-Vorschaubild (zwischengespeichert). Fehler bei reinen Audiodateien.
    pub fn media_thumbnail(&self, id: &str) -> Result<Vec<u8>, String> {
        if let Some(jpeg) = self.editor.thumbs.lock().unwrap().get(id) {
            return Ok(jpeg.clone());
        }
        let media = self
            .editor
            .project()
            .media(id)
            .cloned()
            .ok_or("Unbekanntes Medium")?;
        if media.missing {
            return Err("Datei fehlt".into());
        }
        let jpeg = editor_media::thumbnail::thumbnail_jpeg(
            Path::new(&media.path),
            media.info.duration,
            320,
            180,
        )
        .map_err(|e| e.to_string())?;
        self.editor
            .thumbs
            .lock()
            .unwrap()
            .insert(id.to_string(), jpeg.clone());
        Ok(jpeg)
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportFailure {
    pub path: PathBuf,
    pub error: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportResult {
    pub view: ProjectView,
    pub imported: Vec<String>,
    pub failed: Vec<ImportFailure>,
}
