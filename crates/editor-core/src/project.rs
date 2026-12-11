//! Projektmodell: Medien, Spuren, Clips und alle Bearbeitungen der Timeline.
//!
//! Regeln:
//! - Clips auf einer Spur überlappen sich nie und sind nach Startzeit sortiert.
//! - Videospuren nehmen Medien mit Bild, Audiospuren Medien mit Ton.
//! - Jede Änderung läuft über [`Edit`] und [`Project::apply`]; schlägt sie fehl, bleibt alles unverändert.

use crate::anim::{Easing, Keyframe, Param};
use crate::media::MediaInfo;
use crate::time::{FrameRate, TICKS_PER_SECOND, Time};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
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
    /// Von Meldori erzeugt (z. B. umgedrehte Kopie für „Rückwärts“); im Medienpool ausgeblendet.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub generated: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TrackKind {
    Video,
    Audio,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Clip {
    pub id: String,
    pub media_id: String,
    /// Position auf der Timeline.
    pub start: Time,
    /// Ausschnitt aus der Quelle.
    pub source_in: Time,
    pub source_out: Time,
    /// Abspielgeschwindigkeit (1 = normal, 2 = doppelt so schnell).
    #[serde(default = "one")]
    pub speed: f64,
    #[serde(default)]
    pub props: ClipProps,
    /// Effektkette, wird von oben nach unten angewendet.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<EffectInstance>,
    /// Übergang vom vorherigen Clip derselben Spur (nur wirksam, wenn dieser direkt anschließt).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transition_in: Option<Transition>,
    /// Erzeugter Inhalt (Text, Farbfläche …) statt einer Mediendatei; `media_id` ist dann leer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub generator: Option<Generator>,
    /// Einblenden am Anfang / Ausblenden am Ende (Timeline-Dauer). Wirkt auf Deckkraft und
    /// Lautstärke, zusätzlich zu Keyframes.
    #[serde(default, skip_serializing_if = "Time::is_zero")]
    pub fade_in: Time,
    #[serde(default, skip_serializing_if = "Time::is_zero")]
    pub fade_out: Time,
    /// Standbild: zeigt für die ganze Dauer das Bild bei `source_in`, ohne Ton.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hold: bool,
    /// Rückwärts: Der Clip spielt eine umgedrehte Kopie; hier steht, woraus sie entstand.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reversed_from: Option<ReverseOrigin>,
    /// Wie der Clip mit den Spuren darunter verrechnet wird.
    #[serde(default, skip_serializing_if = "BlendMode::is_normal")]
    pub blend: BlendMode,
    /// Geschwindigkeitsrampe: Stützpunkte in Quellzeit, dazwischen ändert sich das Tempo
    /// gleichmäßig. Leer = feste Geschwindigkeit `speed`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ramp: Vec<RampPoint>,
}

/// Stützpunkt einer Geschwindigkeitsrampe.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RampPoint {
    /// Stelle im Quellmaterial (Sekunden)
    pub src: f64,
    /// Tempo an dieser Stelle (1 = normal)
    pub speed: f64,
}

/// Füllmethode eines Clips.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BlendMode {
    #[default]
    Normal,
    Multiply,
    Screen,
    Overlay,
    SoftLight,
    Add,
    Darken,
    Lighten,
    Difference,
}

impl BlendMode {
    pub const ALL: [BlendMode; 9] = [Self::Normal, Self::Multiply, Self::Screen, Self::Overlay, Self::SoftLight, Self::Add, Self::Darken, Self::Lighten, Self::Difference];
    pub fn is_normal(&self) -> bool {
        *self == Self::Normal
    }
    /// Nummer für den Compositor (0 = normal).
    pub fn index(self) -> u32 {
        Self::ALL.iter().position(|m| *m == self).unwrap_or(0) as u32
    }
    pub fn key(self) -> &'static str {
        ["normal", "multiply", "screen", "overlay", "softLight", "add", "darken", "lighten", "difference"][self.index() as usize]
    }
    pub fn from_key(k: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.key().eq_ignore_ascii_case(k))
    }
}

/// Eine Untertitel-Zeile (Timeline-Zeit).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleLine {
    pub start: Time,
    pub end: Time,
    pub text: String,
}

/// Untertitel einer Spur als SRT-Text.
pub fn to_srt(track: &Track) -> String {
    let stamp = |t: Time| {
        let ms = (t.as_seconds_f64() * 1000.0).round() as i64;
        format!("{:02}:{:02}:{:02},{:03}", ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000)
    };
    let mut out = String::new();
    let mut n = 0;
    for c in &track.clips {
        let Some(Generator::Text(spec)) = &c.generator else { continue };
        n += 1;
        out.push_str(&format!("{n}\n{} --> {}\n{}\n\n", stamp(c.start), stamp(c.end()), spec.text.trim()));
    }
    out
}

/// Ursprung eines rückwärts laufenden Clips (zum Zurückschalten).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReverseOrigin {
    pub media_id: String,
    pub source_in: Time,
    pub source_out: Time,
}

/// Inhalt, der nicht aus einer Datei kommt.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Generator {
    /// Text, vom Host gesetzt und gerendert.
    Text(TextSpec),
    /// WGSL-Generator-Plugin (Farbfläche, Verlauf, Form …).
    Plugin { plugin_id: String, plugin_version: String, #[serde(default)] params: PluginParams },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TextAlign {
    Left,
    #[default]
    Center,
    Right,
}

/// Ein-/Ausblend-Animationen für Text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TextAnimation {
    #[default]
    None,
    Fade,
    SlideUp,
    SlideLeft,
    Pop,
    Typewriter,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TextSpec {
    pub text: String,
    pub font: String,
    /// Schriftgröße in Projektpixeln
    pub size: f64,
    pub color: [f64; 4],
    pub bold: bool,
    pub italic: bool,
    pub align: TextAlign,
    pub outline_color: [f64; 4],
    /// Umrissbreite in Projektpixeln (0 = keiner)
    pub outline_width: f64,
    /// Hintergrundkasten (Alpha 0 = keiner)
    pub box_color: [f64; 4],
    pub animation_in: TextAnimation,
    pub animation_out: TextAnimation,
    pub animation_duration: Time,
}

impl Default for TextSpec {
    fn default() -> Self {
        Self {
            text: "Titel".into(),
            font: "Segoe UI".into(),
            size: 96.0,
            color: [1.0, 1.0, 1.0, 1.0],
            bold: true,
            italic: false,
            align: TextAlign::Center,
            outline_color: [0.0, 0.0, 0.0, 1.0],
            outline_width: 0.0,
            box_color: [0.0, 0.0, 0.0, 0.0],
            animation_in: TextAnimation::Fade,
            animation_out: TextAnimation::Fade,
            animation_duration: Time(TICKS_PER_SECOND / 2),
        }
    }
}

fn is_one(v: &f64) -> bool {
    *v == 1.0
}

fn is_zero_f(v: &f64) -> bool {
    *v == 0.0
}

fn one() -> f64 {
    1.0
}

fn yes() -> bool {
    true
}

/// Parameterwerte eines Plugins: pro Name die Komponenten (1 Zahl, 2 bei Punkt, 4 bei Farbe),
/// jede einzeln animierbar.
pub type PluginParams = BTreeMap<String, Vec<Param>>;

/// Ein kopierter Clip samt Spur, von der er stammt.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PasteItem {
    pub track_id: String,
    pub clip: Clip,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EffectInstance {
    pub id: String,
    pub plugin_id: String,
    pub plugin_version: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default)]
    pub params: PluginParams,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Transition {
    pub plugin_id: String,
    pub plugin_version: String,
    /// Gesamtdauer; der Übergang liegt mittig über dem Schnitt.
    pub duration: Time,
    #[serde(default)]
    pub params: PluginParams,
}

/// Werte aller Parameter zum Quellzeitpunkt `t`.
pub fn plugin_values(params: &PluginParams, t: Time) -> BTreeMap<String, Vec<f64>> {
    params.iter().map(|(k, v)| (k.clone(), v.iter().map(|p| p.at(t)).collect())).collect()
}

fn constant_params(values: &BTreeMap<String, Vec<f64>>) -> PluginParams {
    values.iter().map(|(k, v)| (k.clone(), v.iter().map(|x| Param::constant(*x)).collect())).collect()
}

/// Animierbare Eigenschaften eines Clips.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ClipProps {
    /// Verschiebung in Projektpixeln (0/0 = Mitte).
    pub x: Param,
    pub y: Param,
    /// 1 = Bild passt genau ins Projektformat.
    pub scale: Param,
    /// Grad, im Uhrzeigersinn.
    pub rotation: Param,
    /// 0–1
    pub opacity: Param,
    /// 0–2 (1 = Originallautstärke)
    pub volume: Param,
    /// Zuschnitt je Seite als Anteil des Bildes (0–0,95). Der Rest bleibt an seinem Platz.
    pub crop_left: Param,
    pub crop_right: Param,
    pub crop_top: Param,
    pub crop_bottom: Param,
}

impl Default for ClipProps {
    fn default() -> Self {
        Self {
            x: Param::constant(0.0),
            y: Param::constant(0.0),
            scale: Param::constant(1.0),
            rotation: Param::constant(0.0),
            opacity: Param::constant(1.0),
            volume: Param::constant(1.0),
            crop_left: Param::constant(0.0),
            crop_right: Param::constant(0.0),
            crop_top: Param::constant(0.0),
            crop_bottom: Param::constant(0.0),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ParamName {
    X,
    Y,
    Scale,
    Rotation,
    Opacity,
    Volume,
    CropLeft,
    CropRight,
    CropTop,
    CropBottom,
}

impl ParamName {
    /// Alle Eigenschaften (Reihenfolge wie im Inspektor)
    pub const ALL: [ParamName; 10] = [
        ParamName::X,
        ParamName::Y,
        ParamName::Scale,
        ParamName::Rotation,
        ParamName::Opacity,
        ParamName::Volume,
        ParamName::CropLeft,
        ParamName::CropRight,
        ParamName::CropTop,
        ParamName::CropBottom,
    ];

    /// Erlaubter Wertebereich.
    pub fn range(self) -> (f64, f64) {
        match self {
            ParamName::X | ParamName::Y => (-100_000.0, 100_000.0),
            ParamName::Scale => (0.01, 20.0),
            ParamName::Rotation => (-36_000.0, 36_000.0),
            ParamName::Opacity => (0.0, 1.0),
            ParamName::Volume => (0.0, 2.0),
            ParamName::CropLeft | ParamName::CropRight | ParamName::CropTop | ParamName::CropBottom => (0.0, 0.95),
        }
    }
}

impl ClipProps {
    pub fn get(&self, name: ParamName) -> &Param {
        match name {
            ParamName::X => &self.x,
            ParamName::Y => &self.y,
            ParamName::Scale => &self.scale,
            ParamName::Rotation => &self.rotation,
            ParamName::Opacity => &self.opacity,
            ParamName::Volume => &self.volume,
            ParamName::CropLeft => &self.crop_left,
            ParamName::CropRight => &self.crop_right,
            ParamName::CropTop => &self.crop_top,
            ParamName::CropBottom => &self.crop_bottom,
        }
    }
    pub fn get_mut(&mut self, name: ParamName) -> &mut Param {
        match name {
            ParamName::X => &mut self.x,
            ParamName::Y => &mut self.y,
            ParamName::Scale => &mut self.scale,
            ParamName::Rotation => &mut self.rotation,
            ParamName::Opacity => &mut self.opacity,
            ParamName::Volume => &mut self.volume,
            ParamName::CropLeft => &mut self.crop_left,
            ParamName::CropRight => &mut self.crop_right,
            ParamName::CropTop => &mut self.crop_top,
            ParamName::CropBottom => &mut self.crop_bottom,
        }
    }
}

pub const MIN_SPEED: f64 = 0.1;
pub const MAX_SPEED: f64 = 10.0;

impl Clip {
    /// Länge auf der Timeline (Quellausschnitt geteilt durch Geschwindigkeit).
    pub fn duration(&self) -> Time {
        if self.ramp.is_empty() {
            return Time(((self.source_out - self.source_in).0 as f64 / self.speed).round() as i64);
        }
        Time::from_seconds_f64(self.ramp_time(self.source_in.as_seconds_f64(), self.source_out.as_seconds_f64()))
    }
    pub fn end(&self) -> Time {
        self.start + self.duration()
    }
    /// Quellzeit für einen Timeline-Zeitpunkt (auch außerhalb des Clips, dann weitergerechnet).
    pub fn source_time(&self, t: Time) -> Time {
        if self.hold {
            return self.source_in;
        }
        if self.ramp.is_empty() {
            return self.source_in + Time(((t - self.start).0 as f64 * self.speed).round() as i64);
        }
        Time::from_seconds_f64(self.ramp_source(self.source_in.as_seconds_f64(), (t - self.start).as_seconds_f64()))
    }
    /// Timeline-Zeitpunkt, an dem die Quellzeit `src` gezeigt wird (Umkehrung von [`Self::source_time`]).
    pub fn timeline_time(&self, src: Time) -> Time {
        if self.ramp.is_empty() {
            return self.start + Time(((src - self.source_in).0 as f64 / self.speed).round() as i64);
        }
        let (a, b) = (self.source_in.as_seconds_f64(), src.as_seconds_f64());
        let d = if b >= a { self.ramp_time(a, b) } else { -self.ramp_time(b, a) };
        self.start + Time::from_seconds_f64(d)
    }
    /// Tempo an der Quellstelle `src` (Sekunden).
    pub fn speed_at_source(&self, src: f64) -> f64 {
        let r = &self.ramp;
        let Some(first) = r.first() else { return self.speed };
        if src <= first.src {
            return first.speed;
        }
        for w in r.windows(2) {
            if src <= w[1].src {
                let k = (src - w[0].src) / (w[1].src - w[0].src).max(1e-9);
                return w[0].speed + (w[1].speed - w[0].speed) * k;
            }
        }
        r.last().unwrap().speed
    }
    /// Abschnitte der Rampe zwischen `a` und `b` (Quellsekunden): (von, bis, Tempo von, Tempo bis).
    fn ramp_segments(&self, a: f64, b: f64) -> Vec<(f64, f64, f64, f64)> {
        let mut cuts = vec![a];
        cuts.extend(self.ramp.iter().map(|p| p.src).filter(|x| *x > a && *x < b));
        cuts.push(b);
        cuts.windows(2).map(|w| (w[0], w[1], self.speed_at_source(w[0]), self.speed_at_source(w[1]))).collect()
    }
    /// Timeline-Sekunden, um die Quelle von `a` bis `b` abzuspielen (a ≤ b): ∫ dx / v(x).
    fn ramp_time(&self, a: f64, b: f64) -> f64 {
        self.ramp_segments(a, b)
            .into_iter()
            .map(|(p, q, vp, vq)| {
                let k = (vq - vp) / (q - p).max(1e-12);
                if k.abs() < 1e-9 { (q - p) / vp } else { (vq / vp).ln() / k }
            })
            .sum()
    }
    /// Quellstelle nach `dt` Timeline-Sekunden ab der Quellstelle `a` (dt darf negativ sein).
    fn ramp_source(&self, a: f64, dt: f64) -> f64 {
        if dt < 0.0 {
            // vor dem Anfang: mit dem Anfangstempo weiter
            return a + dt * self.speed_at_source(a);
        }
        let mut x = a;
        let mut left = dt;
        let mut bounds: Vec<f64> = self.ramp.iter().map(|p| p.src).filter(|s| *s > a).collect();
        bounds.push(f64::INFINITY);
        for q in bounds {
            let vp = self.speed_at_source(x);
            if q.is_infinite() {
                return x + left * vp;
            }
            let vq = self.speed_at_source(q);
            let k = (vq - vp) / (q - x).max(1e-12);
            let seg = if k.abs() < 1e-9 { (q - x) / vp } else { (vq / vp).ln() / k };
            if left <= seg {
                return if k.abs() < 1e-9 { x + left * vp } else { x + vp * ((k * left).exp() - 1.0) / k };
            }
            left -= seg;
            x = q;
        }
        x
    }

    /// Wert einer Eigenschaft zum Timeline-Zeitpunkt `t`.
    /// Faktor der Blenden bei `t` (0–1), linear.
    pub fn fade_at(&self, t: Time) -> f64 {
        let (fi, fo) = (self.fade_in.0.clamp(0, self.duration().0) as f64, self.fade_out.0.clamp(0, self.duration().0) as f64);
        let since = (t - self.start).0 as f64;
        let until = (self.end() - t).0 as f64;
        let mut f: f64 = 1.0;
        if fi > 0.0 {
            f = f.min(since / fi);
        }
        if fo > 0.0 {
            f = f.min(until / fo);
        }
        f.clamp(0.0, 1.0)
    }

    pub fn prop_at(&self, name: ParamName, t: Time) -> f64 {
        self.props.get(name).at(self.source_time(t))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Track {
    pub id: String,
    pub kind: TrackKind,
    #[serde(default)]
    pub muted: bool,
    /// Spur mit automatisch erstellten Untertiteln (für den Untertitel-Editor und SRT)
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub subtitles: bool,
    pub clips: Vec<Clip>,
    /// Mischpult: Pegel der Spur (1 = unverändert, bis 2)
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub volume: f64,
    /// Mischpult: Stereo-Position (−1 links … 1 rechts)
    #[serde(default, skip_serializing_if = "is_zero_f")]
    pub pan: f64,
    /// Mischpult: Solo – sind Spuren auf Solo, klingen nur diese
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub solo: bool,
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

    /// Clip direkt vor `clips[index]`, falls er genau am Start anschließt.
    pub fn previous_adjacent(&self, index: usize) -> Option<&Clip> {
        let b = self.clips.get(index)?;
        let a = self.clips.get(index.checked_sub(1)?)?;
        ((a.end() - b.start).0.abs() <= 1).then_some(a)
    }

    /// Aktiver Übergang zum Zeitpunkt `t`: (vorheriger Clip, Clip mit Übergang, Übergang, Fortschritt 0–1).
    pub fn transition_at(&self, t: Time) -> Option<(&Clip, &Clip, &Transition, f64)> {
        self.clips.iter().enumerate().find_map(|(i, b)| {
            let tr = b.transition_in.as_ref()?;
            let half = Time(tr.duration.0 / 2);
            let begin = b.start - half;
            if t < begin || t >= begin + tr.duration {
                return None;
            }
            let a = self.previous_adjacent(i)?;
            Some((a, b, tr, (t - begin).0 as f64 / tr.duration.0 as f64))
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Timeline {
    pub tracks: Vec<Track>,
    /// Marker (z. B. Kapitel), nach Zeit sortiert
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub markers: Vec<Marker>,
}

/// Marke auf der Timeline, z. B. ein YouTube-Kapitel.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Marker {
    pub id: String,
    pub time: Time,
    #[serde(default)]
    pub label: String,
    /// Taktschlag aus der Takt-Erkennung: nur zum Einrasten, kein Kapitel
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub beat: bool,
}

impl Timeline {
    /// Kapitelliste für YouTube („0:00 Titel“ je Zeile). YouTube verlangt ein Kapitel bei 0:00.
    pub fn youtube_chapters(&self) -> String {
        let fmt = |t: Time| {
            let s = t.as_seconds_f64().floor() as i64;
            if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
        };
        let mut lines = vec![];
        let chapters: Vec<&Marker> = self.markers.iter().filter(|m| !m.beat).collect();
        if chapters.first().is_none_or(|m| m.time.as_seconds_f64() >= 1.0) {
            lines.push("0:00 Intro".to_string());
        }
        for (k, m) in chapters.into_iter().enumerate() {
            let label = if m.label.trim().is_empty() { format!("Kapitel {}", k + 1) } else { m.label.trim().to_string() };
            lines.push(format!("{} {label}", fmt(m.time)));
        }
        lines.join("\n")
    }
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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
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
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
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
    /// Ton eines Video-Clips als eigenen Clip auf eine freie Audiospur legen (sonst neue Spur);
    /// der Video-Clip wird stumm.
    DetachAudio { clip_id: String },
    /// Marker setzen (Bezeichnung leer = „Kapitel n“).
    AddMarker { time: Time, label: String },
    /// Marker verschieben oder umbenennen.
    SetMarker { id: String, time: Time, label: String },
    RemoveMarker { id: String },
    /// Taktschläge als Marker setzen; ersetzt vorhandene Taktmarker (leere Liste = alle entfernen).
    SetBeatMarkers { times: Vec<Time> },
    /// Bereiche (Timeline-Zeit) aus einem Clip herausschneiden; der Rest rückt zusammen, spätere
    /// Clips derselben Spur rücken nach (z. B. „Stille entfernen“).
    CutRanges { clip_id: String, ranges: Vec<(Time, Time)> },
    /// Clips löschen; mit `ripple` rücken spätere Clips derselben Spur nach.
    DeleteClips { clip_ids: Vec<String>, ripple: bool },
    /// Eigenschaft setzen. Ist sie animiert, wird am Timeline-Zeitpunkt `at` ein Keyframe gesetzt.
    SetParam { clip_id: String, param: ParamName, value: f64, at: Time },
    /// Keyframe mit dem aktuellen Wert am Zeitpunkt `at` anlegen.
    AddKeyframe { clip_id: String, param: ParamName, at: Time },
    RemoveKeyframe { clip_id: String, param: ParamName, at: Time },
    /// Verlauf ab einem Keyframe (linear, langsam an/aus, halten …).
    SetKeyframeEasing { clip_id: String, param: ParamName, at: Time, easing: Easing },
    /// Geschwindigkeit ändern (Clip wird länger/kürzer, Start bleibt).
    SetSpeed { clip_id: String, speed: f64 },
    /// Neue Spur: Videospuren kommen oben dazu, Audiospuren unten.
    AddTrack { kind: TrackKind },
    /// Medium ablegen (Ziehen aus dem Medienpool): auf `track_id`, sonst auf eine andere Spur
    /// derselben Art mit Platz, sonst auf eine neue Spur. Immer genau bei `start`.
    PlaceMedia { media_id: String, track_id: String, start: Time },
    /// Untertitel als neue Spur ganz oben anlegen: je Zeile ein Textclip im Stil `style`,
    /// senkrecht bei `y` (Projektpixel, 0 = Mitte). Überlappungen werden gekürzt.
    AddSubtitles { lines: Vec<SubtitleLine>, style: TextSpec, y: f64 },
    /// Alle Keyframes einer Eigenschaft ersetzen (Zeiten in Quellzeit), z. B. von der Automatik.
    /// Leere Liste = Keyframes entfernen, Wert bleibt `value`.
    SetKeyframes { clip_id: String, param: ParamName, value: f64, keyframes: Vec<Keyframe> },
    /// Kurveneditor: alle Keyframes einer Eigenschaft ersetzen (Zeiten in Quellzeit).
    SetCurve { clip_id: String, param: ParamName, keyframes: Vec<Keyframe> },
    /// Standbild bei `at` einfügen: Clip wird dort geteilt, dazwischen steht das Bild für
    /// `duration`; alles Spätere auf der Spur rückt nach hinten.
    InsertFreezeFrame { clip_id: String, at: Time, duration: Time },
    /// Quelle eines Clips austauschen (Rückwärts an/aus). Länge bleibt gleich.
    ReplaceSource { clip_id: String, media_id: String, source_in: Time, source_out: Time, reversed_from: Option<ReverseOrigin> },
    /// Ein-/Ausblenden eines Clips (Timeline-Dauer). Zu lange Werte werden gekürzt.
    SetFades { clip_id: String, fade_in: Time, fade_out: Time },
    SetBlend { clip_id: String, blend: BlendMode },
    /// Neuer Quellausschnitt; der Anfang bleibt, spätere Clips der Spur rücken mit.
    RippleTrim { clip_id: String, source_in: Time, source_out: Time },
    /// Schnitt zwischen dem Clip und dem direkt folgenden auf `at` verschieben.
    RollEdit { clip_id: String, at: Time },
    /// Inhalt im Clip verschieben (Lage und Länge bleiben), `offset` in Quellzeit.
    Slip { clip_id: String, offset: Time },
    /// Clip zwischen seinen Nachbarn verschieben: der vordere wird länger/kürzer, der hintere
    /// beginnt entsprechend später/früher (`offset` in Timeline-Zeit).
    Slide { clip_id: String, offset: Time },
    /// Geschwindigkeitsrampe setzen (leer = wieder feste Geschwindigkeit).
    SetRamp { clip_id: String, points: Vec<RampPoint> },
    /// Spur stummschalten (Audio) bzw. ausblenden (Video).
    SetTrackMuted { track_id: String, muted: bool },
    /// Mischpult einer Spur; nur angegebene Werte ändern sich.
    SetTrackMix {
        track_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        volume: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pan: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        solo: Option<bool>,
    },
    /// Kopierte Clips einfügen. Abstände untereinander bleiben, der früheste beginnt bei `start`.
    /// Jeder Clip kommt auf seine Ursprungsspur (bzw. `target_track`, falls alle von einer Spur
    /// stammen); ist dort kein Platz, entsteht eine neue Spur. Clips und Effekte bekommen neue IDs.
    PasteClips { items: Vec<PasteItem>, start: Time, target_track: Option<String> },
    /// Nur leere Spuren, und nicht die letzte ihrer Art.
    RemoveTrack { track_id: String },
    /// Effekt anhängen (oder an `index` einfügen). `params` sind die Startwerte (Standardwerte des Plugins).
    AddEffect { clip_id: String, plugin_id: String, plugin_version: String, params: BTreeMap<String, Vec<f64>>, index: Option<usize> },
    /// Effekt mit fertig animierten Parametern anhängen (z. B. Stabilisieren); ersetzt einen
    /// vorhandenen Effekt desselben Plugins.
    AddEffectAnimated { clip_id: String, plugin_id: String, plugin_version: String, params: PluginParams },
    RemoveEffect { clip_id: String, effect_id: String },
    MoveEffect { clip_id: String, effect_id: String, index: usize },
    SetEffectEnabled { clip_id: String, effect_id: String, enabled: bool },
    /// Komponente eines Effektparameters setzen (animiert → Keyframe am Zeitpunkt `at`).
    SetEffectParam { clip_id: String, effect_id: String, name: String, component: usize, value: f64, at: Time },
    /// Keyframe für alle Komponenten eines Effektparameters setzen bzw. entfernen.
    AddEffectKeyframe { clip_id: String, effect_id: String, name: String, at: Time },
    RemoveEffectKeyframe { clip_id: String, effect_id: String, name: String, at: Time },
    /// Übergang vom vorherigen (direkt anschließenden) Clip setzen oder ersetzen.
    SetTransition { clip_id: String, plugin_id: String, plugin_version: String, duration: Time, params: BTreeMap<String, Vec<f64>> },
    SetTransitionParam { clip_id: String, name: String, component: usize, value: f64 },
    RemoveTransition { clip_id: String },
    /// Generator-Clip (Text, Farbfläche …) anlegen. Ohne `track_id` kommt eine neue Videospur oben dazu.
    AddGenerator { track_id: Option<String>, start: Time, duration: Time, generator: Generator },
    /// Text eines Textclips ersetzen (komplette Beschreibung).
    SetText { clip_id: String, text: TextSpec },
    /// Parameter eines Generator-Plugins setzen.
    SetGeneratorParam { clip_id: String, name: String, component: usize, value: f64 },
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
            Edit::DetachAudio { .. } => "Audio trennen",
            Edit::AddMarker { .. } => "Marker setzen",
            Edit::SetMarker { .. } => "Marker ändern",
            Edit::RemoveMarker { .. } => "Marker entfernen",
            Edit::SetBeatMarkers { times } if times.is_empty() => "Taktmarker entfernen",
            Edit::SetBeatMarkers { .. } => "Taktmarker setzen",
            Edit::CutRanges { .. } => "Stellen herausschneiden",
            Edit::DeleteClips { .. } => "Clips löschen",
            Edit::SetParam { .. } => "Eigenschaft ändern",
            Edit::AddKeyframe { .. } => "Keyframe setzen",
            Edit::RemoveKeyframe { .. } => "Keyframe entfernen",
            Edit::SetKeyframeEasing { .. } => "Verlauf ändern",
            Edit::SetSpeed { .. } => "Geschwindigkeit ändern",
            Edit::SetTrackMuted { muted: true, .. } => "Spur stummschalten",
            Edit::SetTrackMuted { .. } => "Spur einschalten",
            Edit::SetTrackMix { .. } => "Mischpult",
            Edit::Slide { .. } => "Clip zwischen Nachbarn schieben",
            Edit::SetRamp { .. } => "Geschwindigkeitsrampe",
            Edit::PasteClips { .. } => "Einfügen",
            Edit::SetFades { .. } => "Blende ändern",
            Edit::SetBlend { .. } => "Füllmethode ändern",
            Edit::RippleTrim { .. } => "Länge ändern (Lücke schließen)",
            Edit::RollEdit { .. } => "Schnitt verschieben",
            Edit::Slip { .. } => "Inhalt verschieben",
            Edit::InsertFreezeFrame { .. } => "Standbild einfügen",
            Edit::SetKeyframes { .. } => "Automatik",
            Edit::SetCurve { .. } => "Kurve bearbeiten",
            Edit::AddSubtitles { .. } => "Untertitel erstellen",
            Edit::ReplaceSource { reversed_from: Some(_), .. } => "Rückwärts",
            Edit::ReplaceSource { .. } => "Vorwärts",
            Edit::PlaceMedia { .. } => "Clip hinzufügen",
            Edit::AddTrack { .. } => "Spur hinzufügen",
            Edit::RemoveTrack { .. } => "Spur entfernen",
            Edit::AddEffect { .. } => "Effekt hinzufügen",
            Edit::AddEffectAnimated { .. } => "Effekt hinzufügen",
            Edit::RemoveEffect { .. } => "Effekt entfernen",
            Edit::MoveEffect { .. } => "Effekt verschieben",
            Edit::SetEffectEnabled { .. } => "Effekt ein/aus",
            Edit::SetEffectParam { .. } => "Effekt einstellen",
            Edit::AddEffectKeyframe { .. } => "Keyframe setzen",
            Edit::RemoveEffectKeyframe { .. } => "Keyframe entfernen",
            Edit::SetTransition { .. } => "Übergang setzen",
            Edit::SetTransitionParam { .. } => "Übergang einstellen",
            Edit::RemoveTransition { .. } => "Übergang entfernen",
            Edit::AddGenerator { generator: Generator::Text(_), .. } => "Text hinzufügen",
            Edit::AddGenerator { .. } => "Element hinzufügen",
            Edit::SetText { .. } => "Text ändern",
            Edit::SetGeneratorParam { .. } => "Element einstellen",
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
    #[error("Dieser Clip hat keinen (hörbaren) Ton")]
    NoAudio,
    #[error("An dieser Stelle liegt schon ein Clip")]
    Overlap,
    #[error("Ungültiger Ausschnitt")]
    InvalidRange,
    #[error("Ungültiger Wert")]
    InvalidValue,
    #[error("Spur kann nicht entfernt werden")]
    TrackNotRemovable,
    #[error("Das Medium wird noch in der Timeline benutzt")]
    MediaInUse,
    #[error("Unbekannter Effekt: {0}")]
    UnknownEffect(String),
    #[error("Ein Übergang braucht einen direkt vorangehenden Clip")]
    NoPreviousClip,
    #[error("Kein Textclip")]
    NotText,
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
            p.timeline.tracks.push(Track { id, kind, muted: false, subtitles: false, clips: vec![], volume: 1.0, pan: 0.0, solo: false });
        }
        p
    }

    /// Siehe [`Edit::PasteClips`].
    fn paste(&mut self, items: &[PasteItem], start: Time, target_track: Option<&str>) -> Result<(), EditError> {
        if items.is_empty() {
            return Err(EditError::InvalidValue);
        }
        let first = items.iter().map(|i| i.clip.start).min().unwrap();
        let single_source = items.iter().all(|i| i.track_id == items[0].track_id);
        // Gruppen je Ursprungsspur, in der ursprünglichen Reihenfolge
        let mut groups: Vec<(String, Vec<Clip>)> = vec![];
        for it in items {
            match groups.iter_mut().find(|(t, _)| *t == it.track_id) {
                Some((_, v)) => v.push(it.clip.clone()),
                None => groups.push((it.track_id.clone(), vec![it.clip.clone()])),
            }
        }
        for (source_track, clips) in groups {
            let kind = if clips[0].generator.is_some() {
                TrackKind::Video
            } else {
                let m = self.media(&clips[0].media_id).ok_or_else(|| EditError::UnknownMedia(clips[0].media_id.clone()))?;
                if m.info.video.is_some() { TrackKind::Video } else { TrackKind::Audio }
            };
            let wanted = target_track.filter(|_| single_source).unwrap_or(&source_track);
            let mut ti = self.timeline.track_index(wanted).ok().filter(|&i| self.timeline.tracks[i].kind == kind);
            if ti.is_none() {
                ti = self.timeline.tracks.iter().position(|t| t.kind == kind);
            }
            let placed: Vec<Clip> = clips
                .into_iter()
                .map(|mut c| {
                    c.start = start + (c.start - first);
                    c.transition_in = None;
                    c
                })
                .collect();
            let fits = |t: &Track| placed.iter().all(|c| !t.overlaps(c.start, c.end(), None));
            let ti = match ti.filter(|&i| fits(&self.timeline.tracks[i])) {
                Some(i) => i,
                None => {
                    self.apply_inner(&Edit::AddTrack { kind })?;
                    match kind {
                        TrackKind::Video => 0,
                        TrackKind::Audio => self.timeline.tracks.len() - 1,
                    }
                }
            };
            for mut c in placed {
                if !c.media_id.is_empty() {
                    self.check_kind(&c.media_id, kind)?;
                }
                c.id = self.new_id("c");
                for fx in &mut c.effects {
                    fx.id = self.new_id("e");
                }
                self.timeline.tracks[ti].clips.push(c);
            }
            self.timeline.tracks[ti].sort();
        }
        Ok(())
    }

    /// Entfernt ein Medium aus dem Projekt, wenn kein Clip es benutzt.
    pub fn remove_media(&mut self, id: &str) -> Result<(), EditError> {
        if self.timeline.tracks.iter().flat_map(|t| &t.clips).any(|c| c.media_id == id) {
            return Err(EditError::MediaInUse);
        }
        let before = self.media.len();
        self.media.retain(|m| m.id != id);
        if self.media.len() == before {
            return Err(EditError::UnknownMedia(id.into()));
        }
        Ok(())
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
        self.media.push(MediaAsset { id, path, relative_path: None, name, info, missing: false, generated: false });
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

    fn clip_mut(&mut self, id: &str) -> Result<&mut Clip, EditError> {
        let (t, c) = self.timeline.find_clip(id).ok_or_else(|| EditError::UnknownClip(id.into()))?;
        Ok(&mut self.timeline.tracks[t].clips[c])
    }

    /// Kürzeste erlaubte Cliplänge: ein Bild.
    fn min_len(&self) -> Time {
        self.settings.frame_rate.frame_duration().unwrap_or(Time(TICKS_PER_SECOND / 30))
    }

    fn check_range(&self, media_id: &str, source_in: Time, source_out: Time) -> Result<(), EditError> {
        if media_id.is_empty() {
            // Generator: beliebig lang
            return (source_in >= Time::ZERO && source_out - source_in >= self.min_len()).then_some(()).ok_or(EditError::InvalidRange);
        }
        let m = self.media(media_id).ok_or_else(|| EditError::UnknownMedia(media_id.into()))?;
        let limit = if m.info.is_still() { Time(i64::MAX / 4) } else { m.info.duration };
        if source_in < Time::ZERO || source_out > limit || source_out - source_in < self.min_len() {
            return Err(EditError::InvalidRange);
        }
        Ok(())
    }

    fn check_kind(&self, media_id: &str, kind: TrackKind) -> Result<(), EditError> {
        if media_id.is_empty() {
            return (kind == TrackKind::Video).then_some(()).ok_or(EditError::WrongTrackKind);
        }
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
                track.clips.push(Clip {
                    id,
                    media_id: media_id.clone(),
                    start,
                    source_in: sin,
                    source_out: sout,
                    speed: 1.0,
                    props: ClipProps::default(),
                    effects: vec![],
                    transition_in: None,
                    generator: None,
                    fade_in: Time::ZERO,
                    fade_out: Time::ZERO,
                    hold: false,
                    reversed_from: None,
                    blend: BlendMode::Normal,
                    ramp: vec![],
                });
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
                let held = self.timeline.tracks[ti].clips[ci].hold;
                let (source_in, source_out) = if held {
                    // Standbild: Bild bleibt, nur die Länge ändert sich
                    let keep = self.timeline.tracks[ti].clips[ci].source_in;
                    (&keep.clone(), &(keep + (*source_out - *source_in)))
                } else {
                    (source_in, source_out)
                };
                if held {
                    if *source_out - *source_in < self.min_len() {
                        return Err(EditError::InvalidRange);
                    }
                } else {
                    self.check_range(&media_id, *source_in, *source_out)?;
                }
                if *start < Time::ZERO {
                    return Err(EditError::InvalidRange);
                }
                let mut probe = self.timeline.tracks[ti].clips[ci].clone();
                (probe.start, probe.source_in, probe.source_out) = (*start, *source_in, *source_out);
                if probe.duration() < self.min_len() {
                    return Err(EditError::InvalidRange);
                }
                if self.timeline.tracks[ti].overlaps(*start, probe.end(), Some(clip_id)) {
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
                if c.hold {
                    let track = &mut self.timeline.tracks[ti];
                    track.clips[ci].source_out = c.source_in + (*at - c.start);
                    track.clips[ci].fade_out = Time::ZERO;
                    let right = Clip { id, start: *at, source_out: c.source_in + (c.end() - *at), transition_in: None, fade_in: Time::ZERO, ..c };
                    track.clips.insert(ci + 1, right);
                    return Ok(());
                }
                let track = &mut self.timeline.tracks[ti];
                track.clips[ci].source_out = cut;
                track.clips[ci].fade_out = Time::ZERO; // Ausblenden gehört zum hinteren Teil
                track.clips.insert(ci + 1, Clip { id, start: *at, source_in: cut, transition_in: None, fade_in: Time::ZERO, ..c });
            }
            Edit::AddMarker { time, label } => {
                let id = self.new_id("mk");
                self.timeline.markers.push(Marker { id, time: (*time).max(Time::ZERO), label: label.clone(), beat: false });
                self.timeline.markers.sort_by_key(|m| m.time);
            }
            Edit::SetMarker { id, time, label } => {
                let m = self.timeline.markers.iter_mut().find(|m| m.id == *id).ok_or_else(|| EditError::UnknownClip(id.clone()))?;
                m.time = (*time).max(Time::ZERO);
                m.label = label.clone();
                self.timeline.markers.sort_by_key(|m| m.time);
            }
            Edit::RemoveMarker { id } => {
                let before = self.timeline.markers.len();
                self.timeline.markers.retain(|m| m.id != *id);
                if self.timeline.markers.len() == before {
                    return Err(EditError::UnknownClip(id.clone()));
                }
            }
            Edit::SetBeatMarkers { times } => {
                self.timeline.markers.retain(|m| !m.beat);
                for t in times {
                    let id = self.new_id("mk");
                    self.timeline.markers.push(Marker { id, time: (*t).max(Time::ZERO), label: String::new(), beat: true });
                }
                self.timeline.markers.sort_by_key(|m| m.time);
            }
            Edit::CutRanges { clip_id, ranges } => {
                let (ti, ci) = self.timeline.find_clip(clip_id).ok_or_else(|| EditError::UnknownClip(clip_id.clone()))?;
                let c = self.timeline.tracks[ti].clips[ci].clone();
                let min = self.min_len();
                // Bereiche auf den Clip begrenzen, sortieren, zusammenfassen
                let mut cut: Vec<(Time, Time)> = ranges.iter().map(|(a, b)| ((*a).max(c.start), (*b).min(c.end()))).filter(|(a, b)| *b - *a >= min).collect();
                cut.sort();
                let mut merged: Vec<(Time, Time)> = vec![];
                for (a, b) in cut {
                    match merged.last_mut() {
                        Some(last) if a <= last.1 => last.1 = last.1.max(b),
                        _ => merged.push((a, b)),
                    }
                }
                if merged.is_empty() {
                    return Err(EditError::InvalidRange);
                }
                // Behaltene Stücke
                let mut keep = vec![];
                let mut pos = c.start;
                for (a, b) in &merged {
                    if *a - pos >= min {
                        keep.push((pos, *a));
                    }
                    pos = *b;
                }
                if c.end() - pos >= min {
                    keep.push((pos, c.end()));
                }
                if keep.is_empty() {
                    return Err(EditError::InvalidRange);
                }
                let removed = (c.end() - c.start) - keep.iter().fold(Time::ZERO, |acc, (a, b)| acc + (*b - *a));
                let mut pieces = vec![];
                let mut cursor = c.start;
                let n = keep.len();
                for (k, (a, b)) in keep.into_iter().enumerate() {
                    let id = if k == 0 { c.id.clone() } else { self.new_id("c") };
                    let (sin, sout) = (c.source_time(a), c.source_time(b));
                    let sout = if c.hold { sin + (b - a) } else { sout };
                    pieces.push(Clip {
                        id,
                        start: cursor,
                        source_in: sin,
                        source_out: sout,
                        transition_in: if k == 0 { c.transition_in.clone() } else { None },
                        fade_in: if k == 0 { c.fade_in } else { Time::ZERO },
                        fade_out: if k + 1 == n { c.fade_out } else { Time::ZERO },
                        ..c.clone()
                    });
                    cursor = cursor + (b - a);
                }
                let old_end = c.end();
                let track = &mut self.timeline.tracks[ti];
                track.clips.remove(ci);
                for other in track.clips.iter_mut().filter(|o| o.start >= old_end) {
                    other.start = other.start - removed;
                }
                track.clips.extend(pieces);
                track.sort();
            }
            Edit::DetachAudio { clip_id } => {
                let (ti, ci) = self.timeline.find_clip(clip_id).ok_or_else(|| EditError::UnknownClip(clip_id.clone()))?;
                let c = self.timeline.tracks[ti].clips[ci].clone();
                if self.timeline.tracks[ti].kind == TrackKind::Audio || c.hold || c.generator.is_some() {
                    return Err(EditError::WrongTrackKind);
                }
                // Schon getrennt (stumm) oder ohne Ton
                let silent = c.props.volume.keyframes.is_empty() && c.props.volume.value == 0.0;
                if silent || self.check_kind(&c.media_id, TrackKind::Audio).is_err() {
                    return Err(EditError::NoAudio);
                }
                let free = self.timeline.tracks.iter().position(|t| t.kind == TrackKind::Audio && !t.overlaps(c.start, c.end(), None));
                let ta = match free {
                    Some(i) => i,
                    None => {
                        self.apply_inner(&Edit::AddTrack { kind: TrackKind::Audio })?;
                        self.timeline.tracks.len() - 1
                    }
                };
                let id = self.new_id("c");
                let props = ClipProps { volume: c.props.volume.clone(), ..ClipProps::default() };
                let audio = Clip { id, props, effects: vec![], transition_in: None, ..c };
                self.timeline.tracks[ta].clips.push(audio);
                self.timeline.tracks[ta].sort();
                self.timeline.tracks[ti].clips[ci].props.volume = Param::constant(0.0);
            }
            Edit::SetParam { clip_id, param, value, at } => {
                let (lo, hi) = param.range();
                if !value.is_finite() {
                    return Err(EditError::InvalidValue);
                }
                let tol = self.min_len();
                let c = self.clip_mut(clip_id)?;
                let src = c.source_time(*at);
                let p = c.props.get_mut(*param);
                let v = value.clamp(lo, hi);
                if p.is_animated() {
                    p.set_keyframe(src, v, Time(tol.0 / 2));
                } else {
                    p.value = v;
                }
            }
            Edit::AddKeyframe { clip_id, param, at } => {
                let tol = self.min_len();
                let c = self.clip_mut(clip_id)?;
                let src = c.source_time(*at);
                let p = c.props.get_mut(*param);
                let v = p.at(src);
                p.set_keyframe(src, v, Time(tol.0 / 2));
            }
            Edit::RemoveKeyframe { clip_id, param, at } => {
                let tol = self.min_len();
                let c = self.clip_mut(clip_id)?;
                let src = c.source_time(*at);
                if !c.props.get_mut(*param).remove_keyframe(src, Time(tol.0 / 2)) {
                    return Err(EditError::InvalidValue);
                }
            }
            Edit::SetKeyframeEasing { clip_id, param, at, easing } => {
                let tol = self.min_len();
                let c = self.clip_mut(clip_id)?;
                let src = c.source_time(*at);
                if !c.props.get_mut(*param).set_easing(src, *easing, Time(tol.0 / 2)) {
                    return Err(EditError::InvalidValue);
                }
            }
            Edit::SetSpeed { clip_id, speed } => {
                if !(MIN_SPEED..=MAX_SPEED).contains(speed) {
                    return Err(EditError::InvalidValue);
                }
                let (ti, ci) = self.timeline.find_clip(clip_id).ok_or_else(|| EditError::UnknownClip(clip_id.clone()))?;
                let mut c = self.timeline.tracks[ti].clips[ci].clone();
                c.speed = *speed;
                c.ramp.clear();
                if c.duration() < self.min_len() {
                    return Err(EditError::InvalidRange);
                }
                if self.timeline.tracks[ti].overlaps(c.start, c.end(), Some(clip_id)) {
                    return Err(EditError::Overlap);
                }
                self.timeline.tracks[ti].clips[ci] = c;
            }
            Edit::AddTrack { kind } => {
                let id = self.new_id("t");
                let track = Track { id, kind: *kind, muted: false, subtitles: false, clips: vec![], volume: 1.0, pan: 0.0, solo: false };
                match kind {
                    TrackKind::Video => self.timeline.tracks.insert(0, track),
                    TrackKind::Audio => self.timeline.tracks.push(track),
                }
            }
            Edit::AddSubtitles { lines, style, y } => {
                let min = self.min_len();
                let mut lines: Vec<SubtitleLine> = lines.iter().filter(|l| !l.text.trim().is_empty()).cloned().collect();
                lines.sort_by_key(|l| l.start);
                if lines.is_empty() {
                    return Err(EditError::InvalidValue);
                }
                let id = self.new_id("t");
                self.timeline.tracks.insert(0, Track { id, kind: TrackKind::Video, muted: false, subtitles: true, clips: vec![], volume: 1.0, pan: 0.0, solo: false });
                for i in 0..lines.len() {
                    let start = lines[i].start.max(Time::ZERO);
                    let mut end = lines[i].end;
                    if let Some(next) = lines.get(i + 1) {
                        end = end.min(next.start);
                    }
                    if end - start < min {
                        continue;
                    }
                    let cid = self.new_id("c");
                    let mut props = ClipProps::default();
                    props.y = Param::constant(*y);
                    let text = TextSpec { text: lines[i].text.clone(), ..style.clone() };
                    self.timeline.tracks[0].clips.push(Clip {
                        id: cid,
                        media_id: String::new(),
                        start,
                        source_in: Time::ZERO,
                        source_out: end - start,
                        speed: 1.0,
                        props,
                        effects: vec![],
                        transition_in: None,
                        generator: Some(Generator::Text(text)),
                        fade_in: Time::ZERO,
                        fade_out: Time::ZERO,
                        hold: false,
                        reversed_from: None,
                        blend: BlendMode::Normal,
                    ramp: vec![],
                    });
                }
            }
            Edit::SetKeyframes { clip_id, param, value, keyframes } => {
                let (lo, hi) = param.range();
                if !value.is_finite() || keyframes.iter().any(|k| !k.value.is_finite()) {
                    return Err(EditError::InvalidValue);
                }
                let c = self.clip_mut(clip_id)?;
                let p = c.props.get_mut(*param);
                p.value = value.clamp(lo, hi);
                p.keyframes = keyframes.iter().map(|k| Keyframe { value: k.value.clamp(lo, hi), ..*k }).collect();
                p.keyframes.sort_by_key(|k| k.time);
                p.keyframes.dedup_by_key(|k| k.time);
            }
            Edit::SetCurve { clip_id, param, keyframes } => {
                let value = self.timeline.clip(clip_id).ok_or_else(|| EditError::UnknownClip(clip_id.clone()))?.props.get(*param).value;
                self.apply_inner(&Edit::SetKeyframes { clip_id: clip_id.clone(), param: *param, value, keyframes: keyframes.clone() })?;
            }
            Edit::InsertFreezeFrame { clip_id, at, duration } => {
                let (ti, ci) = self.timeline.find_clip(clip_id).ok_or_else(|| EditError::UnknownClip(clip_id.clone()))?;
                let c = self.timeline.tracks[ti].clips[ci].clone();
                if c.media_id.is_empty() || c.hold || *duration < self.min_len() || *at < c.start || *at > c.end() {
                    return Err(EditError::InvalidValue);
                }
                if !self.media(&c.media_id).is_some_and(|m| m.info.video.is_some() && !m.info.is_still()) {
                    return Err(EditError::InvalidValue);
                }
                let min = self.min_len();
                let src = c.source_time((*at).min(c.end() - Time(1)));
                // Teilen, wenn der Punkt nicht am Rand liegt
                if *at - c.start >= min && c.end() - *at >= min {
                    self.apply_inner(&Edit::SplitClip { clip_id: clip_id.clone(), at: *at })?;
                }
                // Alles ab `at` nach hinten schieben
                let track = &mut self.timeline.tracks[ti];
                for x in track.clips.iter_mut().filter(|x| x.start >= *at) {
                    x.start = x.start + *duration;
                }
                let id = self.new_id("c");
                let mut effects = c.effects.clone();
                for fx in &mut effects {
                    fx.id = self.new_id("e");
                }
                let track = &mut self.timeline.tracks[ti];
                track.clips.push(Clip {
                    id,
                    media_id: c.media_id.clone(),
                    start: *at,
                    source_in: src,
                    source_out: src + *duration,
                    speed: 1.0,
                    props: c.props.clone(),
                    effects,
                    transition_in: None,
                    generator: None,
                    fade_in: Time::ZERO,
                    fade_out: Time::ZERO,
                    hold: true,
                    reversed_from: None,
                    blend: c.blend,
                    ramp: c.ramp.clone(),
                });
                track.sort();
            }
            Edit::ReplaceSource { clip_id, media_id, source_in, source_out, reversed_from } => {
                let (ti, ci) = self.timeline.find_clip(clip_id).ok_or_else(|| EditError::UnknownClip(clip_id.clone()))?;
                self.check_kind(media_id, self.timeline.tracks[ti].kind)?;
                self.check_range(media_id, *source_in, *source_out)?;
                let c = &mut self.timeline.tracks[ti].clips[ci];
                let len = c.duration();
                (c.media_id, c.source_in, c.source_out, c.reversed_from) = (media_id.clone(), *source_in, *source_out, reversed_from.clone());
                // Rampen beziehen sich auf Stellen der alten Quelle
                c.ramp.clear();
                // Länge bleibt; Rundungen beim Umkodieren ausgleichen
                c.source_out = c.source_in + Time((len.0 as f64 * c.speed).round() as i64).min(*source_out - *source_in);
            }
            Edit::SetFades { clip_id, fade_in, fade_out } => {
                let c = self.clip_mut(clip_id)?;
                let d = c.duration();
                let fi = (*fade_in).clamp(Time::ZERO, d);
                let fo = (*fade_out).clamp(Time::ZERO, d - fi);
                (c.fade_in, c.fade_out) = (fi, fo);
            }
            Edit::SetBlend { clip_id, blend } => self.clip_mut(clip_id)?.blend = *blend,
            Edit::RippleTrim { clip_id, source_in, source_out } => {
                let (ti, ci) = self.timeline.find_clip(clip_id).ok_or_else(|| EditError::UnknownClip(clip_id.clone()))?;
                let track = &self.timeline.tracks[ti];
                let c = &track.clips[ci];
                if source_out <= source_in {
                    return Err(EditError::InvalidRange);
                }
                let len = Clip { source_in: *source_in, source_out: *source_out, ..c.clone() }.duration();
                let delta = c.start + len - c.end();
                let mut moves: Vec<Edit> = track
                    .clips
                    .iter()
                    .filter(|x| x.id != c.id && x.start >= c.end())
                    .map(|x| Edit::MoveClip { clip_id: x.id.clone(), track_id: track.id.clone(), start: x.start + delta })
                    .collect();
                let trim = Edit::TrimClip { clip_id: clip_id.clone(), start: c.start, source_in: *source_in, source_out: *source_out };
                if delta > Time::ZERO {
                    moves.reverse();
                    moves.push(trim);
                } else {
                    moves.insert(0, trim);
                }
                for e in &moves {
                    self.apply_inner(e)?;
                }
            }
            Edit::RollEdit { clip_id, at } => {
                let (ti, ci) = self.timeline.find_clip(clip_id).ok_or_else(|| EditError::UnknownClip(clip_id.clone()))?;
                let track = &self.timeline.tracks[ti];
                let a = &track.clips[ci];
                let b = track.clips.iter().find(|x| x.id != a.id && (x.start - a.end()).0.abs() <= 1).ok_or(EditError::InvalidRange)?;
                if *at <= a.start || *at >= b.end() {
                    return Err(EditError::InvalidRange);
                }
                let (a_out, b_in) = (a.source_time(*at), b.source_time(*at));
                let ta = Edit::TrimClip { clip_id: a.id.clone(), start: a.start, source_in: a.source_in, source_out: a_out };
                let tb = Edit::TrimClip { clip_id: b.id.clone(), start: *at, source_in: b_in, source_out: b.source_out };
                let order = if *at > a.end() { [tb, ta] } else { [ta, tb] };
                for e in &order {
                    self.apply_inner(e)?;
                }
            }
            Edit::Slip { clip_id, offset } => {
                let c = self.timeline.clip(clip_id).ok_or_else(|| EditError::UnknownClip(clip_id.clone()))?;
                if c.hold || c.generator.is_some() {
                    return Err(EditError::InvalidValue);
                }
                let e = Edit::TrimClip { clip_id: clip_id.clone(), start: c.start, source_in: c.source_in + *offset, source_out: c.source_out + *offset };
                self.apply_inner(&e)?;
            }
            Edit::SetRamp { clip_id, points } => {
                if points.iter().any(|p| !p.src.is_finite() || !(MIN_SPEED..=MAX_SPEED).contains(&p.speed)) {
                    return Err(EditError::InvalidValue);
                }
                let (ti, ci) = self.timeline.find_clip(clip_id).ok_or_else(|| EditError::UnknownClip(clip_id.clone()))?;
                let mut c = self.timeline.tracks[ti].clips[ci].clone();
                if c.hold || c.generator.is_some() {
                    return Err(EditError::InvalidValue);
                }
                let mut pts = points.clone();
                pts.sort_by(|a, b| a.src.total_cmp(&b.src));
                pts.dedup_by(|a, b| (a.src - b.src).abs() < 1e-4);
                c.ramp = pts;
                if c.duration() < self.min_len() {
                    return Err(EditError::InvalidRange);
                }
                if self.timeline.tracks[ti].overlaps(c.start, c.end(), Some(clip_id)) {
                    return Err(EditError::Overlap);
                }
                self.timeline.tracks[ti].clips[ci] = c;
            }
            Edit::Slide { clip_id, offset } => {
                let (ti, ci) = self.timeline.find_clip(clip_id).ok_or_else(|| EditError::UnknownClip(clip_id.clone()))?;
                let track = &self.timeline.tracks[ti];
                let c = track.clips[ci].clone();
                let d = *offset;
                let prev = track.clips.iter().find(|x| x.id != c.id && (x.end() - c.start).0.abs() <= 1).cloned();
                let next = track.clips.iter().find(|x| x.id != c.id && (x.start - c.end()).0.abs() <= 1).cloned();
                if prev.is_none() && next.is_none() {
                    return Err(EditError::InvalidRange);
                }
                let tp = prev.map(|x| Edit::TrimClip { clip_id: x.id.clone(), start: x.start, source_in: x.source_in, source_out: x.source_time(x.end() + d) });
                let tn = next.map(|x| Edit::TrimClip { clip_id: x.id.clone(), start: x.start + d, source_in: x.source_time(x.start + d), source_out: x.source_out });
                let mv = Edit::MoveClip { clip_id: c.id.clone(), track_id: track.id.clone(), start: c.start + d };
                // Erst Platz schaffen, dann schieben, dann die Lücke füllen
                let order = if d.0 > 0 { [tn, Some(mv), tp] } else { [tp, Some(mv), tn] };
                for e in order.iter().flatten() {
                    self.apply_inner(e)?;
                }
            }
            Edit::SetTrackMuted { track_id, muted } => {
                let ti = self.timeline.track_index(track_id)?;
                self.timeline.tracks[ti].muted = *muted;
            }
            Edit::SetTrackMix { track_id, volume, pan, solo } => {
                let ti = self.timeline.track_index(track_id)?;
                let t = &mut self.timeline.tracks[ti];
                if let Some(v) = volume {
                    if !v.is_finite() {
                        return Err(EditError::InvalidValue);
                    }
                    t.volume = v.clamp(0.0, 2.0);
                }
                if let Some(v) = pan {
                    if !v.is_finite() {
                        return Err(EditError::InvalidValue);
                    }
                    t.pan = v.clamp(-1.0, 1.0);
                }
                if let Some(v) = solo {
                    t.solo = *v;
                }
            }
            Edit::PasteClips { items, start, target_track } => self.paste(items, *start, target_track.as_deref())?,
            Edit::PlaceMedia { media_id, track_id, start } => {
                let kind = self.timeline.tracks[self.timeline.track_index(track_id)?].kind;
                let add = |track_id: String| Edit::AddClip { track_id, media_id: media_id.clone(), start: *start, source_in: None, source_out: None };
                let mut candidates = vec![track_id.clone()];
                candidates.extend(self.timeline.tracks.iter().filter(|t| t.kind == kind && t.id != *track_id).map(|t| t.id.clone()));
                let mut placed = false;
                for t in candidates {
                    match self.apply_inner(&add(t)) {
                        Ok(()) => {
                            placed = true;
                            break;
                        }
                        Err(EditError::Overlap) => continue,
                        Err(e) => return Err(e),
                    }
                }
                if !placed {
                    self.apply_inner(&Edit::AddTrack { kind })?;
                    let new_track = match kind {
                        TrackKind::Video => self.timeline.tracks[0].id.clone(),
                        TrackKind::Audio => self.timeline.tracks.last().unwrap().id.clone(),
                    };
                    self.apply_inner(&add(new_track))?;
                }
            }
            Edit::RemoveTrack { track_id } => {
                let ti = self.timeline.track_index(track_id)?;
                let kind = self.timeline.tracks[ti].kind;
                let same_kind = self.timeline.tracks.iter().filter(|t| t.kind == kind).count();
                if !self.timeline.tracks[ti].clips.is_empty() || same_kind <= 1 {
                    return Err(EditError::TrackNotRemovable);
                }
                self.timeline.tracks.remove(ti);
            }
            Edit::AddEffect { clip_id, plugin_id, plugin_version, params, index } => {
                let id = self.new_id("e");
                let c = self.clip_mut(clip_id)?;
                let fx = EffectInstance { id, plugin_id: plugin_id.clone(), plugin_version: plugin_version.clone(), enabled: true, params: constant_params(params) };
                let i = index.unwrap_or(c.effects.len()).min(c.effects.len());
                c.effects.insert(i, fx);
            }
            Edit::AddEffectAnimated { clip_id, plugin_id, plugin_version, params } => {
                if params.values().flatten().any(|p| !p.value.is_finite() || p.keyframes.iter().any(|k| !k.value.is_finite())) {
                    return Err(EditError::InvalidValue);
                }
                let id = self.new_id("e");
                let c = self.clip_mut(clip_id)?;
                let fx = EffectInstance { id, plugin_id: plugin_id.clone(), plugin_version: plugin_version.clone(), enabled: true, params: params.clone() };
                match c.effects.iter().position(|e| e.plugin_id == *plugin_id) {
                    Some(i) => c.effects[i] = EffectInstance { id: c.effects[i].id.clone(), ..fx },
                    None => c.effects.push(fx),
                }
            }
            Edit::RemoveEffect { clip_id, effect_id } => {
                let c = self.clip_mut(clip_id)?;
                let i = effect_index(c, effect_id)?;
                c.effects.remove(i);
            }
            Edit::MoveEffect { clip_id, effect_id, index } => {
                let c = self.clip_mut(clip_id)?;
                let i = effect_index(c, effect_id)?;
                let fx = c.effects.remove(i);
                let to = (*index).min(c.effects.len());
                c.effects.insert(to, fx);
            }
            Edit::SetEffectEnabled { clip_id, effect_id, enabled } => {
                let c = self.clip_mut(clip_id)?;
                let i = effect_index(c, effect_id)?;
                c.effects[i].enabled = *enabled;
            }
            Edit::SetEffectParam { clip_id, effect_id, name, component, value, at } => {
                if !value.is_finite() || *component > 3 {
                    return Err(EditError::InvalidValue);
                }
                let tol = Time(self.min_len().0 / 2);
                let c = self.clip_mut(clip_id)?;
                let src = c.source_time(*at);
                let i = effect_index(c, effect_id)?;
                let comps = c.effects[i].params.entry(name.clone()).or_default();
                while comps.len() <= *component {
                    comps.push(Param::constant(0.0));
                }
                let p = &mut comps[*component];
                if p.is_animated() {
                    p.set_keyframe(src, *value, tol);
                } else {
                    p.value = *value;
                }
            }
            Edit::AddEffectKeyframe { clip_id, effect_id, name, at } | Edit::RemoveEffectKeyframe { clip_id, effect_id, name, at } => {
                let add = matches!(edit, Edit::AddEffectKeyframe { .. });
                let tol = Time(self.min_len().0 / 2);
                let c = self.clip_mut(clip_id)?;
                let src = c.source_time(*at);
                let i = effect_index(c, effect_id)?;
                let comps = c.effects[i].params.get_mut(name).ok_or(EditError::InvalidValue)?;
                let mut changed = false;
                for p in comps {
                    if add {
                        let v = p.at(src);
                        p.set_keyframe(src, v, tol);
                        changed = true;
                    } else {
                        changed |= p.remove_keyframe(src, tol);
                    }
                }
                if !changed {
                    return Err(EditError::InvalidValue);
                }
            }
            Edit::SetTransition { clip_id, plugin_id, plugin_version, duration, params } => {
                let (ti, ci) = self.timeline.find_clip(clip_id).ok_or_else(|| EditError::UnknownClip(clip_id.clone()))?;
                let track = &self.timeline.tracks[ti];
                let b = &track.clips[ci];
                let a = track.previous_adjacent(ci).ok_or(EditError::NoPreviousClip)?;
                let max = a.duration().min(b.duration());
                if *duration < Time(self.min_len().0 * 2) || *duration > max {
                    return Err(EditError::InvalidRange);
                }
                let t = Transition { plugin_id: plugin_id.clone(), plugin_version: plugin_version.clone(), duration: *duration, params: constant_params(params) };
                self.timeline.tracks[ti].clips[ci].transition_in = Some(t);
            }
            Edit::SetTransitionParam { clip_id, name, component, value } => {
                if !value.is_finite() || *component > 3 {
                    return Err(EditError::InvalidValue);
                }
                let c = self.clip_mut(clip_id)?;
                let t = c.transition_in.as_mut().ok_or(EditError::InvalidValue)?;
                let comps = t.params.entry(name.clone()).or_default();
                while comps.len() <= *component {
                    comps.push(Param::constant(0.0));
                }
                comps[*component].value = *value;
            }
            Edit::RemoveTransition { clip_id } => {
                let c = self.clip_mut(clip_id)?;
                if c.transition_in.take().is_none() {
                    return Err(EditError::InvalidValue);
                }
            }
            Edit::AddGenerator { track_id, start, duration, generator } => {
                if *duration < self.min_len() {
                    return Err(EditError::InvalidRange);
                }
                let ti = match track_id {
                    Some(id) => self.timeline.track_index(id)?,
                    None => {
                        let id = self.new_id("t");
                        self.timeline.tracks.insert(0, Track { id, kind: TrackKind::Video, muted: false, subtitles: false, clips: vec![], volume: 1.0, pan: 0.0, solo: false });
                        0
                    }
                };
                if self.timeline.tracks[ti].kind != TrackKind::Video {
                    return Err(EditError::WrongTrackKind);
                }
                let start = (*start).max(Time::ZERO);
                if self.timeline.tracks[ti].overlaps(start, start + *duration, None) {
                    return Err(EditError::Overlap);
                }
                let id = self.new_id("c");
                let track = &mut self.timeline.tracks[ti];
                track.clips.push(Clip {
                    id,
                    media_id: String::new(),
                    start,
                    source_in: Time::ZERO,
                    source_out: *duration,
                    speed: 1.0,
                    props: ClipProps::default(),
                    effects: vec![],
                    transition_in: None,
                    generator: Some(generator.clone()),
                    fade_in: Time::ZERO,
                    fade_out: Time::ZERO,
                    hold: false,
                    reversed_from: None,
                    blend: BlendMode::Normal,
                    ramp: vec![],
                });
                track.sort();
            }
            Edit::SetText { clip_id, text } => {
                let c = self.clip_mut(clip_id)?;
                match &mut c.generator {
                    Some(Generator::Text(t)) => *t = text.clone(),
                    _ => return Err(EditError::NotText),
                }
            }
            Edit::SetGeneratorParam { clip_id, name, component, value } => {
                if !value.is_finite() || *component > 3 {
                    return Err(EditError::InvalidValue);
                }
                let c = self.clip_mut(clip_id)?;
                let Some(Generator::Plugin { params, .. }) = &mut c.generator else { return Err(EditError::InvalidValue) };
                let comps = params.entry(name.clone()).or_default();
                while comps.len() <= *component {
                    comps.push(Param::constant(0.0));
                }
                comps[*component].value = *value;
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

fn effect_index(c: &Clip, id: &str) -> Result<usize, EditError> {
    c.effects.iter().position(|e| e.id == id).ok_or_else(|| EditError::UnknownEffect(id.into()))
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
    fn detach_audio_moves_sound_to_free_audio_track() {
        let (mut p, v, a) = setup();
        add(&mut p, &a, "m4", 2.0).unwrap(); // Audiospur ist bei 2–6 s belegt
        let c = add(&mut p, &v, "m3", 1.0).unwrap();
        p.apply(&Edit::SetParam { clip_id: c.clone(), param: ParamName::Volume, value: 0.5, at: Time::ZERO }).unwrap();
        p.apply(&Edit::DetachAudio { clip_id: c.clone() }).unwrap();
        assert_eq!(p.timeline.tracks.len(), 3, "neue Audiospur, weil die vorhandene belegt ist");
        let video = &p.timeline.tracks[0].clips[0];
        assert_eq!(video.props.volume.value, 0.0);
        let det = &p.timeline.tracks[2].clips[0];
        assert_eq!((det.media_id.as_str(), det.start, det.end(), det.props.volume.value), ("m3", secs(1.0), secs(11.0), 0.5));
        // Audio-Clips lassen sich nicht nochmals trennen, der stumme Video-Clip auch nicht
        assert_eq!(p.apply(&Edit::DetachAudio { clip_id: det.id.clone() }), Err(EditError::WrongTrackKind));
        assert_eq!(p.apply(&Edit::DetachAudio { clip_id: c }), Err(EditError::NoAudio));
    }

    #[test]
    fn cut_ranges_removes_parts_and_closes_gaps() {
        let (mut p, v, _) = setup();
        let c = add(&mut p, &v, "m3", 0.0).unwrap(); // 0–10 s
        add(&mut p, &v, "m3", 10.0).unwrap(); // 10–20 s
        p.apply(&Edit::CutRanges { clip_id: c.clone(), ranges: vec![(secs(2.0), secs(3.0)), (secs(5.0), secs(7.0))] }).unwrap();
        let clips = &p.timeline.tracks[0].clips;
        let spans: Vec<(f64, f64, f64)> = clips.iter().map(|c| (c.start.as_seconds_f64(), c.end().as_seconds_f64(), c.source_in.as_seconds_f64())).collect();
        assert_eq!(spans, vec![(0.0, 2.0, 0.0), (2.0, 4.0, 3.0), (4.0, 7.0, 7.0), (7.0, 17.0, 0.0)]);
        assert_eq!(clips[0].id, c, "erstes Stück behält die ID");
    }

    #[test]
    fn ripple_roll_and_slip() {
        let (mut p, v, _) = setup();
        let a = add(&mut p, &v, "m3", 0.0).unwrap();
        p.apply(&Edit::TrimClip { clip_id: a.clone(), start: Time::ZERO, source_in: secs(2.0), source_out: secs(6.0) }).unwrap();
        let b = add(&mut p, &v, "m3", 4.0).unwrap();
        let c = add(&mut p, &v, "m3", 20.0).unwrap();
        let start = |p: &Project, id: &str| p.timeline.clip(id).unwrap().start;
        // Länger: spätere Clips rücken nach hinten, ohne Überlappung
        p.apply(&Edit::RippleTrim { clip_id: a.clone(), source_in: secs(1.0), source_out: secs(7.0) }).unwrap();
        assert_eq!((start(&p, &a), start(&p, &b), start(&p, &c)), (Time::ZERO, secs(6.0), secs(22.0)));
        // Kürzer: alles rückt nach vorn
        p.apply(&Edit::RippleTrim { clip_id: a.clone(), source_in: secs(1.0), source_out: secs(3.0) }).unwrap();
        assert_eq!((start(&p, &b), start(&p, &c)), (secs(2.0), secs(18.0)));
        // Rollen: Schnitt von 2 s auf 1,5 s, b beginnt früher und zeigt dafür früheres Material
        p.apply(&Edit::TrimClip { clip_id: b.clone(), start: secs(2.0), source_in: secs(3.0), source_out: secs(8.0) }).unwrap();
        p.apply(&Edit::RollEdit { clip_id: a.clone(), at: secs(1.5) }).unwrap();
        let (ca, cb) = (p.timeline.clip(&a).unwrap().clone(), p.timeline.clip(&b).unwrap().clone());
        assert_eq!((ca.end(), cb.start, cb.source_in, cb.end()), (secs(1.5), secs(1.5), secs(2.5), secs(7.0)));
        // Rollen ohne direkten Nachbarn geht nicht
        assert_eq!(p.apply(&Edit::RollEdit { clip_id: c.clone(), at: secs(19.0) }), Err(EditError::InvalidRange));
        // Slip: Lage bleibt, Inhalt verschiebt sich, Grenzen der Quelle gelten
        p.apply(&Edit::Slip { clip_id: b.clone(), offset: secs(1.0) }).unwrap();
        let cb = p.timeline.clip(&b).unwrap();
        assert_eq!((cb.start, cb.source_in, cb.source_out), (secs(1.5), secs(3.5), secs(9.0)));
        assert!(p.apply(&Edit::Slip { clip_id: b.clone(), offset: secs(5.0) }).is_err());
        // Slide: b rutscht zwischen a und d nach hinten; a wird länger, d beginnt später
        let d = add(&mut p, &v, "m3", 7.0).unwrap();
        p.apply(&Edit::Slide { clip_id: b.clone(), offset: secs(0.5) }).unwrap();
        let (ca, cb, cd) = (p.timeline.clip(&a).unwrap().clone(), p.timeline.clip(&b).unwrap().clone(), p.timeline.clip(&d).unwrap().clone());
        assert_eq!((ca.end(), cb.start, cb.end(), cd.start, cd.source_in), (secs(2.0), secs(2.0), secs(7.5), secs(7.5), secs(0.5)));
        // und zurück nach vorn
        p.apply(&Edit::Slide { clip_id: b.clone(), offset: secs(-0.4) }).unwrap();
        assert_eq!((p.timeline.clip(&a).unwrap().end(), p.timeline.clip(&d).unwrap().start), (secs(1.6), secs(7.1)));
        // nicht weiter, als das Material von d reicht (Anfang der Quelle)
        assert_eq!(p.apply(&Edit::Slide { clip_id: b.clone(), offset: secs(-0.5) }), Err(EditError::InvalidRange));
        assert!(p.apply(&Edit::Slide { clip_id: c.clone(), offset: secs(1.0) }).is_err());
    }

    #[test]
    fn speed_ramp_maps_time_and_survives_split() {
        let (mut p, v, _) = setup();
        let c = add(&mut p, &v, "m3", 1.0).unwrap();
        let rp = |src: f64, speed: f64| RampPoint { src, speed };
        // fest 2× als Rampe = wie speed 2
        p.apply(&Edit::SetRamp { clip_id: c.clone(), points: vec![rp(3.0, 2.0)] }).unwrap();
        assert_eq!(p.timeline.clip(&c).unwrap().duration(), secs(5.0));
        // 1× → 0,5× über die ersten 4 s, danach 0,5×
        p.apply(&Edit::SetRamp { clip_id: c.clone(), points: vec![rp(4.0, 0.5), rp(0.0, 1.0)] }).unwrap();
        let cl = p.timeline.clip(&c).unwrap().clone();
        let want = (0.5f64).ln() / -0.125 + 12.0;
        assert!((cl.duration().as_seconds_f64() - want).abs() < 1e-3, "{:?}", cl.duration());
        for x in [0.5, 3.9, 4.0, 7.25] {
            let t = cl.timeline_time(Time::from_seconds_f64(x));
            assert!((cl.source_time(t).as_seconds_f64() - x).abs() < 1e-4, "{x}");
        }
        assert!((cl.speed_at_source(2.0) - 0.75).abs() < 1e-9);
        // Teilen: beide Hälften zusammen so lang wie vorher, Bild an der Schnittstelle gleich
        let end = cl.end();
        p.apply(&Edit::SplitClip { clip_id: c.clone(), at: secs(6.0) }).unwrap();
        let tr = &p.timeline.tracks[0].clips;
        assert_eq!(tr.len(), 2);
        assert!((tr[1].end() - end).0.abs() <= 2 && (tr[0].end() - tr[1].start).0.abs() <= 2);
        assert_eq!(tr[1].ramp, tr[0].ramp);
        // feste Geschwindigkeit hebt die Rampe auf; ungültige Werte werden abgelehnt
        p.apply(&Edit::SetSpeed { clip_id: c.clone(), speed: 1.0 }).unwrap();
        assert!(p.timeline.clip(&c).unwrap().ramp.is_empty());
        assert_eq!(p.apply(&Edit::SetRamp { clip_id: c, points: vec![rp(1.0, 0.0)] }), Err(EditError::InvalidValue));
    }

    #[test]
    fn markers_and_youtube_chapters() {
        let (mut p, _, _) = setup();
        p.apply(&Edit::AddMarker { time: secs(75.0), label: "Teil zwei".into() }).unwrap();
        p.apply(&Edit::AddMarker { time: secs(12.5), label: String::new() }).unwrap();
        assert_eq!(p.timeline.youtube_chapters(), "0:00 Intro\n0:12 Kapitel 1\n1:15 Teil zwei");
        // Taktmarker zählen nicht als Kapitel
        p.apply(&Edit::SetBeatMarkers { times: vec![secs(0.5), secs(30.0)] }).unwrap();
        assert_eq!(p.timeline.youtube_chapters(), "0:00 Intro\n0:12 Kapitel 1\n1:15 Teil zwei");
        assert_eq!(p.timeline.markers.len(), 4);
        p.apply(&Edit::SetBeatMarkers { times: vec![] }).unwrap();
        assert_eq!(p.timeline.markers.len(), 2);
        let id = p.timeline.markers[0].id.clone();
        p.apply(&Edit::SetMarker { id: id.clone(), time: Time::ZERO, label: "Start".into() }).unwrap();
        assert_eq!(p.timeline.youtube_chapters(), "0:00 Start\n1:15 Teil zwei");
        p.apply(&Edit::RemoveMarker { id }).unwrap();
        assert_eq!(p.timeline.markers.len(), 1);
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
    fn speed_changes_length_and_source_mapping() {
        let (mut p, v, _) = setup();
        let c = add(&mut p, &v, "m3", 0.0).unwrap();
        let blocker = add(&mut p, &v, "m3", 15.0).unwrap();
        p.apply(&Edit::SetSpeed { clip_id: c.clone(), speed: 2.0 }).unwrap();
        let clip = p.timeline.clip(&c).unwrap();
        assert_eq!(clip.end(), secs(5.0));
        assert_eq!(clip.source_time(secs(1.0)), secs(2.0));
        // Halbe Geschwindigkeit → 20 s, überlappt den Clip bei 15 s
        assert_eq!(p.apply(&Edit::SetSpeed { clip_id: c.clone(), speed: 0.5 }), Err(EditError::Overlap));
        assert_eq!(p.apply(&Edit::SetSpeed { clip_id: c.clone(), speed: 50.0 }), Err(EditError::InvalidValue));
        // Teilen bei 2 s (= Quelle 4 s): beide Teile behalten Tempo 2
        p.apply(&Edit::SplitClip { clip_id: c, at: secs(2.0) }).unwrap();
        let parts = &p.timeline.tracks[0].clips;
        assert_eq!((parts[0].source_out, parts[1].source_in, parts[1].speed), (secs(4.0), secs(4.0), 2.0));
        assert_eq!(parts[1].end(), secs(5.0));
        let _ = blocker;
    }

    #[test]
    fn params_constant_and_keyframed() {
        let (mut p, v, _) = setup();
        let c = add(&mut p, &v, "m3", 2.0).unwrap();
        let set = |p: &mut Project, value: f64, at: f64| {
            p.apply(&Edit::SetParam { clip_id: c.clone(), param: ParamName::X, value, at: secs(at) }).unwrap()
        };
        set(&mut p, 100.0, 3.0);
        assert_eq!(p.timeline.clip(&c).unwrap().prop_at(ParamName::X, secs(8.0)), 100.0);
        // Keyframes: bei 2 s (Quelle 0 s) Wert 100, bei 6 s Wert 500
        p.apply(&Edit::AddKeyframe { clip_id: c.clone(), param: ParamName::X, at: secs(2.0) }).unwrap();
        set(&mut p, 500.0, 6.0);
        let clip = p.timeline.clip(&c).unwrap();
        assert_eq!(clip.props.x.keyframes.len(), 2);
        assert_eq!(clip.prop_at(ParamName::X, secs(4.0)), 300.0);
        // Deckkraft wird begrenzt
        p.apply(&Edit::SetParam { clip_id: c.clone(), param: ParamName::Opacity, value: 3.0, at: Time::ZERO }).unwrap();
        assert_eq!(p.timeline.clip(&c).unwrap().props.opacity.value, 1.0);
        p.apply(&Edit::RemoveKeyframe { clip_id: c.clone(), param: ParamName::X, at: secs(6.0) }).unwrap();
        assert!(p.apply(&Edit::RemoveKeyframe { clip_id: c, param: ParamName::X, at: secs(6.0) }).is_err());
    }

    #[test]
    fn tracks_can_be_added_and_removed() {
        let (mut p, v, _) = setup();
        p.apply(&Edit::AddTrack { kind: TrackKind::Video }).unwrap();
        assert_eq!(p.timeline.tracks[0].kind, TrackKind::Video);
        assert_ne!(p.timeline.tracks[0].id, v, "neue Videospur liegt oben");
        let new = p.timeline.tracks[0].id.clone();
        add(&mut p, &v, "m3", 0.0).unwrap();
        assert_eq!(p.apply(&Edit::RemoveTrack { track_id: v.clone() }), Err(EditError::TrackNotRemovable));
        p.apply(&Edit::RemoveTrack { track_id: new }).unwrap();
        let a = p.timeline.tracks[1].id.clone();
        assert_eq!(p.apply(&Edit::RemoveTrack { track_id: a }), Err(EditError::TrackNotRemovable), "letzte Audiospur");
    }

    #[test]
    fn old_files_without_props_still_load() {
        let json = r#"{"id":"c1","mediaId":"m1","start":0,"sourceIn":0,"sourceOut":10}"#;
        let c: Clip = serde_json::from_str(json).unwrap();
        assert_eq!((c.speed, c.props.scale.value), (1.0, 1.0));
    }

    fn vals(pairs: &[(&str, &[f64])]) -> BTreeMap<String, Vec<f64>> {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_vec())).collect()
    }

    #[test]
    fn effect_chain_add_move_toggle_remove() {
        let (mut p, v, _) = setup();
        let c = add(&mut p, &v, "m3", 0.0).unwrap();
        let add_fx = |p: &mut Project, id: &str| {
            p.apply(&Edit::AddEffect { clip_id: c.clone(), plugin_id: id.into(), plugin_version: "1.0.0".into(), params: vals(&[("amount", &[0.5])]), index: None }).unwrap();
            format!("e{}", p.next_id)
        };
        let blur = add_fx(&mut p, "meldori.gaussian-blur");
        let bw = add_fx(&mut p, "meldori.black-white");
        p.apply(&Edit::MoveEffect { clip_id: c.clone(), effect_id: bw.clone(), index: 0 }).unwrap();
        let order: Vec<_> = p.timeline.clip(&c).unwrap().effects.iter().map(|e| e.id.clone()).collect();
        assert_eq!(order, [bw.clone(), blur.clone()]);
        p.apply(&Edit::SetEffectEnabled { clip_id: c.clone(), effect_id: blur.clone(), enabled: false }).unwrap();
        assert!(!p.timeline.clip(&c).unwrap().effects[1].enabled);
        p.apply(&Edit::RemoveEffect { clip_id: c.clone(), effect_id: bw }).unwrap();
        assert_eq!(p.timeline.clip(&c).unwrap().effects.len(), 1);
        assert!(matches!(p.apply(&Edit::RemoveEffect { clip_id: c, effect_id: "e999".into() }), Err(EditError::UnknownEffect(_))));
    }

    #[test]
    fn effect_params_keyframes_and_split_copies_effects() {
        let (mut p, v, _) = setup();
        let c = add(&mut p, &v, "m3", 0.0).unwrap();
        p.apply(&Edit::AddEffect { clip_id: c.clone(), plugin_id: "x.y".into(), plugin_version: "1.0.0".into(), params: vals(&[("color", &[1.0, 0.0, 0.0, 1.0])]), index: None }).unwrap();
        let e = p.timeline.clip(&c).unwrap().effects[0].id.clone();
        p.apply(&Edit::AddEffectKeyframe { clip_id: c.clone(), effect_id: e.clone(), name: "color".into(), at: Time::ZERO }).unwrap();
        p.apply(&Edit::SetEffectParam { clip_id: c.clone(), effect_id: e.clone(), name: "color".into(), component: 1, value: 1.0, at: secs(4.0) }).unwrap();
        let clip = p.timeline.clip(&c).unwrap();
        let mid = plugin_values(&clip.effects[0].params, secs(2.0));
        assert_eq!(mid["color"], vec![1.0, 0.5, 0.0, 1.0], "nur Grün ist animiert");
        p.apply(&Edit::SplitClip { clip_id: c, at: secs(5.0) }).unwrap();
        assert_eq!(p.timeline.tracks[0].clips[1].effects.len(), 1);
    }

    #[test]
    fn transitions_need_adjacent_clip() {
        let (mut p, v, _) = setup();
        let a = add(&mut p, &v, "m3", 0.0).unwrap();
        let b = add(&mut p, &v, "m3", 10.0).unwrap();
        let lone = add(&mut p, &v, "m3", 25.0).unwrap();
        let set = |p: &mut Project, clip: &str, d: f64| {
            p.apply(&Edit::SetTransition { clip_id: clip.into(), plugin_id: "meldori.crossfade".into(), plugin_version: "1.0.0".into(), duration: secs(d), params: BTreeMap::new() })
        };
        assert_eq!(set(&mut p, &a, 1.0), Err(EditError::NoPreviousClip), "erster Clip");
        assert_eq!(set(&mut p, &lone, 1.0), Err(EditError::NoPreviousClip), "Lücke davor");
        assert_eq!(set(&mut p, &b, 30.0), Err(EditError::InvalidRange), "länger als die Clips");
        set(&mut p, &b, 1.0).unwrap();
        let track = &p.timeline.tracks[0];
        assert!(track.transition_at(secs(9.4)).is_none());
        let (ca, cb, _, progress) = track.transition_at(secs(10.25)).unwrap();
        assert_eq!((ca.id.as_str(), cb.id.as_str()), (a.as_str(), b.as_str()));
        assert!((progress - 0.75).abs() < 1e-9);
        // Teilen von B: der hintere Teil bekommt keinen Übergang
        p.apply(&Edit::SplitClip { clip_id: b.clone(), at: secs(15.0) }).unwrap();
        assert!(p.timeline.tracks[0].clips[2].transition_in.is_none());
        p.apply(&Edit::RemoveTransition { clip_id: b }).unwrap();
    }

    #[test]
    fn generator_clips_text_and_plugin() {
        let (mut p, v, a) = setup();
        let text = Generator::Text(TextSpec { text: "Hallo".into(), ..Default::default() });
        p.apply(&Edit::AddGenerator { track_id: Some(v.clone()), start: secs(1.0), duration: secs(4.0), generator: text.clone() }).unwrap();
        let c = p.timeline.tracks[0].clips[0].id.clone();
        assert_eq!(p.timeline.clip(&c).unwrap().end(), secs(5.0));
        // Generatoren nur auf Videospuren, beliebig verlängerbar
        assert_eq!(p.apply(&Edit::AddGenerator { track_id: Some(a), start: Time::ZERO, duration: secs(1.0), generator: text.clone() }), Err(EditError::WrongTrackKind));
        p.apply(&Edit::TrimClip { clip_id: c.clone(), start: secs(1.0), source_in: Time::ZERO, source_out: secs(600.0) }).unwrap();
        // Text ändern
        p.apply(&Edit::SetText { clip_id: c.clone(), text: TextSpec { text: "Neu".into(), size: 40.0, ..Default::default() } }).unwrap();
        assert!(matches!(&p.timeline.clip(&c).unwrap().generator, Some(Generator::Text(t)) if t.text == "Neu"));
        // Ohne Spur: neue Videospur oben
        let tracks = p.timeline.tracks.len();
        let solid = Generator::Plugin { plugin_id: "meldori.solid".into(), plugin_version: "1.0.0".into(), params: Default::default() };
        p.apply(&Edit::AddGenerator { track_id: None, start: Time::ZERO, duration: secs(2.0), generator: solid }).unwrap();
        assert_eq!(p.timeline.tracks.len(), tracks + 1);
        let s = p.timeline.tracks[0].clips[0].id.clone();
        p.apply(&Edit::SetGeneratorParam { clip_id: s.clone(), name: "color".into(), component: 2, value: 1.0 }).unwrap();
        assert_eq!(p.apply(&Edit::SetText { clip_id: s, text: TextSpec::default() }), Err(EditError::NotText));
    }

    #[test]
    fn keyframe_easing_can_be_changed() {
        let (mut p, v, _) = setup();
        let clip = add(&mut p, &v, "m3", 0.0).unwrap();
        p.apply(&Edit::AddKeyframe { clip_id: clip.clone(), param: ParamName::Opacity, at: Time::ZERO }).unwrap();
        p.apply(&Edit::SetParam { clip_id: clip.clone(), param: ParamName::Opacity, at: secs(2.0), value: 0.0 }).unwrap();
        let mid = |p: &Project| { let c = p.timeline.clip(&clip).unwrap(); c.prop_at(ParamName::Opacity, c.start + secs(1.0)) };
        let linear = mid(&p);
        p.apply(&Edit::SetKeyframeEasing { clip_id: clip.clone(), param: ParamName::Opacity, at: Time::ZERO, easing: Easing::Hold }).unwrap();
        assert!((linear - 0.5).abs() < 0.01, "{linear}");
        assert_eq!(mid(&p), 1.0, "Halten: Wert bleibt bis zum nächsten Keyframe");
        assert!(p.apply(&Edit::SetKeyframeEasing { clip_id: clip, param: ParamName::Opacity, at: secs(1.0), easing: Easing::EaseIn }).is_err());
    }

    #[test]
    fn paste_duplicates_with_new_ids_and_new_track_when_full() {
        let (mut p, v, _) = setup();
        let a = add(&mut p, &v, "m3", 0.0).unwrap();
        p.apply(&Edit::AddEffect { clip_id: a.clone(), plugin_id: "x.fx".into(), plugin_version: "1.0.0".into(), params: Default::default(), index: None }).unwrap();
        let item = PasteItem { track_id: v.clone(), clip: p.timeline.clip(&a).unwrap().clone() };
        let tracks_before = p.timeline.tracks.len();

        // Hinter das Original: gleiche Spur, neue IDs, gleiche Effekte
        p.apply(&Edit::PasteClips { items: vec![item.clone()], start: secs(10.0), target_track: None }).unwrap();
        let tr = &p.timeline.tracks[p.timeline.track_index(&v).unwrap()];
        assert_eq!(tr.clips.len(), 2);
        let copy = &tr.clips[1];
        assert_ne!(copy.id, a);
        assert_eq!(copy.start, secs(10.0));
        assert_ne!(copy.effects[0].id, tr.clips[0].effects[0].id);
        assert_eq!(copy.effects[0].plugin_id, "x.fx");

        // Auf belegte Stelle: neue Videospur oben
        p.apply(&Edit::PasteClips { items: vec![item], start: secs(2.0), target_track: None }).unwrap();
        assert_eq!(p.timeline.tracks.len(), tracks_before + 1);
        assert_eq!(p.timeline.tracks[0].clips[0].start, secs(2.0));

        assert_eq!(p.remove_media("m3"), Err(EditError::MediaInUse));
        p.apply(&Edit::SetTrackMuted { track_id: v.clone(), muted: true }).unwrap();
        assert!(p.timeline.tracks[p.timeline.track_index(&v).unwrap()].muted);
    }

    #[test]
    fn place_media_finds_free_track_or_makes_one() {
        let (mut p, v, _) = setup();
        add(&mut p, &v, "m3", 0.0).unwrap();
        let place = |p: &mut Project| p.apply(&Edit::PlaceMedia { media_id: "m3".into(), track_id: v.clone(), start: secs(2.0) });
        place(&mut p).unwrap();
        let videos = |p: &Project| p.timeline.tracks.iter().filter(|t| t.kind == TrackKind::Video).count();
        assert_eq!(videos(&p), 2, "belegt → neue Videospur");
        assert_eq!(p.timeline.tracks[0].clips[0].start, secs(2.0));
        // Wieder belegt (beide Spuren) → dritte Spur, alles ein Schritt
        place(&mut p).unwrap();
        assert_eq!(videos(&p), 3);
    }

    #[test]
    fn fades_clamp_split_and_factor() {
        let (mut p, v, _) = setup();
        let c = add(&mut p, &v, "m3", 0.0).unwrap(); // 10 s
        p.apply(&Edit::SetFades { clip_id: c.clone(), fade_in: secs(2.0), fade_out: secs(20.0) }).unwrap();
        let clip = p.timeline.clip(&c).unwrap().clone();
        assert_eq!((clip.fade_in, clip.fade_out), (secs(2.0), secs(8.0)), "zusammen höchstens Cliplänge");
        assert!((clip.fade_at(secs(1.0)) - 0.5).abs() < 1e-6);
        assert_eq!(clip.fade_at(secs(2.0)), 1.0, "zwischen den Blenden voll");
        assert!((clip.fade_at(secs(6.0)) - 0.5).abs() < 1e-6, "8 s Ausblenden: bei 6 s halb");
        assert_eq!(clip.fade_at(Time::ZERO), 0.0);
        p.apply(&Edit::SetFades { clip_id: c.clone(), fade_in: secs(1.0), fade_out: secs(1.0) }).unwrap();
        p.apply(&Edit::SplitClip { clip_id: c.clone(), at: secs(5.0) }).unwrap();
        let parts = &p.timeline.tracks[p.timeline.track_index(&v).unwrap()].clips;
        assert_eq!((parts[0].fade_in, parts[0].fade_out), (secs(1.0), Time::ZERO));
        assert_eq!((parts[1].fade_in, parts[1].fade_out), (Time::ZERO, secs(1.0)));
        // Alte Projekte ohne Felder bleiben lesbar, Nullwerte werden nicht gespeichert
        let json = serde_json::to_string(&parts[0]).unwrap();
        assert!(json.contains("fadeIn") && !json.contains("fadeOut"));
    }

    #[test]
    fn crop_is_a_param_and_old_files_still_load() {
        let (mut p, v, _) = setup();
        let c = add(&mut p, &v, "m3", 0.0).unwrap();
        p.apply(&Edit::SetParam { clip_id: c.clone(), param: ParamName::CropLeft, value: 2.0, at: Time::ZERO }).unwrap();
        assert_eq!(p.timeline.clip(&c).unwrap().prop_at(ParamName::CropLeft, Time::ZERO), 0.95, "begrenzt");
        // Projekt ohne Zuschnitt-Felder (älteres Format)
        let old: ClipProps = serde_json::from_str(r#"{"x":{"value":5}}"#).unwrap();
        assert_eq!((old.x.value, old.crop_top.value, old.scale.value), (5.0, 0.0, 1.0));
    }

    #[test]
    fn freeze_frame_splits_inserts_and_ripples() {
        let (mut p, v, _) = setup();
        let a = add(&mut p, &v, "m3", 0.0).unwrap(); // 0–10 s
        let b = add(&mut p, &v, "m3", 12.0).unwrap(); // 12–22 s
        p.apply(&Edit::InsertFreezeFrame { clip_id: a.clone(), at: secs(4.0), duration: secs(2.0) }).unwrap();
        let clips = &p.timeline.tracks[p.timeline.track_index(&v).unwrap()].clips;
        let spans: Vec<(f64, f64, bool)> = clips.iter().map(|c| (c.start.as_seconds_f64(), c.end().as_seconds_f64(), c.hold)).collect();
        assert_eq!(spans, vec![(0.0, 4.0, false), (4.0, 6.0, true), (6.0, 12.0, false), (14.0, 24.0, false)]);
        let hold = &clips[1];
        assert_eq!(hold.source_time(secs(5.5)), secs(4.0), "zeigt immer dasselbe Bild");
        assert_eq!(clips[3].id, b);
        // Standbild verlängern über das Medienende hinaus ist erlaubt (Bild bleibt)
        let h = hold.id.clone();
        p.apply(&Edit::DeleteClips { clip_ids: vec![clips[2].id.clone(), b], ripple: false }).unwrap();
        p.apply(&Edit::TrimClip { clip_id: h.clone(), start: secs(4.0), source_in: secs(4.0), source_out: secs(4.0 + 30.0) }).unwrap();
        let hold = p.timeline.clip(&h).unwrap();
        assert_eq!((hold.source_in, hold.duration()), (secs(4.0), secs(30.0)));
        // Teilen eines Standbilds: beide Teile zeigen dasselbe Bild
        p.apply(&Edit::SplitClip { clip_id: h.clone(), at: secs(10.0) }).unwrap();
        let parts: Vec<_> = p.timeline.tracks[0].clips.iter().filter(|c| c.hold).collect();
        assert_eq!(parts.len(), 2);
        assert!(parts.iter().all(|c| c.source_in == secs(4.0)));
        assert_eq!(parts[0].duration() + parts[1].duration(), secs(30.0));
    }

    #[test]
    fn set_keyframes_replaces_and_clamps() {
        let (mut p, v, _) = setup();
        let c = add(&mut p, &v, "m3", 0.0).unwrap();
        let kf = |t: f64, v: f64| Keyframe { time: secs(t), value: v, easing: Easing::Linear };
        p.apply(&Edit::SetKeyframes { clip_id: c.clone(), param: ParamName::Volume, value: 1.0, keyframes: vec![kf(4.0, 0.25), kf(1.0, 1.0), kf(2.0, 9.0)] }).unwrap();
        let vol = &p.timeline.clip(&c).unwrap().props.volume;
        assert_eq!(vol.keyframes.iter().map(|k| (k.time, k.value)).collect::<Vec<_>>(), vec![(secs(1.0), 1.0), (secs(2.0), 2.0), (secs(4.0), 0.25)]);
        p.apply(&Edit::SetKeyframes { clip_id: c.clone(), param: ParamName::Volume, value: 0.5, keyframes: vec![] }).unwrap();
        assert_eq!(p.timeline.clip(&c).unwrap().prop_at(ParamName::Volume, secs(3.0)), 0.5);
    }

    #[test]
    fn subtitles_track_and_srt() {
        let mut p = Project::new();
        let line = |a: f64, b: f64, t: &str| SubtitleLine { start: secs(a), end: secs(b), text: t.into() };
        let style = TextSpec { size: 54.0, ..Default::default() };
        p.apply(&Edit::AddSubtitles { lines: vec![line(1.0, 3.5, "Hallo"), line(3.0, 5.0, "Welt\nzwei"), line(6.0, 6.01, "zu kurz"), line(7.0, 8.0, " ")], style, y: 400.0 }).unwrap();
        let tr = &p.timeline.tracks[0];
        assert!(tr.subtitles && tr.kind == TrackKind::Video);
        assert_eq!(tr.clips.len(), 2);
        assert_eq!((tr.clips[0].start, tr.clips[0].end()), (secs(1.0), secs(3.0)), "an die nächste Zeile gekürzt");
        assert_eq!(tr.clips[1].props.y.value, 400.0);
        let srt = to_srt(tr);
        assert_eq!(srt, "1\n00:00:01,000 --> 00:00:03,000\nHallo\n\n2\n00:00:03,000 --> 00:00:05,000\nWelt\nzwei\n\n");
    }

    #[test]
    fn edits_roundtrip_as_json() {
        let e = Edit::MoveClip { clip_id: "c1".into(), track_id: "t1".into(), start: Time(5) };
        let json = serde_json::to_string(&e).unwrap();
        assert_eq!(json, r#"{"type":"moveClip","clipId":"c1","trackId":"t1","start":5}"#);
        assert_eq!(serde_json::from_str::<Edit>(&json).unwrap(), e);
    }
}
