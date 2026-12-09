//! Projektdateien (`.meld`): JSON mit Schema-Version.
//!
//! Medienpfade werden absolut und relativ zur Projektdatei gespeichert. Beim Laden gilt:
//! absoluter Pfad vorhanden → nehmen; sonst relativer Pfad vorhanden → nehmen; sonst „fehlt“.

use crate::project::{Project, SCHEMA_VERSION};
use serde_json::Value;
use std::path::{Component, Path, PathBuf};

#[derive(Debug, thiserror::Error)]
pub enum FileError {
    #[error("Datei: {0}")]
    Io(#[from] std::io::Error),
    #[error("Projektdatei ist beschädigt: {0}")]
    Json(#[from] serde_json::Error),
    #[error("Das Projekt stammt aus einer neueren Meldori-Version (Schema {0})")]
    TooNew(u32),
}

pub fn save(project: &Project, path: &Path) -> Result<(), FileError> {
    let dir = path.parent().unwrap_or(Path::new("."));
    let mut p = project.clone();
    for m in &mut p.media {
        m.relative_path = relative_to(&m.path, dir);
    }
    let json = serde_json::to_vec_pretty(&p)?;
    // Erst in eine Nachbardatei schreiben, dann umbenennen: bei Absturz bleibt die alte Datei heil.
    let tmp = path.with_extension("meld.tmp");
    std::fs::write(&tmp, json)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

pub fn load(path: &Path) -> Result<Project, FileError> {
    let bytes = std::fs::read(path)?;
    let mut value: Value = serde_json::from_slice(&bytes)?;
    let version = value.get("schemaVersion").and_then(Value::as_u64).unwrap_or(0) as u32;
    if version > SCHEMA_VERSION {
        return Err(FileError::TooNew(version));
    }
    migrate(&mut value, version);
    let mut project: Project = serde_json::from_value(value)?;
    project.schema_version = SCHEMA_VERSION;

    let dir = path.parent().unwrap_or(Path::new("."));
    for m in &mut project.media {
        if m.path.exists() {
            continue;
        }
        match m.relative_path.as_ref().map(|r| dir.join(r)) {
            Some(p) if p.exists() => m.path = normalize(&p),
            _ => m.missing = true,
        }
    }
    Ok(project)
}

/// Hebt ältere Projektdateien auf den aktuellen Stand. Bisher gibt es nur Schema 1.
fn migrate(_value: &mut Value, _from: u32) {}

/// Relativer Pfad von `dir` zu `target` (nur wenn beide auf demselben Laufwerk liegen).
fn relative_to(target: &Path, dir: &Path) -> Option<PathBuf> {
    let t: Vec<_> = target.components().collect();
    let d: Vec<_> = dir.components().collect();
    let same_root = matches!((t.first(), d.first()), (Some(a), Some(b)) if a == b);
    if !same_root || !target.is_absolute() {
        return None;
    }
    let common = t.iter().zip(&d).take_while(|(a, b)| a == b).count();
    let mut rel = PathBuf::new();
    for _ in common..d.len() {
        rel.push("..");
    }
    for c in &t[common..] {
        rel.push(c.as_os_str());
    }
    Some(rel)
}

/// Entfernt `..`/`.` ohne Dateisystemzugriff.
fn normalize(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media::{MediaInfo, VideoInfo};
    use crate::project::Edit;
    use crate::time::{FrameRate, Time};

    fn temp_dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("meldori-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn project_with_media(media_path: PathBuf) -> Project {
        let mut p = Project::new();
        let info = MediaInfo {
            duration: Time::from_seconds_f64(10.0),
            video: Some(VideoInfo { width: 1920, height: 1080, frame_rate: FrameRate::new(30, 1), codec: "h264".into(), still: false }),
            audio: None,
        };
        let m = p.add_media(media_path, info).id.clone();
        let track_id = p.timeline.tracks[0].id.clone();
        p.apply(&Edit::AddClip { track_id, media_id: m, start: Time(5), source_in: None, source_out: None }).unwrap();
        p
    }

    #[test]
    fn save_and_load_roundtrip_is_identical() {
        let dir = temp_dir("roundtrip");
        let media = dir.join("medien").join("a.mp4");
        std::fs::create_dir_all(media.parent().unwrap()).unwrap();
        std::fs::write(&media, b"x").unwrap();
        let p = project_with_media(media.clone());
        let file = dir.join("projekt.meld");
        save(&p, &file).unwrap();
        let mut loaded = load(&file).unwrap();
        assert_eq!(loaded.media[0].relative_path.as_deref(), Some(Path::new("medien/a.mp4")));
        loaded.media[0].relative_path = None;
        assert_eq!(loaded, p);
        assert!(!file.with_extension("meld.tmp").exists());
    }

    #[test]
    fn moved_project_finds_media_via_relative_path() {
        let dir = temp_dir("moved");
        let old = dir.join("alt");
        std::fs::create_dir_all(&old).unwrap();
        std::fs::write(old.join("a.mp4"), b"x").unwrap();
        save(&project_with_media(old.join("a.mp4")), &old.join("p.meld")).unwrap();
        let new = dir.join("neu");
        std::fs::rename(&old, &new).unwrap();
        let loaded = load(&new.join("p.meld")).unwrap();
        assert_eq!(loaded.media[0].path, new.join("a.mp4"));
        assert!(!loaded.media[0].missing);
    }

    #[test]
    fn missing_media_is_marked_not_fatal() {
        let dir = temp_dir("missing");
        save(&project_with_media(dir.join("weg.mp4")), &dir.join("p.meld")).unwrap();
        let loaded = load(&dir.join("p.meld")).unwrap();
        assert!(loaded.media[0].missing);
        assert_eq!(loaded.timeline.tracks[0].clips.len(), 1, "Clips bleiben erhalten");
    }

    #[test]
    fn rejects_newer_schema_and_garbage() {
        let dir = temp_dir("schema");
        let f = dir.join("p.meld");
        std::fs::write(&f, r#"{"schemaVersion": 99}"#).unwrap();
        assert!(matches!(load(&f), Err(FileError::TooNew(99))));
        std::fs::write(&f, "kein json").unwrap();
        assert!(matches!(load(&f), Err(FileError::Json(_))));
    }

    #[test]
    fn relative_paths() {
        let r = relative_to(Path::new("C:/a/b/c.mp4"), Path::new("C:/a/x")).unwrap();
        assert_eq!(r, PathBuf::from("../b/c.mp4"));
        assert_eq!(relative_to(Path::new("D:/c.mp4"), Path::new("C:/a")), None);
    }
}
