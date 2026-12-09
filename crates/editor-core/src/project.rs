//! Projektmodell: Medien, Spuren, Clips und alle Bearbeitungen der Timeline.
//!
//! Regeln:
//! - Clips auf einer Spur überlappen sich nie und sind nach Startzeit sortiert.
//! - Videospuren nehmen Medien mit Bild, Audiospuren Medien mit Ton.
//! - Jede Änderung läuft über [`Edit`] und [`Project::apply`]; schlägt sie fehl, bleibt alles unverändert.

use crate::media::MediaInfo;
use crate::time::{FrameRate, TICKS_PER_SECOND, Time};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub const SCHEMA_VERSION: u32 = 1;
/// Standarddauer für Einzelbilder auf der Timeline.
pub const STILL_DURATION: Time = Time(5 * TICKS_PER_SECOND);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectSettings {
    pub width: u32,
    pub height: u32,
    pub frame_rate: FrameRate,
    pub sample_rate: u32,
}

impl Default for ProjectSettings {
    fn default() -> Self {
        Self { width: 1920, height: 1080, frame_rate: FrameRate::new(30, 1), sample_rate: 48_000 }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaAsset {
    pub id: String,
    /// Absoluter Pfad (beim Laden ggf. über `relative_path` neu aufgelöst).
    pub path: PathBuf,
    /// Pfad relativ zur Projektdatei, damit Projekte samt Medien verschoben werden können.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relative_path: Option<PathBuf>,
    pub name: String,
    pub info: MediaInfo,
    /// Datei wurde beim Laden nicht gefunden (wird nicht gespeichert).
    #[serde(skip_serializing, default)]
    pub missing: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TrackKind {
    Video,
    Audio,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Clip {
    pub id: String,
    pub media_id: String,
    /// Position auf der Timeline.
    pub start: Time,
    /// Ausschnitt aus der Quelle.
    pub source_in: Time,
    pub source_out: Time,
}

impl Clip {
    pub fn duration(&self) -> Time {
        self.source_out - self.source_in
    }
    pub fn end(&self) -> Time {
        self.start + self.duration()
    }
    /// Quellzeit für einen Timeline-Zeitpunkt.
    pub fn source_time(&self, t: Time) -> Time {
        self.source_in + (t - self.start)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Track {
    pub id: String,
    pub kind: TrackKind,
    #[serde(default)]
    pub muted: bool,
    pub clips: Vec<Clip>,
}

impl Track {
    /// Clip, der zum Zeitpunkt `t` aktiv ist.
    pub fn clip_at(&self, t: Time) -> Option<&Clip> {
        self.clips.iter().find(|c| c.start <= t && t < c.end())
    }

    fn overlaps(&self, start: Time, end: Time, ignore: Option<&str>) -> bool {
        self.clips.iter().any(|c| Some(c.id.as_str()) != ignore && c.start < end && start < c.end())
    }

    fn sort(&mut self) {
        self.clips.sort_by_key(|c| c.start);
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Timeline {
    pub tracks: Vec<Track>,
}

impl Timeline {
    pub fn duration(&self) -> Time {
        self.tracks.iter().flat_map(|t| t.clips.iter().map(Clip::end)).max().unwrap_or(Time::ZERO)
    }

    fn find_clip(&self, id: &str) -> Option<(usize, usize)> {
        self.tracks.iter().enumerate().find_map(|(ti, t)| t.clips.iter().position(|c| c.id == id).map(|ci| (ti, ci)))
    }

    pub fn clip(&self, id: &str) -> Option<&Clip> {
        self.find_clip(id).map(|(t, c)| &self.tracks[t].clips[c])
    }

    fn track_index(&self, id: &str) -> Result<usize, EditError> {
        self.tracks.iter().position(|t| t.id == id).ok_or_else(|| EditError::UnknownTrack(id.into()))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    pub schema_version: u32,
    pub settings: ProjectSettings,
    pub media: Vec<MediaAsset>,
    pub timeline: Timeline,
    pub next_id: u64,
}

impl Default for Project {
    fn default() -> Self {
        Self::new()
    }
}

/// Eine Bearbeitung der Timeline. Wird so auch von der Oberfläche als JSON geschickt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Edit {
    /// Medium auf eine Spur legen. Ohne Ausschnitt wird das ganze Medium verwendet.
    AddClip { track_id: String, media_id: String, start: Time, source_in: Option<Time>, source_out: Option<Time> },
    /// Clip verschieben (auch auf eine andere Spur gleicher Art).
    MoveClip { clip_id: String, track_id: String, start: Time },
    /// Clip-Grenzen ändern. Linkes Trimmen ändert `start` und `source_in` gemeinsam.
    TrimClip { clip_id: String, start: Time, source_in: Time, source_out: Time },
    /// Clip am Timeline-Zeitpunkt `at` teilen.
    SplitClip { clip_id: String, at: Time },
    /// Clips löschen; mit `ripple` rücken spätere Clips derselben Spur nach.
    DeleteClips { clip_ids: Vec<String>, ripple: bool },
    /// Mehrere Bearbeitungen als ein Schritt (z. B. alle Clips am Abspielkopf teilen).
    Batch { edits: Vec<Edit> },
}

impl Edit {
    /// Kurzbeschreibung für das Rückgängig-Menü.
    pub fn label(&self) -> &'static str {
        match self {
            Edit::AddClip { .. } => "Clip hinzufügen",
            Edit::MoveClip { .. } => "Clip verschieben",
            Edit::TrimClip { .. } => "Clip trimmen",
            Edit::SplitClip { .. } => "Clip teilen",
            Edit::DeleteClips { .. } => "Clips löschen",
            Edit::Batch { edits } => edits.first().map_or("Bearbeiten", Edit::label),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EditError {
    #[error("Unbekanntes Medium: {0}")]
    UnknownMedia(String),
    #[error("Unbekannte Spur: {0}")]
    UnknownTrack(String),
    #[error("Unbekannter Clip: {0}")]
    UnknownClip(String),
    #[error("Dieses Medium passt nicht auf diese Spur")]
    WrongTrackKind,
    #[error("An dieser Stelle liegt schon ein Clip")]
    Overlap,
    #[error("Ungültiger Ausschnitt")]
    InvalidRange,
}

impl Project {
    pub fn new() -> Self {
        let mut p = Self {
            schema_version: SCHEMA_VERSION,
            settings: ProjectSettings::default(),
            media: vec![],
            timeline: Timeline::default(),
            next_id: 0,
        };
        for kind in [TrackKind::Video, TrackKind::Audio] {
            let id = p.new_id("t");
            p.timeline.tracks.push(Track { id, kind, muted: false, clips: vec![] });
        }
        p
    }

    fn new_id(&mut self, prefix: &str) -> String {
        self.next_id += 1;
        format!("{prefix}{}", self.next_id)
    }

    /// Medium hinzufügen (gehört nicht zur Rückgängig-Historie). Doppelte Pfade werden zusammengefasst.
    pub fn add_media(&mut self, path: PathBuf, info: MediaInfo) -> &MediaAsset {
        if let Some(i) = self.media.iter().position(|m| m.path == path) {
            return &self.media[i];
        }
        let id = self.new_id("m");
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        self.media.push(MediaAsset { id, path, relative_path: None, name, info, missing: false });
        self.media.last().unwrap()
    }

    pub fn media(&self, id: &str) -> Option<&MediaAsset> {
        self.media.iter().find(|m| m.id == id)
    }

    /// Wendet eine Bearbeitung an. Bei Fehler bleibt das Projekt unverändert.
    pub fn apply(&mut self, edit: &Edit) -> Result<(), EditError> {
        let mut next = self.clone();
        next.apply_inner(edit)?;
        *self = next;
        Ok(())
    }

    /// Kürzeste erlaubte Cliplänge: ein Bild.
    fn min_len(&self) -> Time {
        self.settings.frame_rate.frame_duration().unwrap_or(Time(TICKS_PER_SECOND / 30))
    }

    fn check_range(&self, media_id: &str, source_in: Time, source_out: Time) -> Result<(), EditError> {
        let m = self.media(media_id).ok_or_else(|| EditError::UnknownMedia(media_id.into()))?;
        let limit = if m.info.is_still() { Time(i64::MAX / 4) } else { m.info.duration };
        if source_in < Time::ZERO || source_out > limit || source_out - source_in < self.min_len() {
            return Err(EditError::InvalidRange);
        }
        Ok(())
    }

    fn check_kind(&self, media_id: &str, kind: TrackKind) -> Result<(), EditError> {
        let m = self.media(media_id).ok_or_else(|| EditError::UnknownMedia(media_id.into()))?;
        let ok = match kind {
            TrackKind::Video => m.info.video.is_some(),
            TrackKind::Audio => m.info.audio.is_some(),
        };
        ok.then_some(()).ok_or(EditError::WrongTrackKind)
    }

    fn apply_inner(&mut self, edit: &Edit) -> Result<(), EditError> {
        match edit {
            Edit::Batch { edits } => {
                for e in edits {
                    self.apply_inner(e)?;
                }
            }
            Edit::AddClip { track_id, media_id, start, source_in, source_out } => {
                let ti = self.timeline.track_index(track_id)?;
                self.check_kind(media_id, self.timeline.tracks[ti].kind)?;
                let m = self.media(media_id).unwrap();
                let default_out = if m.info.is_still() { STILL_DURATION } else { m.info.duration };
                let (sin, sout) = (source_in.unwrap_or(Time::ZERO), source_out.unwrap_or(default_out));
                self.check_range(media_id, sin, sout)?;
                let start = (*start).max(Time::ZERO);
                if self.timeline.tracks[ti].overlaps(start, start + (sout - sin), None) {
                    return Err(EditError::Overlap);
                }
                let id = self.new_id("c");
                let track = &mut self.timeline.tracks[ti];
                track.clips.push(Clip { id, media_id: media_id.clone(), start, source_in: sin, source_out: sout });
                track.sort();
            }
            Edit::MoveClip { clip_id, track_id, start } => {
                let (from, ci) = self.timeline.find_clip(clip_id).ok_or_else(|| EditError::UnknownClip(clip_id.clone()))?;
                let to = self.timeline.track_index(track_id)?;
                let mut clip = self.timeline.tracks[from].clips[ci].clone();
                self.check_kind(&clip.media_id, self.timeline.tracks[to].kind)?;
                clip.start = (*start).max(Time::ZERO);
                if self.timeline.tracks[to].overlaps(clip.start, clip.end(), Some(clip_id)) {
                    return Err(EditError::Overlap);
                }
                self.timeline.tracks[from].clips.remove(ci);
                self.timeline.tracks[to].clips.push(clip);
                self.timeline.tracks[to].sort();
            }
            Edit::TrimClip { clip_id, start, source_in, source_out } => {
                let (ti, ci) = self.timeline.find_clip(clip_id).ok_or_else(|| EditError::UnknownClip(clip_id.clone()))?;
                let media_id = self.timeline.tracks[ti].clips[ci].media_id.clone();
                self.check_range(&media_id, *source_in, *source_out)?;
                if *start < Time::ZERO {
                    return Err(EditError::InvalidRange);
                }
                let end = *start + (*source_out - *source_in);
                if self.timeline.tracks[ti].overlaps(*start, end, Some(clip_id)) {
                    return Err(EditError::Overlap);
                }
                let track = &mut self.timeline.tracks[ti];
                let c = &mut track.clips[ci];
                (c.start, c.source_in, c.source_out) = (*start, *source_in, *source_out);
                track.sort();
            }
            Edit::SplitClip { clip_id, at } => {
                let (ti, ci) = self.timeline.find_clip(clip_id).ok_or_else(|| EditError::UnknownClip(clip_id.clone()))?;
                let min = self.min_len();
                let c = self.timeline.tracks[ti].clips[ci].clone();
                if *at - c.start < min || c.end() - *at < min {
                    return Err(EditError::InvalidRange);
                }
                let cut = c.source_time(*at);
                let id = self.new_id("c");
                let track = &mut self.timeline.tracks[ti];
                track.clips[ci].source_out = cut;
                track.clips.insert(ci + 1, Clip { id, media_id: c.media_id, start: *at, source_in: cut, source_out: c.source_out });
            }
            Edit::DeleteClips { clip_ids, ripple } => {
                for id in clip_ids {
                    let (ti, ci) = self.timeline.find_clip(id).ok_or_else(|| EditError::UnknownClip(id.clone()))?;
                    let removed = self.timeline.tracks[ti].clips.remove(ci);
                    if *ripple {
                        // Spätere Clips rücken um die Länge des gelöschten Clips auf.
                        // Davor liegt alles vor removed.start → keine Überlappung möglich.
                        let shift = removed.duration();
                        for c in self.timeline.tracks[ti].clips.iter_mut().filter(|c| c.start >= removed.end()) {
                            c.start = c.start - shift;
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media::{AudioInfo, VideoInfo};

    fn secs(s: f64) -> Time {
        Time::from_seconds_f64(s)
    }

    fn info(duration: f64, video: bool, audio: bool) -> MediaInfo {
        MediaInfo {
            duration: secs(duration),
            video: video.then(|| VideoInfo { width: 1920, height: 1080, frame_rate: FrameRate::new(30, 1), codec: "h264".into(), still: false }),
            audio: audio.then(|| AudioInfo { sample_rate: 48_000, channels: 2, codec: "aac".into() }),
        }
    }

    /// Projekt mit einem 10-s-Video (m3) und einer 4-s-Audiodatei (m4).
    fn setup() -> (Project, String, String) {
        let mut p = Project::new();
        p.add_media("C:/a.mp4".into(), info(10.0, true, true));
        p.add_media("C:/b.wav".into(), info(4.0, false, true));
        let v = p.timeline.tracks[0].id.clone();
        let a = p.timeline.tracks[1].id.clone();
        (p, v, a)
    }

    fn add(p: &mut Project, track: &str, media: &str, start: f64) -> Result<String, EditError> {
        p.apply(&Edit::AddClip { track_id: track.into(), media_id: media.into(), start: secs(start), source_in: None, source_out: None })?;
        Ok(format!("c{}", p.next_id))
    }

    #[test]
    fn new_project_has_video_and_audio_track() {
        let p = Project::new();
        let kinds: Vec<_> = p.timeline.tracks.iter().map(|t| t.kind).collect();
        assert_eq!(kinds, [TrackKind::Video, TrackKind::Audio]);
    }

    #[test]
    fn add_media_deduplicates_paths() {
        let (mut p, ..) = setup();
        let id = p.add_media("C:/a.mp4".into(), info(10.0, true, true)).id.clone();
        assert_eq!(id, "m3");
        assert_eq!(p.media.len(), 2);
    }

    #[test]
    fn add_clip_uses_full_media_and_checks_track_kind() {
        let (mut p, v, a) = setup();
        let c = add(&mut p, &v, "m3", 2.0).unwrap();
        let clip = p.timeline.clip(&c).unwrap();
        assert_eq!((clip.start, clip.end()), (secs(2.0), secs(12.0)));
        assert_eq!(add(&mut p, &v, "m4", 20.0), Err(EditError::WrongTrackKind));
        assert!(add(&mut p, &a, "m3", 0.0).is_ok(), "Video mit Ton darf auf die Audiospur");
        assert_eq!(p.timeline.duration(), secs(12.0));
    }

    #[test]
    fn overlaps_are_rejected_and_project_unchanged() {
        let (mut p, v, _) = setup();
        add(&mut p, &v, "m3", 0.0).unwrap();
        let before = p.clone();
        assert_eq!(add(&mut p, &v, "m3", 9.0), Err(EditError::Overlap));
        assert_eq!(p, before);
        assert!(add(&mut p, &v, "m3", 10.0).is_ok(), "direkt anschließend ist erlaubt");
    }

    #[test]
    fn move_keeps_order_and_checks_overlap() {
        let (mut p, v, _) = setup();
        let c1 = add(&mut p, &v, "m3", 0.0).unwrap();
        let c2 = add(&mut p, &v, "m3", 20.0).unwrap();
        p.apply(&Edit::MoveClip { clip_id: c2.clone(), track_id: v.clone(), start: Time::ZERO }).unwrap_err();
        p.apply(&Edit::MoveClip { clip_id: c1.clone(), track_id: v.clone(), start: secs(30.0) }).unwrap();
        let ids: Vec<_> = p.timeline.tracks[0].clips.iter().map(|c| c.id.clone()).collect();
        assert_eq!(ids, [c2, c1]);
    }

    #[test]
    fn trim_left_and_right() {
        let (mut p, v, _) = setup();
        let c = add(&mut p, &v, "m3", 0.0).unwrap();
        // links 2 s weg: Start und Quell-In wandern gemeinsam
        p.apply(&Edit::TrimClip { clip_id: c.clone(), start: secs(2.0), source_in: secs(2.0), source_out: secs(10.0) }).unwrap();
        // über das Quellende hinaus geht nicht
        let err = p.apply(&Edit::TrimClip { clip_id: c.clone(), start: secs(2.0), source_in: secs(2.0), source_out: secs(11.0) });
        assert_eq!(err, Err(EditError::InvalidRange));
        let clip = p.timeline.clip(&c).unwrap();
        assert_eq!((clip.start, clip.source_in, clip.end()), (secs(2.0), secs(2.0), secs(10.0)));
    }

    #[test]
    fn split_creates_two_seamless_clips() {
        let (mut p, v, _) = setup();
        let c = add(&mut p, &v, "m3", 1.0).unwrap();
        p.apply(&Edit::SplitClip { clip_id: c.clone(), at: secs(4.0) }).unwrap();
        let clips = &p.timeline.tracks[0].clips;
        assert_eq!(clips.len(), 2);
        assert_eq!((clips[0].end(), clips[0].source_out), (secs(4.0), secs(3.0)));
        assert_eq!((clips[1].start, clips[1].source_in, clips[1].end()), (secs(4.0), secs(3.0), secs(11.0)));
        // Teilen am Rand ist nicht erlaubt
        assert_eq!(p.apply(&Edit::SplitClip { clip_id: c, at: secs(1.0) }), Err(EditError::InvalidRange));
    }

    #[test]
    fn delete_with_and_without_ripple() {
        let (mut p, v, _) = setup();
        let c1 = add(&mut p, &v, "m3", 0.0).unwrap();
        let _c2 = add(&mut p, &v, "m3", 10.0).unwrap();
        let c3 = add(&mut p, &v, "m3", 25.0).unwrap();
        let mut plain = p.clone();
        plain.apply(&Edit::DeleteClips { clip_ids: vec![c1.clone()], ripple: false }).unwrap();
        assert_eq!(plain.timeline.tracks[0].clips[0].start, secs(10.0));
        // Ripple: c2 rückt an den Anfang, c3 behält den Abstand von 5 s zu c2
        p.apply(&Edit::DeleteClips { clip_ids: vec![c1], ripple: true }).unwrap();
        let starts: Vec<_> = p.timeline.tracks[0].clips.iter().map(|c| c.start).collect();
        assert_eq!(starts, [secs(0.0), secs(15.0)]);
        assert_eq!(p.timeline.clip(&c3).unwrap().start, secs(15.0));
    }

    #[test]
    fn still_images_default_to_five_seconds_and_can_be_extended() {
        let mut p = Project::new();
        let mut i = info(0.0, true, false);
        i.video.as_mut().unwrap().still = true;
        let m = p.add_media("C:/bild.png".into(), i).id.clone();
        let v = p.timeline.tracks[0].id.clone();
        let c = add(&mut p, &v, &m, 0.0).unwrap();
        assert_eq!(p.timeline.clip(&c).unwrap().duration(), STILL_DURATION);
        p.apply(&Edit::TrimClip { clip_id: c, start: Time::ZERO, source_in: Time::ZERO, source_out: secs(60.0) }).unwrap();
    }

    #[test]
    fn batch_is_all_or_nothing() {
        let (mut p, v, a) = setup();
        let cv = add(&mut p, &v, "m3", 0.0).unwrap();
        let ca = add(&mut p, &a, "m4", 0.0).unwrap();
        let before = p.clone();
        let bad = Edit::Batch { edits: vec![
            Edit::SplitClip { clip_id: cv.clone(), at: secs(2.0) },
            Edit::SplitClip { clip_id: ca.clone(), at: secs(9.0) }, // außerhalb des 4-s-Clips
        ] };
        assert!(p.apply(&bad).is_err());
        assert_eq!(p, before);
        let good = Edit::Batch { edits: vec![
            Edit::SplitClip { clip_id: cv, at: secs(2.0) },
            Edit::SplitClip { clip_id: ca, at: secs(2.0) },
        ] };
        p.apply(&good).unwrap();
        assert_eq!(good.label(), "Clip teilen");
        assert_eq!(p.timeline.tracks.iter().map(|t| t.clips.len()).sum::<usize>(), 4);
    }

    #[test]
    fn edits_roundtrip_as_json() {
        let e = Edit::MoveClip { clip_id: "c1".into(), track_id: "t1".into(), start: Time(5) };
        let json = serde_json::to_string(&e).unwrap();
        assert_eq!(json, r#"{"type":"moveClip","clipId":"c1","trackId":"t1","start":5}"#);
        assert_eq!(serde_json::from_str::<Edit>(&json).unwrap(), e);
    }
}
