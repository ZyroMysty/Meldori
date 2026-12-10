//! Geöffnetes Projekt: Bearbeitungen, Rückgängig, Speichern, Autosave, Vorschaubilder.

use crate::playback::Playback;
use editor_core::document::{Document, HistoryState};
use editor_core::file;
use editor_core::project::{Edit, Project};
use editor_media::probe::probe;
use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;
use tauri::ipc::Response;
use tauri::{AppHandle, Manager, State};

const AUTOSAVE_EVERY: Duration = Duration::from_secs(30);

pub struct Editor {
    pub(crate) doc: Mutex<Document>,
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
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectView {
    project: Project,
    history: HistoryState,
    file: Option<PathBuf>,
}

impl Editor {
    fn view(&self) -> ProjectView {
        let doc = self.doc.lock().unwrap();
        ProjectView { project: doc.project.clone(), history: doc.state(), file: self.file.lock().unwrap().clone() }
    }

    fn replace(&self, doc: Document, file: Option<PathBuf>) {
        *self.doc.lock().unwrap() = doc;
        *self.file.lock().unwrap() = file;
        self.thumbs.lock().unwrap().clear();
    }

    pub fn project(&self) -> Project {
        self.doc.lock().unwrap().project.clone()
    }
}

fn autosave_path(app: &AppHandle) -> Option<PathBuf> {
    let dir = app.path().app_data_dir().ok()?;
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir.join("autosave.meld"))
}

/// Löscht die Wiederherstellungsdatei (nach Speichern, Öffnen, Neu und beim normalen Beenden).
pub fn clear_autosave(app: &AppHandle) {
    if let Some(p) = autosave_path(app) {
        let _ = std::fs::remove_file(p);
    }
}

/// Speichert alle 30 s, falls sich seit dem letzten Autosave etwas geändert hat und ungespeichert ist.
pub fn start_autosave(app: AppHandle) {
    std::thread::spawn(move || loop {
        // Abstand aus den Einstellungen (0 = aus; dann nur selten nachsehen, ob es wieder an ist)
        let every = app.state::<crate::settings::Settings>().get().autosave_seconds;
        std::thread::sleep(if every == 0 { AUTOSAVE_EVERY } else { Duration::from_secs(every.max(5)) });
        if every == 0 {
            continue;
        }
        let editor = app.state::<Editor>();
        let (project, state) = {
            let doc = editor.doc.lock().unwrap();
            (doc.project.clone(), doc.state())
        };
        let mut last = editor.autosaved_revision.lock().unwrap();
        if !state.dirty || state.revision == *last {
            continue;
        }
        if let Some(path) = autosave_path(&app) {
            match file::save(&project, &path) {
                Ok(()) => *last = state.revision,
                Err(e) => eprintln!("Autosave fehlgeschlagen: {e}"),
            }
        }
    });
}

/// Nach einer Bearbeitung: Vorschau live aktualisieren.
fn refresh(app: &AppHandle, editor: &Editor) {
    app.state::<Playback>().update(editor.project());
}

/// Nach Öffnen/Neu: Vorschau komplett neu aufbauen (andere Medien, Decoder freigeben).
fn rebuild(app: &AppHandle, editor: &Editor) {
    app.state::<Playback>().reload(editor.project());
}

#[tauri::command]
pub fn project_get(editor: State<'_, Editor>) -> ProjectView {
    editor.view()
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
    view: ProjectView,
    imported: Vec<String>,
    failed: Vec<ImportFailure>,
}

#[tauri::command]
pub async fn import_media(paths: Vec<PathBuf>, app: AppHandle, editor: State<'_, Editor>) -> Result<ImportResult, String> {
    let probed = tauri::async_runtime::spawn_blocking(move || {
        paths.into_iter().map(|p| { let r = probe(&p); (p, r) }).collect::<Vec<_>>()
    })
    .await
    .map_err(|e| e.to_string())?;
    let (mut imported, mut failed) = (vec![], vec![]);
    {
        let mut doc = editor.doc.lock().unwrap();
        for (path, r) in probed {
            match r {
                Ok(info) => imported.push(doc.project.add_media(path, info).id.clone()),
                Err(e) => failed.push(ImportFailure { path, error: e.to_string() }),
            }
        }
        if !imported.is_empty() {
            doc.touch();
        }
    }
    refresh(&app, &editor);
    Ok(ImportResult { view: editor.view(), imported, failed })
}

#[tauri::command]
pub fn edit(edit: Edit, group: Option<String>, app: AppHandle, editor: State<'_, Editor>) -> Result<ProjectView, String> {
    editor.doc.lock().unwrap().edit_grouped(&edit, group).map_err(|e| e.to_string())?;
    refresh(&app, &editor);
    Ok(editor.view())
}

#[tauri::command]
pub fn undo(app: AppHandle, editor: State<'_, Editor>) -> ProjectView {
    if editor.doc.lock().unwrap().undo() {
        refresh(&app, &editor);
    }
    editor.view()
}

#[tauri::command]
pub fn redo(app: AppHandle, editor: State<'_, Editor>) -> ProjectView {
    if editor.doc.lock().unwrap().redo() {
        refresh(&app, &editor);
    }
    editor.view()
}

#[tauri::command]
pub fn project_new(app: AppHandle, editor: State<'_, Editor>) -> ProjectView {
    editor.replace(Document::new(Project::new()), None);
    clear_autosave(&app);
    rebuild(&app, &editor);
    editor.view()
}

#[tauri::command]
pub fn project_open(path: PathBuf, app: AppHandle, editor: State<'_, Editor>) -> Result<ProjectView, String> {
    let project = file::load(&path).map_err(|e| e.to_string())?;
    editor.replace(Document::new(project), Some(path));
    clear_autosave(&app);
    rebuild(&app, &editor);
    Ok(editor.view())
}

/// Speichert unter `path` oder (ohne Pfad) unter dem bisherigen Dateinamen.
#[tauri::command]
pub fn project_save(path: Option<PathBuf>, app: AppHandle, editor: State<'_, Editor>) -> Result<ProjectView, String> {
    let path = path.or_else(|| editor.file.lock().unwrap().clone()).ok_or("Noch kein Dateiname")?;
    let path = if path.extension().is_none() { path.with_extension("meld") } else { path };
    {
        let mut doc = editor.doc.lock().unwrap();
        file::save(&doc.project, &path).map_err(|e| e.to_string())?;
        doc.mark_saved();
    }
    *editor.file.lock().unwrap() = Some(path);
    clear_autosave(&app);
    Ok(editor.view())
}

/// Projektformat ändern (Seitenverhältnis/Auflösung, Bildrate). Gehört nicht zur Rückgängig-Historie.
#[tauri::command]
pub fn project_set_format(width: u32, height: u32, fps_num: u32, fps_den: u32, app: AppHandle, editor: State<'_, Editor>) -> Result<ProjectView, String> {
    if !(16..=8192).contains(&width) || !(16..=8192).contains(&height) || fps_num == 0 || fps_den == 0 {
        return Err("Ungültiges Format".into());
    }
    {
        let mut doc = editor.doc.lock().unwrap();
        let s = &mut doc.project.settings;
        s.width = width & !1;
        s.height = height & !1;
        s.frame_rate = editor_core::time::FrameRate::new(fps_num, fps_den);
        doc.touch();
    }
    // Leinwandgröße ändert sich → Vorschau neu aufbauen
    rebuild(&app, &editor);
    Ok(editor.view())
}

/// Medium aus dem Projekt entfernen (nur wenn kein Clip es benutzt). Gehört nicht zur Rückgängig-Historie.
#[tauri::command]
pub fn media_remove(id: String, editor: State<'_, Editor>) -> Result<ProjectView, String> {
    {
        let mut doc = editor.doc.lock().unwrap();
        doc.project.remove_media(&id).map_err(|e| e.to_string())?;
        doc.touch();
    }
    Ok(editor.view())
}

/// Gibt es eine Wiederherstellungsdatei von einem Absturz?
#[tauri::command]
pub fn recovery_available(app: AppHandle) -> bool {
    autosave_path(&app).is_some_and(|p| p.exists())
}

#[tauri::command]
pub fn recovery_restore(app: AppHandle, editor: State<'_, Editor>) -> Result<ProjectView, String> {
    let path = autosave_path(&app).ok_or("Kein App-Ordner")?;
    let project = file::load(&path).map_err(|e| e.to_string())?;
    let mut doc = Document::new(project);
    doc.touch(); // wiederhergestellt = ungespeichert
    editor.replace(doc, None);
    clear_autosave(&app);
    rebuild(&app, &editor);
    Ok(editor.view())
}

#[tauri::command]
pub fn recovery_discard(app: AppHandle) {
    clear_autosave(&app);
}

/// JPEG-Vorschaubild (zwischengespeichert). Fehler bei reinen Audiodateien.
#[tauri::command]
pub async fn media_thumbnail(id: String, editor: State<'_, Editor>) -> Result<Response, String> {
    if let Some(jpeg) = editor.thumbs.lock().unwrap().get(&id) {
        return Ok(Response::new(jpeg.clone()));
    }
    let media = editor.project().media(&id).cloned().ok_or("Unbekanntes Medium")?;
    if media.missing {
        return Err("Datei fehlt".into());
    }
    let jpeg = tauri::async_runtime::spawn_blocking(move || {
        editor_media::thumbnail::thumbnail_jpeg(Path::new(&media.path), media.info.duration, 320, 180)
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())?;
    editor.thumbs.lock().unwrap().insert(id, jpeg.clone());
    Ok(Response::new(jpeg))
}
