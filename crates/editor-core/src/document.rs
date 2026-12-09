//! Geöffnetes Projekt mit Rückgängig/Wiederholen und „ungespeichert“-Status.
//!
//! Die Historie speichert pro Schritt den Timeline-Zustand vor und nach der Bearbeitung.
//! Medien gehören nicht zur Historie (ein Import wird nicht rückgängig gemacht).

use crate::project::{Edit, EditError, Project, Timeline};
use serde::Serialize;

const MAX_HISTORY: usize = 500;

struct Step {
    label: &'static str,
    /// Schritte mit gleichem Schlüssel direkt hintereinander werden zusammengefasst (Regler ziehen).
    group: Option<String>,
    before: Timeline,
    after: Timeline,
}

pub struct Document {
    pub project: Project,
    undo: Vec<Step>,
    redo: Vec<Step>,
    revision: u64,
    saved_revision: u64,
}

/// Zustand für die Oberfläche (Menüeinträge, Titel mit „*“).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryState {
    pub undo: Option<&'static str>,
    pub redo: Option<&'static str>,
    pub dirty: bool,
    pub revision: u64,
}

impl Document {
    pub fn new(project: Project) -> Self {
        Self { project, undo: vec![], redo: vec![], revision: 0, saved_revision: 0 }
    }

    pub fn edit(&mut self, edit: &Edit) -> Result<(), EditError> {
        self.edit_grouped(edit, None)
    }

    /// Wie [`edit`](Self::edit); folgt der Schritt direkt auf einen mit gleichem `group`,
    /// wird er mit diesem zu einem einzigen Rückgängig-Schritt zusammengefasst.
    pub fn edit_grouped(&mut self, edit: &Edit, group: Option<String>) -> Result<(), EditError> {
        let before = self.project.timeline.clone();
        self.project.apply(edit)?;
        if let Some(last) = self.undo.last_mut()
            && group.is_some()
            && last.group == group
            && self.redo.is_empty()
        {
            last.after = self.project.timeline.clone();
            self.touch();
            return Ok(());
        }
        self.undo.push(Step { label: edit.label(), group, before, after: self.project.timeline.clone() });
        if self.undo.len() > MAX_HISTORY {
            self.undo.remove(0);
        }
        self.redo.clear();
        self.touch();
        Ok(())
    }

    /// Für Änderungen außerhalb der Historie (z. B. Medienimport): nur „ungespeichert“ markieren.
    pub fn touch(&mut self) {
        self.revision += 1;
    }

    pub fn undo(&mut self) -> bool {
        let Some(step) = self.undo.pop() else { return false };
        self.project.timeline = step.before.clone();
        self.redo.push(step);
        self.touch();
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(step) = self.redo.pop() else { return false };
        self.project.timeline = step.after.clone();
        self.undo.push(step);
        self.touch();
        true
    }

    pub fn mark_saved(&mut self) {
        self.saved_revision = self.revision;
    }

    pub fn state(&self) -> HistoryState {
        HistoryState {
            undo: self.undo.last().map(|s| s.label),
            redo: self.redo.last().map(|s| s.label),
            dirty: self.revision != self.saved_revision,
            revision: self.revision,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media::{MediaInfo, VideoInfo};
    use crate::time::{FrameRate, Time};

    fn doc() -> (Document, String) {
        let mut p = Project::new();
        let info = MediaInfo {
            duration: Time::from_seconds_f64(10.0),
            video: Some(VideoInfo { width: 1920, height: 1080, frame_rate: FrameRate::new(30, 1), codec: "h264".into(), still: false }),
            audio: None,
        };
        let m = p.add_media("C:/a.mp4".into(), info).id.clone();
        let mut d = Document::new(p);
        d.mark_saved();
        (d, m)
    }

    fn add(d: &mut Document, m: &str, start: f64) {
        let track_id = d.project.timeline.tracks[0].id.clone();
        d.edit(&Edit::AddClip { track_id, media_id: m.into(), start: Time::from_seconds_f64(start), source_in: None, source_out: None }).unwrap();
    }

    #[test]
    fn undo_and_redo_restore_exact_states() {
        let (mut d, m) = doc();
        let s0 = d.project.timeline.clone();
        add(&mut d, &m, 0.0);
        let s1 = d.project.timeline.clone();
        let clip = d.project.timeline.tracks[0].clips[0].id.clone();
        d.edit(&Edit::SplitClip { clip_id: clip, at: Time::from_seconds_f64(3.0) }).unwrap();
        let s2 = d.project.timeline.clone();

        assert_eq!(d.state().undo, Some("Clip teilen"));
        assert!(d.undo());
        assert_eq!(d.project.timeline, s1);
        assert!(d.undo());
        assert_eq!(d.project.timeline, s0);
        assert!(!d.undo(), "nichts mehr rückgängig zu machen");
        assert!(d.redo());
        assert!(d.redo());
        assert_eq!(d.project.timeline, s2);
        assert!(!d.redo());
    }

    #[test]
    fn new_edit_clears_redo() {
        let (mut d, m) = doc();
        add(&mut d, &m, 0.0);
        d.undo();
        assert_eq!(d.state().redo, Some("Clip hinzufügen"));
        add(&mut d, &m, 20.0);
        assert_eq!(d.state().redo, None);
    }

    #[test]
    fn failed_edit_is_not_recorded() {
        let (mut d, m) = doc();
        add(&mut d, &m, 0.0);
        let track_id = d.project.timeline.tracks[0].id.clone();
        let r = d.edit(&Edit::AddClip { track_id, media_id: m, start: Time::ZERO, source_in: None, source_out: None });
        assert!(r.is_err());
        d.undo();
        assert!(d.project.timeline.tracks[0].clips.is_empty());
    }

    #[test]
    fn grouped_edits_become_one_step() {
        let (mut d, m) = doc();
        add(&mut d, &m, 0.0);
        let s1 = d.project.timeline.clone();
        let clip = d.project.timeline.tracks[0].clips[0].id.clone();
        for v in [0.9, 0.7, 0.5] {
            let e = Edit::SetParam { clip_id: clip.clone(), param: crate::project::ParamName::Opacity, value: v, at: Time::ZERO };
            d.edit_grouped(&e, Some("drag-1".into())).unwrap();
        }
        assert_eq!(d.project.timeline.tracks[0].clips[0].props.opacity.value, 0.5);
        d.undo();
        assert_eq!(d.project.timeline, s1, "ein Schritt zurück hebt das ganze Ziehen auf");
    }

    #[test]
    fn dirty_flag_follows_saves() {
        let (mut d, m) = doc();
        assert!(!d.state().dirty);
        add(&mut d, &m, 0.0);
        assert!(d.state().dirty);
        d.mark_saved();
        assert!(!d.state().dirty);
        d.undo();
        assert!(d.state().dirty, "Rückgängig nach dem Speichern ist wieder ungespeichert");
    }
}
