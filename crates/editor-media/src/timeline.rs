//! Timeline als Wiedergabequelle.
//!
//! Video: Bild für Bild in Projekt-Bildrate. Pro Clip ein eigener Decoder, der beim
//! normalen Abspielen vorwärts weiterläuft und nur bei Sprüngen sucht. Lücken sind schwarz.
//! Audio: Blöcke von [`BLOCK`] Sample-Paaren; die Töne aller aktiven Clips werden addiert.
//!
//! Videospuren werden von unten (letzte Spur) nach oben (erste Spur) auf der GPU übereinandergelegt,
//! jeder Clip mit Position, Größe, Drehung und Deckkraft. Ohne GPU wird nur die oberste Ebene gezeigt.

use crate::decode::{AudioChunk, AudioDecoder, DecodeError, VideoDecoder, VideoFrame};
use crate::source::{AudioSource, VideoSource};
use editor_core::project::{Clip, ParamName, Project, TrackKind};
use editor_render::{Compositor, Layer, place};
use editor_core::time::{TICKS_PER_SECOND, Time};
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, RwLock};

/// Projekt, das während der Wiedergabe ausgetauscht werden kann (Bearbeitungen live sehen).
pub type SharedProject = Arc<RwLock<Arc<Project>>>;

const BLOCK: usize = 1024;
/// Liegt das Ziel höchstens so weit vor dem letzten Bild, wird vorwärts decodiert statt gesucht.
const FORWARD_LIMIT: Time = Time(2 * TICKS_PER_SECOND);

/// Ausgabegröße: Projektformat, eingepasst in `max_w`×`max_h`.
pub fn canvas_size(project: &Project, max_w: u32, max_h: u32) -> (u32, u32) {
    let (w, h) = (project.settings.width as f64, project.settings.height as f64);
    let s = (max_w as f64 / w).min(max_h as f64 / h).min(1.0);
    (((w * s) as u32).max(2) & !1, ((h * s) as u32).max(2) & !1)
}

/// Player für die Timeline ab Position `start`.
pub fn timeline_player(
    project: SharedProject,
    audio_out: Option<Arc<editor_audio::AudioOutput>>,
    max_w: u32,
    max_h: u32,
    start: Time,
) -> Result<crate::player::Player, crate::player::PlayerError> {
    let duration = project.read().unwrap().timeline.duration();
    let pv = project.clone();
    let video: crate::source::VideoFactory =
        Box::new(move || Ok(Box::new(TimelineVideo::new(pv, max_w, max_h)) as Box<dyn VideoSource>));
    let audio: crate::source::AudioFactory =
        Box::new(move |rate| Ok(Box::new(TimelineAudio::new(project, rate)) as Box<dyn AudioSource>));
    crate::player::Player::from_sources(duration, Some(video), Some(audio), audio_out, start)
}

// ---------------------------------------------------------------- Video

struct ClipVideo {
    dec: VideoDecoder,
    still: bool,
    shown: Option<VideoFrame>,
    next: Option<VideoFrame>,
}

impl ClipVideo {
    /// Bild der Quelle zum Quellzeitpunkt `t`.
    fn frame_at(&mut self, t: Time) -> Result<Option<&VideoFrame>, DecodeError> {
        if self.still {
            if self.shown.is_none() {
                self.shown = self.dec.seek(Time::ZERO)?;
            }
            return Ok(self.shown.as_ref());
        }
        let sequential = self.shown.as_ref().is_some_and(|f| f.pts <= t && t - f.pts < FORWARD_LIMIT);
        if !sequential {
            self.shown = self.dec.seek(t)?;
            self.next = self.dec.next_frame()?;
        }
        while self.next.as_ref().is_some_and(|n| n.pts <= t) {
            self.shown = self.next.take();
            self.next = self.dec.next_frame()?;
        }
        Ok(self.shown.as_ref())
    }
}

pub struct TimelineVideo {
    shared: SharedProject,
    project: Arc<Project>,
    width: u32,
    height: u32,
    next_index: i64,
    clips: HashMap<String, ClipVideo>,
    /// `None` = noch nicht versucht, `Some(None)` = keine GPU verfügbar.
    compositor: Option<Option<Compositor>>,
}

impl TimelineVideo {
    pub fn new(shared: SharedProject, max_w: u32, max_h: u32) -> Self {
        let project = shared.read().unwrap().clone();
        let (width, height) = canvas_size(&project, max_w, max_h);
        Self { shared, project, width, height, next_index: 0, clips: HashMap::new(), compositor: None }
    }

    fn render(&mut self, t: Time) -> Result<VideoFrame, DecodeError> {
        self.project = self.shared.read().unwrap().clone();
        let (w, h) = (self.width, self.height);
        let project = self.project.clone();
        // Aktive Clips von unten nach oben
        let active: Vec<&Clip> = project
            .timeline
            .tracks
            .iter()
            .rev()
            .filter(|tr| tr.kind == TrackKind::Video && !tr.muted)
            .filter_map(|tr| tr.clip_at(t))
            .filter(|c| project.media(&c.media_id).is_some_and(|m| !m.missing))
            .collect();

        // Decoder vorbereiten und auf den richtigen Zeitpunkt bringen
        for clip in &active {
            if !self.clips.contains_key(&clip.id) {
                let media = project.media(&clip.media_id).unwrap();
                let dec = VideoDecoder::open(&media.path, w, h)?;
                self.clips.insert(clip.id.clone(), ClipVideo { dec, still: media.info.is_still(), shown: None, next: None });
            }
            self.clips.get_mut(&clip.id).unwrap().frame_at(clip.source_time(t))?;
        }

        if self.compositor.is_none() {
            self.compositor = Some(Compositor::new().map_err(|e| eprintln!("GPU nicht verfügbar, einfache Vorschau: {e}")).ok());
        }
        let k = w as f32 / project.settings.width as f32; // Projektpixel → Leinwandpixel
        let layers: Vec<Layer> = active
            .iter()
            .filter_map(|clip| {
                let f = self.clips.get(&clip.id)?.shown.as_ref()?;
                let p = |n| clip.prop_at(n, t) as f32;
                Some(Layer {
                    rgba: &f.rgba,
                    width: f.width,
                    height: f.height,
                    corners: place(w as f32, h as f32, f.width as f32, f.height as f32, p(ParamName::X) * k, p(ParamName::Y) * k, p(ParamName::Scale), p(ParamName::Rotation)),
                    opacity: p(ParamName::Opacity),
                })
            })
            .collect();

        let rgba = match self.compositor.as_mut().unwrap() {
            Some(c) => c.compose(w, h, &layers),
            None => {
                let mut rgba = vec![0u8; (w * h * 4) as usize];
                rgba.chunks_exact_mut(4).for_each(|px| px[3] = 255);
                if let Some(top) = layers.last() {
                    blit_centered(top.rgba, top.width, top.height, &mut rgba, w, h);
                }
                rgba
            }
        };
        drop(layers);

        // Decoder von Clips, die gerade nicht laufen, freigeben (außer den nächsten pro Spur).
        let keep: Vec<String> = active.iter().map(|c| c.id.clone()).chain(self.upcoming_clips(t)).collect();
        self.clips.retain(|id, _| keep.contains(id));
        Ok(VideoFrame { pts: t, width: w, height: h, rgba })
    }

    /// Pro Videospur der nächste Clip nach `t` (Decoder schon vorhalten).
    fn upcoming_clips(&self, t: Time) -> Vec<String> {
        self.project
            .timeline
            .tracks
            .iter()
            .filter(|tr| tr.kind == TrackKind::Video)
            .filter_map(|tr| tr.clips.iter().find(|c| c.start > t).map(|c| c.id.clone()))
            .collect()
    }

    fn time_of(&self, index: i64) -> Time {
        self.project.settings.frame_rate.frame_to_time(index)
    }
}

/// Kopiert ein (bereits eingepasstes) Bild mittig auf die Leinwand.
fn blit_centered(src: &[u8], src_w: u32, src_h: u32, dst: &mut [u8], dw: u32, dh: u32) {
    let (sw, sh) = (src_w.min(dw), src_h.min(dh));
    let (ox, oy) = ((dw - sw) / 2, (dh - sh) / 2);
    let row = sw as usize * 4;
    for y in 0..sh as usize {
        let s = y * src_w as usize * 4;
        let d = ((oy as usize + y) * dw as usize + ox as usize) * 4;
        dst[d..d + row].copy_from_slice(&src[s..s + row]);
    }
}

impl VideoSource for TimelineVideo {
    fn seek(&mut self, t: Time) -> Result<Option<VideoFrame>, DecodeError> {
        let rate = self.project.settings.frame_rate;
        let index = rate.time_to_frame(t);
        self.next_index = index + 1;
        Ok(Some(self.render(t)?))
    }

    fn next_frame(&mut self) -> Result<Option<VideoFrame>, DecodeError> {
        self.project = self.shared.read().unwrap().clone();
        let t = self.time_of(self.next_index);
        if t >= self.project.timeline.duration() {
            return Ok(None);
        }
        self.next_index += 1;
        Ok(Some(self.render(t)?))
    }
}

// ---------------------------------------------------------------- Audio

struct ClipAudio {
    dec: AudioDecoder,
    speed: f64,
    buf: VecDeque<f32>,
    /// Quellzeit des nächsten Samples in `buf`/Decoder.
    next_src: Time,
    eof: bool,
}

pub struct TimelineAudio {
    shared: SharedProject,
    project: Arc<Project>,
    rate: u32,
    pos: Time,
    clips: HashMap<String, ClipAudio>,
}

impl TimelineAudio {
    pub fn new(shared: SharedProject, rate: u32) -> Self {
        let project = shared.read().unwrap().clone();
        Self { shared, project, rate, pos: Time::ZERO, clips: HashMap::new() }
    }

    fn tick(&self) -> i64 {
        TICKS_PER_SECOND / self.rate as i64
    }

    fn mix_clip(&mut self, clip: &Clip, out: &mut [f32], block_end: Time) -> Result<(), DecodeError> {
        let Some(media) = self.project.media(&clip.media_id).filter(|m| !m.missing && m.info.audio.is_some()) else {
            return Ok(());
        };
        let tick = self.tick();
        let from = clip.start.max(self.pos);
        let to = clip.end().min(block_end);
        let offset = ((from - self.pos).0 / tick) as usize;
        let count = (((to - from).0 + tick - 1) / tick) as usize;
        let count = count.min(BLOCK - offset);
        let expected = clip.source_time(from);
        // Ein Ausgabe-Sample entspricht `tick * speed` Quellzeit.
        let src_tick = tick as f64 * clip.speed;

        let needs_seek = self
            .clips
            .get(&clip.id)
            .is_none_or(|c| c.speed != clip.speed || (c.next_src - expected).0.abs() as f64 > src_tick * 2.0);
        if needs_seek {
            // Tempo über die Abtastrate: Quelle mit rate/speed decodieren und mit rate abspielen
            // (Tonhöhe ändert sich mit, wie bei einem Tonband).
            let mut dec = match self.clips.remove(&clip.id) {
                Some(c) if c.speed == clip.speed => c.dec,
                _ => AudioDecoder::open(&media.path, (self.rate as f64 / clip.speed).round() as u32)?,
            };
            dec.seek(expected)?;
            self.clips.insert(clip.id.clone(), ClipAudio { dec, speed: clip.speed, buf: VecDeque::new(), next_src: expected, eof: false });
        }
        let volume = clip.prop_at(ParamName::Volume, from) as f32;
        let ca = self.clips.get_mut(&clip.id).unwrap();
        while ca.buf.len() < count * 2 && !ca.eof {
            match ca.dec.next_chunk()? {
                Some(c) => ca.buf.extend(c.samples),
                None => ca.eof = true,
            }
        }
        for s in &mut out[offset * 2..(offset + count) * 2] {
            *s += ca.buf.pop_front().unwrap_or(0.0) * volume;
        }
        ca.next_src = ca.next_src + Time((count as f64 * src_tick).round() as i64);
        Ok(())
    }
}

impl AudioSource for TimelineAudio {
    fn seek(&mut self, t: Time) -> Result<(), DecodeError> {
        self.pos = t;
        self.clips.clear();
        Ok(())
    }

    fn next_chunk(&mut self) -> Result<Option<AudioChunk>, DecodeError> {
        self.project = self.shared.read().unwrap().clone();
        if self.pos >= self.project.timeline.duration() {
            return Ok(None);
        }
        let block_end = self.pos + Time(BLOCK as i64 * self.tick());
        let mut out = vec![0f32; BLOCK * 2];
        let project = self.project.clone();
        let active: Vec<&Clip> = project
            .timeline
            .tracks
            .iter()
            .filter(|t| !t.muted)
            .flat_map(|t| t.clips.iter())
            .filter(|c| c.start < block_end && self.pos < c.end())
            .collect();
        for clip in &active {
            self.mix_clip(clip, &mut out, block_end)?;
        }
        self.clips.retain(|id, _| active.iter().any(|c| &c.id == id));
        for s in &mut out {
            *s = s.clamp(-1.0, 1.0);
        }
        let chunk = AudioChunk { pts: self.pos, samples: out };
        self.pos = block_end;
        Ok(Some(chunk))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::probe::probe;
    use crate::test_media;
    use editor_core::project::Edit;

    fn secs(s: f64) -> Time {
        Time::from_seconds_f64(s)
    }

    /// Timeline: [0–2 s Video ab 5 s] [Lücke 2–3 s] [3–5 s Bild] ; Audio: Ton 0–3 s auf A1
    fn shared(p: Project) -> SharedProject {
        Arc::new(RwLock::new(Arc::new(p)))
    }

    fn project() -> Arc<Project> {
        let mut p = Project::new();
        let v = p.add_media(test_media("h264_1080p30_aac.mp4"), probe(&test_media("h264_1080p30_aac.mp4")).unwrap()).id.clone();
        let img = p.add_media(test_media("still_640x360.png"), probe(&test_media("still_640x360.png")).unwrap()).id.clone();
        let tone = p.add_media(test_media("tone_48k_mono.wav"), probe(&test_media("tone_48k_mono.wav")).unwrap()).id.clone();
        let (vt, at) = (p.timeline.tracks[0].id.clone(), p.timeline.tracks[1].id.clone());
        p.apply(&Edit::AddClip { track_id: vt.clone(), media_id: v, start: Time::ZERO, source_in: Some(secs(5.0)), source_out: Some(secs(7.0)) }).unwrap();
        p.apply(&Edit::AddClip { track_id: vt, media_id: img, start: secs(3.0), source_in: None, source_out: Some(secs(2.0)) }).unwrap();
        p.apply(&Edit::AddClip { track_id: at, media_id: tone, start: Time::ZERO, source_in: None, source_out: None }).unwrap();
        Arc::new(p)
    }

    fn is_black(f: &VideoFrame) -> bool {
        f.rgba.chunks_exact(4).all(|p| p[0] == 0 && p[1] == 0 && p[2] == 0)
    }

    #[test]
    fn plays_clips_gap_and_still_in_order() {
        let p = project();
        let mut v = TimelineVideo::new(shared((*p).clone()), 480, 270);
        let first = v.seek(Time::ZERO).unwrap().unwrap();
        assert_eq!((first.width, first.height), (480, 270));
        assert!(!is_black(&first));
        let mut frames = vec![first];
        while let Some(f) = v.next_frame().unwrap() {
            frames.push(f);
        }
        assert_eq!(frames.len(), 150, "5 s bei 30 fps");
        assert!(frames.windows(2).all(|w| w[0].pts < w[1].pts));
        assert!(is_black(&frames[75]), "Lücke bei 2,5 s ist schwarz");
        assert!(!is_black(&frames[120]), "Bild bei 4 s");
        // Bild 640×360 wird auf 480×270 eingepasst → füllt die Leinwand
        assert!(frames[120].rgba[..4] != [0, 0, 0, 255]);
    }

    #[test]
    fn seek_shows_same_frame_as_sequential_playback() {
        let p = project();
        let mut seq = TimelineVideo::new(shared((*p).clone()), 480, 270);
        seq.seek(Time::ZERO).unwrap();
        let mut at_1s = None;
        for i in 1..=30 {
            let f = seq.next_frame().unwrap().unwrap();
            if i == 30 {
                at_1s = Some(f);
            }
        }
        let mut jump = TimelineVideo::new(shared((*p).clone()), 480, 270);
        let f = jump.seek(secs(1.0)).unwrap().unwrap();
        assert_eq!(f.rgba, at_1s.unwrap().rgba);
    }

    fn rms(s: &[f32]) -> f32 {
        (s.iter().map(|x| x * x).sum::<f32>() / s.len() as f32).sqrt()
    }

    #[test]
    fn mixes_audio_of_video_and_audio_track() {
        let p = project();
        let mut a = TimelineAudio::new(shared((*p).clone()), 48_000);
        a.seek(Time::ZERO).unwrap();
        let mut all = vec![];
        while let Some(c) = a.next_chunk().unwrap() {
            all.extend(c.samples);
        }
        let secs_total = all.len() as f64 / 2.0 / 48_000.0;
        assert!((secs_total - 5.0).abs() < 0.03, "{secs_total}");
        let at = |s: f64| &all[(s * 96_000.0) as usize..(s * 96_000.0) as usize + 4800];
        let both = rms(at(1.0));
        let tone_only = rms(at(2.5));
        let silent = rms(at(4.0));
        assert!(both > tone_only, "zwei Quellen lauter als eine: {both} vs {tone_only}");
        assert!(tone_only > 0.02, "Ton hörbar: {tone_only}");
        assert!(silent < 0.001, "Bild hat keinen Ton: {silent}");
    }

    #[test]
    fn audio_seek_mid_clip() {
        let p = project();
        let mut a = TimelineAudio::new(shared((*p).clone()), 48_000);
        a.seek(secs(4.5)).unwrap();
        let c = a.next_chunk().unwrap().unwrap();
        assert_eq!(c.pts, secs(4.5));
        a.seek(secs(5.0)).unwrap();
        assert!(a.next_chunk().unwrap().is_none(), "Ende der Timeline");
    }

    #[test]
    fn timeline_player_starts_at_given_position() {
        let player = timeline_player(shared((*project()).clone()), None, 480, 270, secs(3.5)).unwrap();
        player.wait_frame_ready(std::time::Duration::from_secs(2));
        assert_eq!(player.duration(), secs(5.0));
        let f = player.current_frame().unwrap();
        assert_eq!(f.pts, secs(3.5));
    }

    /// x-Schwerpunkt der Pixel, in denen sich zwei Bilder unterscheiden.
    fn diff_centroid_x(a: &VideoFrame, b: &VideoFrame) -> Option<f64> {
        let (mut sum, mut n) = (0.0, 0usize);
        for (i, (pa, pb)) in a.rgba.chunks_exact(4).zip(b.rgba.chunks_exact(4)).enumerate() {
            if pa.iter().zip(pb).any(|(x, y)| x.abs_diff(*y) > 40) {
                sum += (i % a.width as usize) as f64;
                n += 1;
            }
        }
        (n > 50).then(|| sum / n as f64)
    }

    #[test]
    fn picture_in_picture_with_animated_position() {
        let mut p = (*project()).clone();
        p.apply(&Edit::AddTrack { kind: TrackKind::Video }).unwrap();
        let v2 = p.timeline.tracks[0].id.clone();
        let img = p.media[1].id.clone();
        p.apply(&Edit::AddClip { track_id: v2, media_id: img, start: Time::ZERO, source_in: None, source_out: Some(secs(2.0)) }).unwrap();
        let pip = p.timeline.tracks[0].clips[0].id.clone();
        let set = |p: &mut Project, param, value, at| p.apply(&Edit::SetParam { clip_id: pip.clone(), param, value, at: secs(at) }).unwrap();
        set(&mut p, ParamName::Scale, 0.25, 0.0);
        p.apply(&Edit::AddKeyframe { clip_id: pip.clone(), param: ParamName::X, at: Time::ZERO }).unwrap();
        set(&mut p, ParamName::X, -600.0, 0.0);
        set(&mut p, ParamName::X, 600.0, 1.5);

        let mut without = p.clone();
        set(&mut without, ParamName::Opacity, 0.0, 0.0);
        let render = |p: &Project, t: f64| TimelineVideo::new(shared(p.clone()), 480, 270).seek(secs(t)).unwrap().unwrap();
        let start = diff_centroid_x(&render(&p, 0.0), &render(&without, 0.0)).expect("Bild-in-Bild sichtbar");
        let mid = diff_centroid_x(&render(&p, 0.75), &render(&without, 0.75)).unwrap();
        let end = diff_centroid_x(&render(&p, 1.5), &render(&without, 1.5)).unwrap();
        // −600 / 0 / +600 Projektpixel = −150 / 0 / +150 Leinwandpixel um die Mitte (240)
        assert!((start - 90.0).abs() < 25.0, "Start {start}");
        assert!((mid - 240.0).abs() < 25.0, "Mitte {mid}");
        assert!((end - 390.0).abs() < 25.0, "Ende {end}");
    }

    #[test]
    fn volume_and_speed_affect_audio() {
        let mut p = (*project()).clone();
        let tone = p.timeline.tracks[1].clips[0].id.clone();
        p.apply(&Edit::SetParam { clip_id: tone, param: ParamName::Volume, value: 0.0, at: Time::ZERO }).unwrap();
        let video = p.timeline.tracks[0].clips[0].id.clone();
        p.apply(&Edit::SetSpeed { clip_id: video, speed: 2.0 }).unwrap(); // 2 s Quelle → 1 s
        let mut a = TimelineAudio::new(shared(p), 48_000);
        a.seek(Time::ZERO).unwrap();
        let mut all = vec![];
        while let Some(c) = a.next_chunk().unwrap() {
            all.extend(c.samples);
        }
        let at = |s: f64| &all[(s * 96_000.0) as usize..(s * 96_000.0) as usize + 4800];
        assert!(rms(at(0.5)) > 0.02, "Video-Ton im schnellen Clip hörbar");
        assert!(rms(at(1.5)) < 0.001, "danach nur der stumm geschaltete Ton");
    }

    #[test]
    fn live_project_update_shows_new_state() {
        let handle = shared((*project()).clone());
        let mut v = TimelineVideo::new(handle.clone(), 480, 270);
        let before = v.seek(secs(0.5)).unwrap().unwrap();
        let mut p = (**handle.read().unwrap()).clone();
        let clip = p.timeline.tracks[0].clips[0].id.clone();
        p.apply(&Edit::SetParam { clip_id: clip, param: ParamName::Opacity, value: 0.0, at: Time::ZERO }).unwrap();
        *handle.write().unwrap() = Arc::new(p);
        let after = v.seek(secs(0.5)).unwrap().unwrap();
        assert!(!is_black(&before) && is_black(&after), "Änderung sofort sichtbar");
    }

    #[test]
    fn canvas_follows_project_format() {
        let mut p = Project::new();
        p.settings.width = 1080;
        p.settings.height = 1920;
        assert_eq!(canvas_size(&p, 960, 540), (302, 540));
    }
}
