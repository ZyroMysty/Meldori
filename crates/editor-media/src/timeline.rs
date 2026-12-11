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
use editor_core::project::{Clip, Generator, ParamName, Project, TextAlign, TextAnimation, TextSpec, TrackKind, plugin_values};
use editor_render::text::{TextAlignment, TextImage, TextRenderer, TextStyle};
use editor_plugin_api::PluginKind;
use editor_plugins::Registry;
use editor_render::{Compositor, EffectProgram, Item, Layer, RenderError, place, place_exact};
use editor_core::time::{TICKS_PER_SECOND, Time};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::{Arc, RwLock};

/// Generator-Plugin, dessen Effekte auf alles darunter wirken (Einstellungsebene).
pub const ADJUSTMENT: &str = "meldori.adjustment";

/// Projekt, das während der Wiedergabe ausgetauscht werden kann (Bearbeitungen live sehen).
pub type SharedProject = Arc<RwLock<Arc<Project>>>;
/// Geladene Plugins; der Wächter kann darin Plugins abschalten.
pub type SharedPlugins = Arc<RwLock<Registry>>;

/// Wo die Ebenen im zuletzt gezeigten Bild liegen (für die Griffe in der Vorschau).
#[derive(Debug, Clone, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FrameGeometry {
    pub width: u32,
    pub height: u32,
    /// Von unten nach oben
    pub layers: Vec<LayerGeometry>,
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LayerGeometry {
    pub clip_id: String,
    /// Ecken ohne Zuschnitt (oben links, oben rechts, unten rechts, unten links), Leinwandpixel
    pub corners: [[f32; 2]; 4],
    /// links, oben, rechts, unten
    pub crop: [f32; 4],
}

pub type SharedGeometry = Arc<std::sync::Mutex<FrameGeometry>>;

/// Ein Bild, das länger als das dauert, macht die beteiligten Plugins verdächtig.
const SLOW_FRAME: std::time::Duration = std::time::Duration::from_millis(1000);
/// Ab so vielen Auffälligkeiten wird ein Plugin abgeschaltet.
const STRIKES: u32 = 3;

const BLOCK: usize = 1024;
/// Zeitlimit pro Audio-Block (1024 Samples ≈ 21 ms): wer länger braucht, hängt vermutlich.
const WASM_AUDIO_LIMIT: std::time::Duration = std::time::Duration::from_millis(250);
const WASM_GENERATOR_LIMIT: std::time::Duration = std::time::Duration::from_millis(1000);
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
    plugins: SharedPlugins,
    audio_out: Option<Arc<editor_audio::AudioOutput>>,
    max_w: u32,
    max_h: u32,
    start: Time,
    geometry: SharedGeometry,
) -> Result<crate::player::Player, crate::player::PlayerError> {
    let duration = project.read().unwrap().timeline.duration();
    let pv = project.clone();
    let plugins_audio = plugins.clone();
    let video: crate::source::VideoFactory =
        Box::new(move || Ok(Box::new(TimelineVideo::new(pv, plugins, max_w, max_h).with_geometry(geometry).with_decoder_threads(crate::decode::PREVIEW_THREADS).with_proxies()) as Box<dyn VideoSource>));
    let audio: crate::source::AudioFactory =
        Box::new(move |rate| Ok(Box::new(TimelineAudio::new(project, plugins_audio, rate).with_meters()) as Box<dyn AudioSource>));
    crate::player::Player::from_sources(duration, Some(video), Some(audio), audio_out, start)
}

// ---------------------------------------------------------------- Video

struct ClipVideo {
    dec: VideoDecoder,
    still: bool,
    shown: Option<VideoFrame>,
    next: Option<VideoFrame>,
    /// Zuletzt gezeigte Bilder (älteste zuerst). Der Player rechnet im Pausenzustand voraus;
    /// springt die Vorschau danach zurück (z. B. bei jeder Änderung beim Ziehen im Bild),
    /// kommt das Bild von hier statt aus einer neuen Suche im Decoder.
    recent: VecDeque<VideoFrame>,
    /// Bild für den zuletzt abgefragten Zeitpunkt
    display: Option<VideoFrame>,
}

/// So viele Bilder bleiben höchstens für Rücksprünge erhalten …
const RECENT_FRAMES: usize = 12;
/// … und zusammen höchstens so viele Bytes (bei voller Vorschau also etwa 6 Bilder).
const RECENT_BYTES: usize = 48 << 20;

impl ClipVideo {
    fn new(dec: VideoDecoder, still: bool) -> Self {
        Self { dec, still, shown: None, next: None, recent: VecDeque::new(), display: None }
    }

    /// Bild der Quelle zum Quellzeitpunkt `t` (danach in `display`).
    fn frame_at(&mut self, t: Time) -> Result<(), DecodeError> {
        if self.still {
            if self.shown.is_none() {
                self.shown = self.dec.seek(Time::ZERO)?;
            }
            self.display.clone_from(&self.shown);
            return Ok(());
        }
        // Rücksprung auf ein kürzlich gezeigtes Bild?
        if self.shown.as_ref().is_some_and(|f| f.pts > t) {
            let hit = (0..self.recent.len()).rev().find(|&i| {
                let after = self.recent.get(i + 1).or(self.shown.as_ref()).map(|f| f.pts);
                self.recent[i].pts <= t && after.is_some_and(|a| t < a)
            });
            if let Some(i) = hit {
                self.display = Some(self.recent[i].clone());
                return Ok(());
            }
        }
        let sequential = self.shown.as_ref().is_some_and(|f| f.pts <= t && t - f.pts < FORWARD_LIMIT);
        if !sequential {
            self.recent.clear();
            self.shown = self.dec.seek(t)?;
            self.next = self.dec.next_frame()?;
        }
        while self.next.as_ref().is_some_and(|n| n.pts <= t) {
            if let Some(old) = self.shown.take() {
                self.recent.push_back(old);
                let mut bytes: usize = self.recent.iter().map(|f| f.rgba.len()).sum();
                while self.recent.len() > RECENT_FRAMES || (self.recent.len() > 2 && bytes > RECENT_BYTES) {
                    bytes -= self.recent.pop_front().map_or(0, |f| f.rgba.len());
                }
            }
            self.shown = self.next.take();
            self.next = self.dec.next_frame()?;
        }
        self.display.clone_from(&self.shown);
        Ok(())
    }
}

pub struct TimelineVideo {
    plugins: SharedPlugins,
    geometry: Option<SharedGeometry>,
    /// Auffälligkeiten pro Plugin-ID (Wächter).
    strikes: HashMap<String, u32>,
    shared: SharedProject,
    project: Arc<Project>,
    width: u32,
    height: u32,
    next_index: i64,
    clips: HashMap<String, ClipVideo>,
    /// `None` = noch nicht versucht, `Some(None)` = keine GPU verfügbar.
    compositor: Option<Option<Compositor>>,
    decoder_threads: usize,
    /// Wird beim ersten Textclip angelegt (Systemschriften laden dauert).
    text: Option<TextRenderer>,
    text_cache: HashMap<String, TextImage>,
    /// Durchsichtige Leinwand als Quelle für Generator-Plugins.
    blank: Vec<u8>,
    /// Laufende WASM-Generatoren pro Clip (Schlüssel des Plugins, Instanz) und ihr letztes Bild.
    wasm_gens: HashMap<String, (String, editor_wasm::WasmGenerator)>,
    /// After-Effects-Plugins: laufender Hilfsprozess je Plugin und gerechnete Bilder je Clip
    aex_procs: HashMap<String, editor_plugins::aex::AexProcess>,
    aex_frames: HashMap<String, (Vec<u8>, u32, u32)>,
    wasm_frames: HashMap<String, Vec<u8>>,
    transparent: bool,
    /// Vorschau: Proxy-Dateien statt der Originale öffnen
    proxies: bool,
}

/// Was auf einer Spur zu sehen ist: ein Clip oder ein Übergang zwischen zwei Clips.
enum Slot<'p> {
    Clip(&'p Clip),
    Transition(&'p Clip, &'p Clip, &'p editor_core::project::Transition, f64),
}

/// Animationszustand eines Textclips zu einem Zeitpunkt.
struct TextFrame {
    key: String,
    dx: f32,
    dy: f32,
    scale: f32,
    opacity: f32,
}

fn ease_out(p: f64) -> f64 {
    1.0 - (1.0 - p).powi(3)
}

/// Text-Animation: Fortschritt 0 (unsichtbar) bis 1 (fertig) für Ein- und Ausblenden.
fn text_frame(spec: &TextSpec, clip: &Clip, t: Time, k: f32, canvas: (u32, u32)) -> (TextFrame, Option<usize>) {
    let local = (t - clip.start).as_seconds_f64();
    let dur = clip.duration().as_seconds_f64();
    let anim = spec.animation_duration.as_seconds_f64().clamp(0.01, (dur / 2.0).max(0.01));
    let p_in = (local / anim).clamp(0.0, 1.0);
    let p_out = ((dur - local) / anim).clamp(0.0, 1.0);
    let (mut dx, mut dy, mut scale, mut opacity) = (0.0f64, 0.0f64, 1.0f64, 1.0f64);
    let chars = spec.text.chars().count();
    let mut visible: Option<usize> = None;
    for (kind, p, sign) in [(spec.animation_in, p_in, 1.0), (spec.animation_out, p_out, -1.0)] {
        let e = ease_out(p);
        match kind {
            TextAnimation::None => {}
            TextAnimation::Fade => opacity *= e,
            TextAnimation::SlideUp => {
                dy += (1.0 - e) * canvas.1 as f64 * 0.12 * sign;
                opacity *= e;
            }
            TextAnimation::SlideLeft => {
                dx += (1.0 - e) * canvas.0 as f64 * 0.15 * sign;
                opacity *= e;
            }
            TextAnimation::Pop => {
                // leicht über das Ziel hinaus, dann zurück
                let back = 1.0 + 2.7 * (p - 1.0).powi(3) + 1.7 * (p - 1.0).powi(2);
                scale *= 0.3 + 0.7 * back;
                opacity *= (p * 3.0).min(1.0);
            }
            TextAnimation::Typewriter => {
                let n = (p * chars as f64).floor() as usize;
                visible = Some(visible.map_or(n, |v| v.min(n)));
            }
        }
    }
    let key = format!("{spec:?}|{k}|{visible:?}");
    (TextFrame { key, dx: dx as f32, dy: dy as f32, scale: scale as f32, opacity: opacity as f32 }, visible)
}

fn rgba8(c: [f64; 4]) -> [u8; 4] {
    c.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)
}

impl TimelineVideo {
    /// Geometrie jedes gezeigten Bildes hier ablegen.
    /// Höchstzahl Decoder-Threads pro Clip (0 = alle Kerne, für den Export).
    pub fn with_decoder_threads(mut self, n: usize) -> Self {
        self.decoder_threads = n;
        self
    }

    /// Vorhandene Proxy-Dateien nutzen (nur Vorschau, nie Export).
    pub fn with_proxies(mut self) -> Self {
        self.proxies = true;
        self
    }

    pub fn with_geometry(mut self, g: SharedGeometry) -> Self {
        self.geometry = Some(g);
        self
    }

    pub fn new(shared: SharedProject, plugins: SharedPlugins, max_w: u32, max_h: u32) -> Self {
        let project = shared.read().unwrap().clone();
        let (width, height) = canvas_size(&project, max_w, max_h);
        Self::with_size(shared, plugins, width, height)
    }

    /// Feste Ausgabegröße (Export): auch größer als das Projektformat, Inhalte werden mitskaliert.
    pub fn with_size(shared: SharedProject, plugins: SharedPlugins, width: u32, height: u32) -> Self {
        let project = shared.read().unwrap().clone();
        Self {
            plugins,
            strikes: HashMap::new(),
            shared,
            project,
            width,
            height,
            next_index: 0,
            clips: HashMap::new(),
            compositor: None,
            text: None,
            decoder_threads: 0,
            text_cache: HashMap::new(),
            blank: vec![0; (width * height * 4) as usize],
            wasm_gens: HashMap::new(),
            aex_procs: HashMap::new(),
            aex_frames: HashMap::new(),
            wasm_frames: HashMap::new(),
            geometry: None,
            transparent: false,
            proxies: false,
        }
    }

    /// Durchsichtiger Hintergrund statt Schwarz (Export mit Alphakanal).
    pub fn set_transparent(&mut self, on: bool) {
        self.transparent = on;
    }

    /// Quellzeit eines Clips für `t`, auf vorhandenes Material begrenzt (Übergänge reichen über
    /// die Clipgrenzen hinaus; fehlt dort Material, steht das Rand-Bild).
    fn clamped_source(&self, clip: &Clip, t: Time) -> Time {
        let src = clip.source_time(t);
        let Some(m) = self.project.media(&clip.media_id) else { return src };
        if m.info.is_still() {
            return src.max(Time::ZERO);
        }
        let last = m.info.duration - self.project.settings.frame_rate.frame_duration().unwrap_or(Time(1));
        src.clamp(Time::ZERO, last.max(Time::ZERO))
    }

    fn ensure_decoder(&mut self, clip: &Clip, t: Time) -> Result<(), DecodeError> {
        let Some(media) = self.project.media(&clip.media_id).filter(|m| !m.missing) else { return Ok(()) };
        if !self.clips.contains_key(&clip.id) {
            let path = if self.proxies { crate::proxy::preview_path(&media.path) } else { media.path.clone() };
            let dec = VideoDecoder::open_with_threads(&path, self.width, self.height, self.decoder_threads)?;
            self.clips.insert(clip.id.clone(), ClipVideo::new(dec, media.info.is_still()));
        }
        let src = self.clamped_source(clip, t);
        self.clips.get_mut(&clip.id).unwrap().frame_at(src)?;
        Ok(())
    }

    fn render(&mut self, t: Time) -> Result<VideoFrame, DecodeError> {
        self.project = self.shared.read().unwrap().clone();
        let (w, h) = (self.width, self.height);
        let project = self.project.clone();

        // Was pro Spur zu sehen ist, von unten nach oben: ein Clip oder ein Übergang zwischen zwei Clips
        let slots: Vec<Slot> = project
            .timeline
            .tracks
            .iter()
            .rev()
            .filter(|tr| tr.kind == TrackKind::Video && !tr.muted)
            .filter_map(|tr| match tr.transition_at(t) {
                Some((a, b, tr_, p)) => Some(Slot::Transition(a, b, tr_, p)),
                None => tr.clip_at(t).map(Slot::Clip),
            })
            .collect();
        let mut active: Vec<String> = vec![];
        for slot in &slots {
            let clips: Vec<&Clip> = match slot {
                Slot::Clip(c) => vec![c],
                Slot::Transition(a, b, ..) => vec![a, b],
            };
            for c in clips {
                self.ensure_decoder(c, t)?;
                active.push(c.id.clone());
            }
        }

        // Textbilder vorbereiten (gesetzt wird nur, was sich geändert hat)
        let k = w as f32 / project.settings.width as f32; // Projektpixel → Leinwandpixel
        let mut text_frames: HashMap<String, TextFrame> = HashMap::new();
        for slot in &slots {
            let clips: Vec<&Clip> = match slot {
                Slot::Clip(c) => vec![c],
                Slot::Transition(a, b, ..) => vec![a, b],
            };
            for c in clips {
                let Some(Generator::Text(spec)) = &c.generator else { continue };
                let (frame, visible) = text_frame(spec, c, t, k, (w, h));
                if !self.text_cache.contains_key(&frame.key) {
                    if self.text_cache.len() > 200 {
                        self.text_cache.clear();
                    }
                    let renderer = self.text.get_or_insert_with(TextRenderer::new);
                    let img = renderer.render(&TextStyle {
                        text: &spec.text,
                        font: &spec.font,
                        size: spec.size as f32 * k,
                        color: rgba8(spec.color),
                        bold: spec.bold,
                        italic: spec.italic,
                        align: match spec.align {
                            TextAlign::Left => TextAlignment::Left,
                            TextAlign::Center => TextAlignment::Center,
                            TextAlign::Right => TextAlignment::Right,
                        },
                        outline_color: rgba8(spec.outline_color),
                        outline_width: spec.outline_width as f32 * k,
                        box_color: rgba8(spec.box_color),
                        visible_chars: visible,
                    });
                    self.text_cache.insert(frame.key.clone(), img);
                }
                text_frames.insert(c.id.clone(), frame);
            }
        }
        self.render_wasm_generators(&slots, t, w, h);
        self.render_aex(&slots, t);

        if self.compositor.is_none() {
            self.compositor = Some(Compositor::new().map_err(|e| eprintln!("GPU nicht verfügbar, einfache Vorschau: {e}")).ok());
        }
        let plugins = self.plugins.clone();
        let registry = plugins.read().unwrap();
        let mut used_plugins: Vec<String> = vec![];
        let keys: Vec<String> = registry.list().map(|p| p.cache_key()).collect();
        let key_of = |id: &str| keys.iter().find(|k| k.split('@').next() == Some(id)).map(String::as_str);

        let clips = &self.clips;
        let text_cache = &self.text_cache;
        let blank = &self.blank;
        let wasm_frames = &self.wasm_frames;
        let aex_frames = &self.aex_frames;
        let layer = |clip: &Clip, used: &mut Vec<String>| -> Option<Layer> {
            let p = |n| clip.prop_at(n, t) as f32;
            let src_t = clip.source_time(t);
            let mut effects: Vec<EffectProgram> = vec![];
            // Quelle: Text, Generator-Plugin oder Mediendatei
            let (rgba, fw, fh, corners, opacity): (&[u8], u32, u32, [[f32; 2]; 4], f32) = match &clip.generator {
                Some(Generator::Text(_)) => {
                    let tf = text_frames.get(&clip.id)?;
                    let img = text_cache.get(&tf.key)?;
                    let c = place_exact(w as f32, h as f32, img.width as f32, img.height as f32, p(ParamName::X) * k + tf.dx, p(ParamName::Y) * k + tf.dy, p(ParamName::Scale) * tf.scale, p(ParamName::Rotation));
                    (&img.rgba, img.width, img.height, c, p(ParamName::Opacity) * tf.opacity)
                }
                Some(Generator::Plugin { plugin_id, .. }) if registry.get(plugin_id).is_some_and(|p| p.wasm.is_some()) => {
                    let px = wasm_frames.get(&clip.id)?;
                    let c = place_exact(w as f32, h as f32, w as f32, h as f32, p(ParamName::X) * k, p(ParamName::Y) * k, p(ParamName::Scale), p(ParamName::Rotation));
                    (px.as_slice(), w, h, c, p(ParamName::Opacity))
                }
                Some(Generator::Plugin { plugin_id, .. }) if plugin_id == ADJUSTMENT => {
                    let c = place_exact(w as f32, h as f32, w as f32, h as f32, 0.0, 0.0, 1.0, 0.0);
                    (blank.as_slice(), w, h, c, p(ParamName::Opacity))
                }
                Some(Generator::Plugin { plugin_id, params, .. }) => {
                    let plugin = registry.get(plugin_id)?;
                    used.push(plugin_id.clone());
                    effects.push(EffectProgram {
                        key: key_of(plugin_id)?,
                        shader: &plugin.shader,
                        passes: plugin.manifest.passes,
                        params: plugin.manifest.pack_params(&plugin_values(params, src_t)),
                    });
                    let c = place_exact(w as f32, h as f32, w as f32, h as f32, p(ParamName::X) * k, p(ParamName::Y) * k, p(ParamName::Scale), p(ParamName::Rotation));
                    (blank.as_slice(), w, h, c, p(ParamName::Opacity))
                }
                None if aex_frames.contains_key(&clip.id) => {
                    let (px, fw, fh) = aex_frames.get(&clip.id)?;
                    let c = place(w as f32, h as f32, *fw as f32, *fh as f32, p(ParamName::X) * k, p(ParamName::Y) * k, p(ParamName::Scale), p(ParamName::Rotation));
                    (px.as_slice(), *fw, *fh, c, p(ParamName::Opacity))
                }
                None => {
                    let f = clips.get(&clip.id)?.display.as_ref()?;
                    let c = place(w as f32, h as f32, f.width as f32, f.height as f32, p(ParamName::X) * k, p(ParamName::Y) * k, p(ParamName::Scale), p(ParamName::Rotation));
                    (&f.rgba, f.width, f.height, c, p(ParamName::Opacity))
                }
            };
            effects.extend(clip
                .effects
                .iter()
                .filter(|fx| fx.enabled)
                .filter_map(|fx| {
                    let plugin = registry.get(&fx.plugin_id).filter(|p| p.manifest.kind == PluginKind::VideoEffect && p.aex.is_none() && p.lut.is_none())?;
                    used.push(fx.plugin_id.clone());
                    Some(EffectProgram {
                        key: key_of(&fx.plugin_id)?,
                        shader: &plugin.shader,
                        passes: plugin.manifest.passes,
                        params: plugin.manifest.pack_params(&plugin_values(&fx.params, src_t)),
                    })
                }),
            );
            // Blenden (Ein-/Ausblenden am Clip) wirken zusätzlich zur Deckkraft
            let opacity = opacity * clip.fade_at(t) as f32;
            let crop = [ParamName::CropLeft, ParamName::CropTop, ParamName::CropRight, ParamName::CropBottom].map(|n| p(n));
            Some(Layer { rgba, width: fw, height: fh, corners, opacity, crop, effects, blend: clip.blend.index(), adjust: matches!(&clip.generator, Some(Generator::Plugin { plugin_id, .. }) if plugin_id == ADJUSTMENT) })
        };
        let mut items: Vec<Item> = vec![];
        let mut geom: Vec<LayerGeometry> = vec![];
        let mut note = |c: &Clip, l: &Option<Layer>| {
            if let Some(l) = l {
                geom.push(LayerGeometry { clip_id: c.id.clone(), corners: l.corners, crop: l.crop });
            }
        };
        for slot in &slots {
            match slot {
                Slot::Clip(c) => {
                    let l = layer(c, &mut used_plugins);
                    note(c, &l);
                    items.extend(l.map(Item::Layer));
                }
                Slot::Transition(a, b, tr, progress) => {
                    let (la, lb) = (layer(a, &mut used_plugins), layer(b, &mut used_plugins));
                    note(a, &la);
                    note(b, &lb);
                    match (registry.get(&tr.plugin_id), key_of(&tr.plugin_id)) {
                        (Some(plugin), Some(key)) => {
                            used_plugins.push(tr.plugin_id.clone());
                            let program = EffectProgram {
                                key,
                                shader: &plugin.shader,
                                passes: 1,
                                params: plugin.manifest.pack_params(&plugin_values(&tr.params, Time::ZERO)),
                            };
                            items.push(Item::Transition { a: la, b: lb, program, progress: *progress as f32 });
                        }
                        // Plugin fehlt → harter Schnitt
                        _ => items.extend(if t < b.start { la } else { lb }.map(Item::Layer)),
                    }
                }
            }
        }

        if let Some(g) = &self.geometry {
            *g.lock().unwrap() = FrameGeometry { width: w, height: h, layers: geom };
        }
        let started = std::time::Instant::now();
        let composed = match self.compositor.as_mut().unwrap() {
            Some(c) => {
                c.transparent = self.transparent;
                Some(c.compose(w, h, &items, t.as_seconds_f64() as f32))
            }
            None => None,
        };
        let elapsed = started.elapsed();
        let rgba = match composed {
            Some(Ok(rgba)) => rgba,
            other => {
                // Keine GPU oder Grafikkarte verloren: einfache Vorschau der obersten Ebene
                let lost = matches!(other, Some(Err(RenderError::DeviceLost)));
                let mut rgba = vec![0u8; (w * h * 4) as usize];
                rgba.chunks_exact_mut(4).for_each(|px| px[3] = 255);
                if let Some(Item::Layer(top)) = items.last() {
                    blit_centered(top.rgba, top.width, top.height, &mut rgba, w, h);
                }
                drop(items);
                drop(registry);
                if lost {
                    self.compositor = None; // beim nächsten Bild neu anlegen
                    self.strike(&used_plugins, 2, "Grafikkarte wurde zurückgesetzt");
                }
                return self.finish(t, rgba, active);
            }
        };
        let rejected: Vec<String> = self.compositor.as_mut().unwrap().as_mut().map(|c| std::mem::take(&mut c.rejected)).unwrap_or_default().into_iter().map(|(k, _)| k).collect();
        drop(items);
        drop(registry);
        for key in rejected {
            let id = key.split('@').next().unwrap_or_default().to_string();
            self.plugins.write().unwrap().disable(&id, "Shader von der Grafikkarte abgelehnt");
        }
        if elapsed > SLOW_FRAME && !used_plugins.is_empty() {
            self.strike(&used_plugins, 1, "Zu langsam – automatisch deaktiviert");
        }
        self.finish(t, rgba, active)
    }

    /// WASM-Generatoren laufen auf der CPU; ihr Bild wird vor dem Zusammensetzen erzeugt.
    fn render_wasm_generators(&mut self, slots: &[Slot], t: Time, w: u32, h: u32) {
        let mut frames = HashMap::new();
        let mut failed = vec![];
        {
            let registry = self.plugins.read().unwrap();
            for slot in slots {
                let clips: Vec<&Clip> = match slot {
                    Slot::Clip(c) => vec![c],
                    Slot::Transition(a, b, ..) => vec![a, b],
                };
                for c in clips {
                    let Some(Generator::Plugin { plugin_id, params, .. }) = &c.generator else { continue };
                    let Some(plugin) = registry.get(plugin_id) else { continue };
                    let Some(module) = &plugin.wasm else { continue };
                    let key = plugin.cache_key();
                    if self.wasm_gens.get(&c.id).is_none_or(|(k, _)| *k != key) {
                        match editor_wasm::WasmGenerator::new(module, plugin.manifest.param_count(), WASM_GENERATOR_LIMIT) {
                            Ok(g) => {
                                self.wasm_gens.insert(c.id.clone(), (key, g));
                            }
                            Err(e) => {
                                failed.push((plugin_id.clone(), e.to_string()));
                                continue;
                            }
                        }
                    }
                    let values = plugin.manifest.flat_params(&plugin_values(params, c.source_time(t)));
                    let local = (t - c.start).as_seconds_f64() as f32;
                    match self.wasm_gens.get_mut(&c.id).unwrap().1.render(w, h, local, &values) {
                        Ok(px) => {
                            frames.insert(c.id.clone(), px);
                        }
                        Err(e) => failed.push((plugin_id.clone(), e.to_string())),
                    }
                }
            }
        }
        // Instanzen nicht mehr sichtbarer Clips freigeben
        self.wasm_gens.retain(|id, _| frames.contains_key(id));
        self.wasm_frames = frames;
        for (id, reason) in failed {
            eprintln!("WASM-Generator {id} abgeschaltet: {reason}");
            self.plugins.write().unwrap().disable(&id, &reason);
        }
    }

    /// CPU-Effekte (After-Effects-Plugins im Hilfsprozess, Farb-LUTs), bevor das Bild in den Compositor geht.
    fn render_aex(&mut self, slots: &[Slot], t: Time) {
        let plugins = self.plugins.clone();
        let registry = plugins.read().unwrap();
        let mut frames = HashMap::new();
        let mut failed: Vec<(String, String)> = vec![];
        for slot in slots {
            let clips: Vec<&Clip> = match slot {
                Slot::Clip(c) => vec![c],
                Slot::Transition(a, b, ..) => vec![a, b],
            };
            for c in clips {
                if c.generator.is_some() {
                    continue;
                }
                let fxs: Vec<_> = c.effects.iter().filter(|f| f.enabled).filter_map(|f| registry.get(&f.plugin_id).filter(|p| p.aex.is_some() || p.lut.is_some()).map(|p| (f, p))).collect();
                if fxs.is_empty() {
                    continue;
                }
                let Some(src) = self.clips.get(&c.id).and_then(|v| v.display.as_ref()) else { continue };
                let (w, h) = (src.width, src.height);
                let mut rgba = src.rgba.clone();
                let st = c.source_time(t);
                let frame = (st.as_seconds_f64() * 30.0).round() as i32;
                for (fx, plugin) in fxs {
                    let mut values: BTreeMap<String, Vec<f64>> = plugin.manifest.params.iter().map(|p| (p.id.clone(), p.default_values())).collect();
                    values.extend(plugin_values(&fx.params, st));
                    if let Some(lut) = &plugin.lut {
                        let strength = values.get("strength").and_then(|v| v.first()).copied().unwrap_or(100.0) / 100.0;
                        lut.apply(&mut rgba, strength as f32);
                        continue;
                    }
                    if !self.aex_procs.contains_key(&fx.plugin_id) {
                        match editor_plugins::aex::AexProcess::start(plugin.aex.as_ref().unwrap()) {
                            Ok(p) => {
                                self.aex_procs.insert(fx.plugin_id.clone(), p);
                            }
                            Err(e) => {
                                failed.push((fx.plugin_id.clone(), e));
                                break;
                            }
                        }
                    }
                    match self.aex_procs.get_mut(&fx.plugin_id).unwrap().render(&rgba, w, h, frame, &values) {
                        Ok(out) => rgba = out,
                        Err(e) => {
                            self.aex_procs.remove(&fx.plugin_id);
                            failed.push((fx.plugin_id.clone(), e));
                            break;
                        }
                    }
                }
                frames.insert(c.id.clone(), (rgba, w, h));
            }
        }
        drop(registry);
        self.aex_frames = frames;
        for (id, reason) in failed {
            eprintln!("After-Effects-Plugin {id}: {reason}");
            self.strike(&[id], 1, &reason);
        }
    }

    /// Wächter: Auffälligkeit für die beteiligten Plugins zählen, ab [`STRIKES`] abschalten.
    fn strike(&mut self, plugin_ids: &[String], weight: u32, reason: &str) {
        let mut ids = plugin_ids.to_vec();
        ids.sort();
        ids.dedup();
        for id in ids {
            let n = self.strikes.entry(id.clone()).or_default();
            *n += weight;
            if *n >= STRIKES {
                eprintln!("Plugin {id} abgeschaltet: {reason}");
                self.plugins.write().unwrap().disable(&id, reason);
            }
        }
    }

    fn finish(&mut self, t: Time, rgba: Vec<u8>, active: Vec<String>) -> Result<VideoFrame, DecodeError> {
        // Decoder von Clips, die gerade nicht laufen, freigeben (außer den nächsten pro Spur).
        let keep: Vec<String> = active.into_iter().chain(self.upcoming_clips(t)).collect();
        self.clips.retain(|id, _| keep.contains(id));
        Ok(VideoFrame { pts: t, width: self.width, height: self.height, rgba })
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
    /// Rampe: Bruchteil eines Samples über den Anfang von `buf` hinaus
    frac: f64,
}

pub struct TimelineAudio {
    shared: SharedProject,
    plugins: SharedPlugins,
    project: Arc<Project>,
    rate: u32,
    pos: Time,
    clips: HashMap<String, ClipAudio>,
    /// Laufende Audio-Effekte pro Effekt-ID (Schlüssel des Plugins, Instanz mit Zustand).
    fx: HashMap<String, (String, editor_wasm::AudioEffect)>,
    /// Pegel für das Mischpult mitschreiben (nur beim Abspielen, nicht beim Export)
    meters: bool,
}

/// Spitzenpegel eines Audio-Blocks (linear, vor dem Begrenzen): je Spur und gesamt.
#[derive(Debug, Clone)]
pub struct MeterBlock {
    pub at: Time,
    pub tracks: Vec<(String, [f32; 2])>,
    pub master: [f32; 2],
}

static METERS: std::sync::Mutex<VecDeque<MeterBlock>> = std::sync::Mutex::new(VecDeque::new());

/// Pegel an der Abspielposition `t` (der Ton wird vorausberechnet, darum die Zeitmarke).
/// `None`, wenn um `t` nichts gemischt wurde (Stillstand).
pub fn meters_at(t: Time) -> Option<MeterBlock> {
    let q = METERS.lock().unwrap();
    let window = Time::from_seconds_f64(0.15);
    q.iter().rev().find(|b| b.at <= t && t - b.at < window).cloned()
}

impl TimelineAudio {
    pub fn new(shared: SharedProject, plugins: SharedPlugins, rate: u32) -> Self {
        let project = shared.read().unwrap().clone();
        Self { shared, plugins, project, rate, pos: Time::ZERO, clips: HashMap::new(), fx: HashMap::new(), meters: false }
    }

    /// Pegel für [`meters_at`] mitschreiben.
    pub fn with_meters(mut self) -> Self {
        self.meters = true;
        self
    }

    /// Wendet die Audio-Effekte eines Clips auf `buf` an (Stereo, verschränkt).
    fn apply_effects(&mut self, clip: &Clip, buf: &mut [f32], at: Time) {
        let mut failed = vec![];
        {
            let registry = self.plugins.read().unwrap();
            for fx in clip.effects.iter().filter(|f| f.enabled) {
                let Some(plugin) = registry.get(&fx.plugin_id).filter(|p| p.manifest.kind == PluginKind::AudioEffect) else { continue };
                let Some(module) = &plugin.wasm else { continue };
                let key = plugin.cache_key();
                if self.fx.get(&fx.id).is_none_or(|(k, _)| *k != key) {
                    match editor_wasm::AudioEffect::new(module, self.rate, 2, BLOCK as u32, plugin.manifest.param_count(), WASM_AUDIO_LIMIT) {
                        Ok(inst) => {
                            self.fx.insert(fx.id.clone(), (key, inst));
                        }
                        Err(e) => {
                            failed.push((fx.plugin_id.clone(), e.to_string()));
                            continue;
                        }
                    }
                }
                let values = plugin.manifest.flat_params(&plugin_values(&fx.params, clip.source_time(at)));
                if let Err(e) = self.fx.get_mut(&fx.id).unwrap().1.process(buf, &values) {
                    failed.push((fx.plugin_id.clone(), e.to_string()));
                    self.fx.remove(&fx.id);
                }
            }
        }
        for (id, reason) in failed {
            eprintln!("Audio-Plugin {id} abgeschaltet: {reason}");
            self.plugins.write().unwrap().disable(&id, &reason);
        }
    }

    fn tick(&self) -> i64 {
        TICKS_PER_SECOND / self.rate as i64
    }

    fn mix_clip(&mut self, clip: &Clip, out: &mut [f32], block_end: Time) -> Result<(), DecodeError> {
        if clip.hold {
            return Ok(()); // Standbild hat keinen Ton
        }
        let Some(media) = self.project.media(&clip.media_id).filter(|m| !m.missing && m.info.audio.is_some()) else {
            return Ok(());
        };
        if !clip.ramp.is_empty() {
            let path = media.path.clone();
            return self.mix_ramp(clip, &path, out, block_end);
        }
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
            self.clips.insert(clip.id.clone(), ClipAudio { dec, speed: clip.speed, buf: VecDeque::new(), next_src: expected, eof: false, frac: 0.0 });
        }
        let volume = clip.prop_at(ParamName::Volume, from) as f32;
        let ca = self.clips.get_mut(&clip.id).unwrap();
        while ca.buf.len() < count * 2 && !ca.eof {
            match ca.dec.next_chunk()? {
                Some(c) => ca.buf.extend(c.samples),
                None => ca.eof = true,
            }
        }
        let mut samples: Vec<f32> = (0..count * 2).map(|_| ca.buf.pop_front().unwrap_or(0.0)).collect();
        ca.next_src = ca.next_src + Time((count as f64 * src_tick).round() as i64);
        if clip.effects.iter().any(|f| f.enabled) {
            self.apply_effects(clip, &mut samples, from);
        }
        let fades = !clip.fade_in.is_zero() || !clip.fade_out.is_zero();
        for (i, (o, s)) in out[offset * 2..(offset + count) * 2].iter_mut().zip(samples).enumerate() {
            let fade = if fades { clip.fade_at(from + Time((i / 2) as i64 * tick)) as f32 } else { 1.0 };
            *o += s * volume * fade;
        }
        Ok(())
    }
}

impl TimelineAudio {
    /// Ton eines Clips mit Geschwindigkeitsrampe: Quelle in normaler Rate decodieren und mit
    /// wechselnder Schrittweite abtasten (Tonhöhe folgt dem Tempo, wie bei einem Tonband).
    fn mix_ramp(&mut self, clip: &Clip, path: &std::path::Path, out: &mut [f32], block_end: Time) -> Result<(), DecodeError> {
        const RAMP: f64 = -1.0; // Kennung in `ClipAudio::speed`
        let tick = self.tick();
        let rate = self.rate as f64;
        let from = clip.start.max(self.pos);
        let to = clip.end().min(block_end);
        let offset = ((from - self.pos).0 / tick) as usize;
        let count = ((((to - from).0 + tick - 1) / tick) as usize).min(BLOCK - offset);
        let expected = clip.source_time(from);
        let tolerance = Time::from_seconds_f64(0.01);
        let needs_seek = self.clips.get(&clip.id).is_none_or(|c| {
            let at = c.next_src + Time::from_seconds_f64(c.frac / rate);
            c.speed != RAMP || (at - expected).0.abs() > tolerance.0
        });
        if needs_seek {
            let mut dec = match self.clips.remove(&clip.id) {
                Some(c) if c.speed == RAMP => c.dec,
                _ => AudioDecoder::open(path, self.rate)?,
            };
            dec.seek(expected)?;
            self.clips.insert(clip.id.clone(), ClipAudio { dec, speed: RAMP, buf: VecDeque::new(), next_src: expected, eof: false, frac: 0.0 });
        }
        let mut samples = vec![0f32; count * 2];
        {
            let ca = self.clips.get_mut(&clip.id).unwrap();
            for i in 0..count {
                let f = ca.frac.floor() as usize;
                while ca.buf.len() < (f + 2) * 2 && !ca.eof {
                    match ca.dec.next_chunk()? {
                        Some(c) => ca.buf.extend(c.samples),
                        None => ca.eof = true,
                    }
                }
                let k = (ca.frac - f as f64) as f32;
                for ch in 0..2 {
                    let a = ca.buf.get(f * 2 + ch).copied().unwrap_or(0.0);
                    let b = ca.buf.get((f + 1) * 2 + ch).copied().unwrap_or(a);
                    samples[i * 2 + ch] = a + (b - a) * k;
                }
                let src = ca.next_src.as_seconds_f64() + ca.frac / rate;
                ca.frac += clip.speed_at_source(src);
                let drop = (ca.frac.floor() as usize).min(ca.buf.len() / 2);
                ca.buf.drain(..drop * 2);
                ca.frac -= drop as f64;
                ca.next_src = ca.next_src + Time((drop as f64 * TICKS_PER_SECOND as f64 / rate).round() as i64);
            }
        }
        if clip.effects.iter().any(|f| f.enabled) {
            self.apply_effects(clip, &mut samples, from);
        }
        let volume = clip.prop_at(ParamName::Volume, from) as f32;
        let fades = !clip.fade_in.is_zero() || !clip.fade_out.is_zero();
        for (i, (o, s)) in out[offset * 2..(offset + count) * 2].iter_mut().zip(samples).enumerate() {
            let fade = if fades { clip.fade_at(from + Time((i / 2) as i64 * tick)) as f32 } else { 1.0 };
            *o += s * volume * fade;
        }
        Ok(())
    }
}

impl AudioSource for TimelineAudio {
    fn seek(&mut self, t: Time) -> Result<(), DecodeError> {
        self.pos = t;
        self.clips.clear();
        // Nach einem Sprung keinen alten Nachhall weiterklingen lassen
        for (_, fx) in self.fx.values_mut() {
            let _ = fx.reset();
        }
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
        let solo = project.timeline.tracks.iter().any(|t| t.solo && !t.muted);
        let pos = self.pos;
        let mut active_ids: Vec<&str> = vec![];
        let mut fx_ids: Vec<&str> = vec![];
        let mut levels = vec![];
        let mut track_buf = vec![0f32; BLOCK * 2];
        for track in project.timeline.tracks.iter().filter(|t| !t.muted && (!solo || t.solo)) {
            track_buf.fill(0.0);
            let mut any = false;
            for clip in track.clips.iter().filter(|c| c.start < block_end && pos < c.end()) {
                active_ids.push(&clip.id);
                fx_ids.extend(clip.effects.iter().map(|f| f.id.as_str()));
                self.mix_clip(clip, &mut track_buf, block_end)?;
                any = true;
            }
            // Mischpult: Pegel und Stereo-Position der Spur
            let gl = (track.volume * (1.0 - track.pan).min(1.0)) as f32;
            let gr = (track.volume * (1.0 + track.pan).min(1.0)) as f32;
            let mut peak = [0f32; 2];
            if any {
                for (o, fr) in out.chunks_exact_mut(2).zip(track_buf.chunks_exact(2)) {
                    let (l, r) = (fr[0] * gl, fr[1] * gr);
                    peak = [peak[0].max(l.abs()), peak[1].max(r.abs())];
                    o[0] += l;
                    o[1] += r;
                }
            }
            if self.meters {
                levels.push((track.id.clone(), peak));
            }
        }
        self.clips.retain(|id, _| active_ids.contains(&id.as_str()));
        self.fx.retain(|id, _| fx_ids.contains(&id.as_str()));
        let mut master = [0f32; 2];
        for fr in out.chunks_exact_mut(2) {
            for (s, m) in fr.iter_mut().zip(master.iter_mut()) {
                *m = m.max(s.abs());
                *s = s.clamp(-1.0, 1.0);
            }
        }
        if self.meters {
            let mut q = METERS.lock().unwrap();
            q.push_back(MeterBlock { at: self.pos, tracks: levels, master });
            while q.len() > 256 {
                q.pop_front();
            }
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
    use editor_core::project::{Edit, Generator, TextAnimation, TextSpec};

    fn secs(s: f64) -> Time {
        Time::from_seconds_f64(s)
    }

    /// Timeline: [0–2 s Video ab 5 s] [Lücke 2–3 s] [3–5 s Bild] ; Audio: Ton 0–3 s auf A1
    fn shared(p: Project) -> SharedProject {
        Arc::new(RwLock::new(Arc::new(p)))
    }

    fn plugins() -> SharedPlugins {
        let r = Registry::load(&[(editor_plugins::builtin_dir_in_repo(), editor_plugins::Origin::Builtin)]);
        Arc::new(RwLock::new(r))
    }

    fn video(p: Project) -> TimelineVideo {
        TimelineVideo::new(shared(p), plugins(), 480, 270)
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
        let mut v = video((*p).clone());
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
        let mut seq = video((*p).clone());
        seq.seek(Time::ZERO).unwrap();
        let mut at_1s = None;
        for i in 1..=30 {
            let f = seq.next_frame().unwrap().unwrap();
            if i == 30 {
                at_1s = Some(f);
            }
        }
        let mut jump = video((*p).clone());
        let f = jump.seek(secs(1.0)).unwrap().unwrap();
        assert_eq!(f.rgba, at_1s.unwrap().rgba);
    }

    fn rms(s: &[f32]) -> f32 {
        (s.iter().map(|x| x * x).sum::<f32>() / s.len() as f32).sqrt()
    }

    /// Nur der Ton auf der Audiospur, mit einem Audio-Effekt.
    fn tone_with_effect(plugin_id: &str, params: &[(&str, f64)]) -> Project {
        let mut p = Project::new();
        let tone = p.add_media(test_media("tone_48k_mono.wav"), probe(&test_media("tone_48k_mono.wav")).unwrap()).id.clone();
        let at = p.timeline.tracks[1].id.clone();
        p.apply(&Edit::AddClip { track_id: at, media_id: tone, start: Time::ZERO, source_in: None, source_out: Some(secs(2.0)) }).unwrap();
        let clip_id = p.timeline.tracks[1].clips[0].id.clone();
        let params = params.iter().map(|(k, v)| (k.to_string(), vec![*v])).collect();
        p.apply(&Edit::AddEffect { clip_id, plugin_id: plugin_id.into(), plugin_version: "1.0.0".into(), params, index: None }).unwrap();
        p
    }

    fn render_audio(a: &mut TimelineAudio) -> Vec<f32> {
        a.seek(Time::ZERO).unwrap();
        let mut all = vec![];
        while let Some(c) = a.next_chunk().unwrap() {
            all.extend(c.samples);
        }
        all
    }

    #[test]
    fn freeze_frame_shows_one_picture_and_no_sound() {
        let mut p = Project::new();
        let m = p.add_media(test_media("ramp_5s.mp4"), probe(&test_media("ramp_5s.mp4")).unwrap()).id.clone();
        let vt = p.timeline.tracks[0].id.clone();
        p.apply(&Edit::AddClip { track_id: vt, media_id: m, start: Time::ZERO, source_in: None, source_out: None }).unwrap();
        let id = p.timeline.tracks[0].clips[0].id.clone();
        p.apply(&Edit::InsertFreezeFrame { clip_id: id, at: secs(1.0), duration: secs(2.0) }).unwrap();
        let luma = |f: &VideoFrame| f.rgba.chunks_exact(4).map(|c| c[1] as u64).sum::<u64>() / (f.rgba.len() / 4) as u64;
        let mut v = video(p.clone());
        let a = luma(&v.seek(secs(1.2)).unwrap().unwrap());
        let b = luma(&v.seek(secs(2.8)).unwrap().unwrap());
        let after = luma(&v.seek(secs(3.5)).unwrap().unwrap()); // Quelle bei 1,5 s
        assert!(a.abs_diff(b) <= 2, "Standbild bleibt gleich: {a} vs {b}");
        assert!(after > a + 10, "danach läuft das Video weiter: {after} vs {a}");
        let out = render_audio(&mut TimelineAudio::new(shared(p), plugins(), 48_000));
        let sec = |t: f64| &out[(t * 96_000.0) as usize..(t * 96_000.0) as usize + 9600];
        assert!(rms(sec(1.5)) < 1e-4 && rms(sec(3.5)) > 0.05, "Standbild ist still, danach Ton");
    }

    #[test]
    fn fades_apply_to_sound_and_picture() {
        // Ton: Einblenden 1 s → am Anfang leise, danach voll
        let mut p = tone_with_effect("meldori.compressor", &[]);
        let clip = p.timeline.tracks[1].clips[0].clone();
        p.timeline.tracks[1].clips[0].effects.clear();
        p.apply(&Edit::SetFades { clip_id: clip.id.clone(), fade_in: secs(1.0), fade_out: Time::ZERO }).unwrap();
        let out = render_audio(&mut TimelineAudio::new(shared(p), plugins(), 48_000));
        let (early, late) = (rms(&out[..4800]), rms(&out[150_000..160_000]));
        assert!(early < late * 0.15, "{early} vs {late}");

        // Bild: Farbfläche mit Einblenden 1 s
        let mut p = Project::new();
        let solid = Generator::Plugin { plugin_id: "meldori.solid".into(), plugin_version: "1.0.0".into(), params: Default::default() };
        p.apply(&Edit::AddGenerator { track_id: None, start: Time::ZERO, duration: secs(2.0), generator: solid }).unwrap();
        let id = p.timeline.tracks[0].clips[0].id.clone();
        p.apply(&Edit::SetFades { clip_id: id, fade_in: secs(1.0), fade_out: Time::ZERO }).unwrap();
        let mut v = video(p);
        let bright = |f: &VideoFrame| f.rgba.chunks_exact(4).map(|c| c[0] as u64 + c[1] as u64 + c[2] as u64).sum::<u64>();
        let a = v.seek(secs(0.1)).unwrap().unwrap();
        let b = v.seek(secs(1.5)).unwrap().unwrap();
        assert!(bright(&a) * 5 < bright(&b), "{} vs {}", bright(&a), bright(&b));
    }

    #[test]
    fn audio_effects_change_the_sound() {
        let mut plain = tone_with_effect("meldori.compressor", &[]);
        plain.timeline.tracks[1].clips[0].effects[0].enabled = false;
        let dry = render_audio(&mut TimelineAudio::new(shared(plain), plugins(), 48_000));
        let p = tone_with_effect("meldori.compressor", &[("threshold", -40.0), ("ratio", 20.0)]);
        let wet = render_audio(&mut TimelineAudio::new(shared(p), plugins(), 48_000));
        assert_eq!(dry.len(), wet.len());
        let (d, w) = (rms(&dry[48_000..]), rms(&wet[48_000..]));
        assert!(w < d * 0.6 && w > 0.001, "Kompressor: {d} → {w}");
    }

    #[test]
    fn hanging_audio_plugin_is_stopped_and_disabled() {
        let root = std::env::temp_dir().join(format!("meldori-hang-{}", std::process::id()));
        let dir = root.join("hang");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("manifest.json"), r#"{"id":"test.hang","name":{"de":"Hängt"},"version":"1.0.0","apiVersion":1,"kind":"audio-effect","author":{"name":"T"},"entry":{"wasm":"plugin.wasm"}}"#).unwrap();
        let wasm = wat::parse_str(
            r#"(module (memory (export "memory") 1)
              (func (export "meldori_init") (param i32 i32 i32) (result i32) i32.const 0)
              (func (export "meldori_params") (result i32) i32.const 0)
              (func (export "meldori_buffer") (result i32) i32.const 1024)
              (func (export "meldori_reset"))
              (func (export "meldori_process") (param i32) (loop $l (br $l))))"#,
        )
        .unwrap();
        std::fs::write(dir.join("plugin.wasm"), wasm).unwrap();
        let reg = Registry::load(&[(editor_plugins::builtin_dir_in_repo(), editor_plugins::Origin::Builtin), (root, editor_plugins::Origin::User)]);
        assert!(reg.errors().is_empty(), "{:?}", reg.errors());
        let plugins = Arc::new(RwLock::new(reg));
        let mut p = tone_with_effect("test.hang", &[]);
        p.timeline.tracks[1].clips[0].effects[0].plugin_version = "1.0.0".into();
        let mut a = TimelineAudio::new(shared(p), plugins.clone(), 48_000);
        let started = std::time::Instant::now();
        let out = render_audio(&mut a);
        assert!(started.elapsed() < std::time::Duration::from_secs(3), "{:?}", started.elapsed());
        assert!((out.len() as f64 / 96_000.0 - 2.0).abs() < 0.05, "Ton läuft weiter");
        assert!(rms(&out[48_000..]) > 0.02, "nach dem Abschalten ist der Ton ohne Effekt zu hören");
        let r = plugins.read().unwrap();
        assert!(r.get("test.hang").is_none());
        assert!(r.errors().iter().any(|e| e.message.contains("Zeitlimit")), "{:?}", r.errors());
    }

    #[test]
    fn mixes_audio_of_video_and_audio_track() {
        let p = project();
        let mut a = TimelineAudio::new(shared((*p).clone()), plugins(), 48_000);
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
    fn mixer_pan_solo_and_meters() {
        let mut p = (*project()).clone();
        let (vt, at) = (p.timeline.tracks[0].id.clone(), p.timeline.tracks[1].id.clone());
        let chan = |all: &[f32], s: f64, c: usize| -> f32 {
            let i = (s * 96_000.0) as usize;
            rms(&all[i..i + 4800].iter().skip(c).step_by(2).copied().collect::<Vec<_>>())
        };
        // ganz links: rechts still
        p.apply(&Edit::SetTrackMix { track_id: at.clone(), volume: None, pan: Some(-1.0), solo: None }).unwrap();
        let all = render_audio(&mut TimelineAudio::new(shared(p.clone()), plugins(), 48_000).with_meters());
        assert!(chan(&all, 2.5, 0) > 0.02 && chan(&all, 2.5, 1) < 0.001, "{} {}", chan(&all, 2.5, 0), chan(&all, 2.5, 1));
        let m = meters_at(secs(2.5)).expect("Pegel");
        let tm = m.tracks.iter().find(|(id, _)| *id == at).unwrap().1;
        assert!(tm[0] > 0.02 && tm[1] == 0.0, "{tm:?}");
        // Bildspur auf Solo: der Ton der Tonspur fehlt
        p.apply(&Edit::SetTrackMix { track_id: vt, volume: None, pan: None, solo: Some(true) }).unwrap();
        let all = render_audio(&mut TimelineAudio::new(shared(p.clone()), plugins(), 48_000));
        assert!(chan(&all, 2.5, 0) < 0.001);
        assert!(chan(&all, 1.0, 0) > 0.005, "Solo-Spur klingt");
        // Lautstärke 0 auf der Tonspur ohne Solo
        p.apply(&Edit::SetTrackMix { track_id: p.timeline.tracks[0].id.clone(), volume: None, pan: None, solo: Some(false) }).unwrap();
        p.apply(&Edit::SetTrackMix { track_id: at, volume: Some(0.0), pan: None, solo: None }).unwrap();
        let all = render_audio(&mut TimelineAudio::new(shared(p), plugins(), 48_000));
        assert!(chan(&all, 2.5, 0) < 0.001);
    }

    #[test]
    fn speed_ramp_changes_pitch_smoothly() {
        use editor_core::project::RampPoint;
        let mut p = Project::new();
        let tone = p.add_media(test_media("tone_48k_mono.wav"), probe(&test_media("tone_48k_mono.wav")).unwrap()).id.clone();
        let at = p.timeline.tracks[1].id.clone();
        p.apply(&Edit::AddClip { track_id: at.clone(), media_id: tone, start: Time::ZERO, source_in: None, source_out: None }).unwrap();
        let id = p.timeline.tracks[1].clips[0].id.clone();
        p.apply(&Edit::SetRamp { clip_id: id, points: vec![RampPoint { src: 0.0, speed: 1.0 }, RampPoint { src: 3.0, speed: 0.5 }] }).unwrap();
        let dur = p.timeline.duration().as_seconds_f64();
        assert!((dur - 2f64.ln() * 6.0).abs() < 0.01, "{dur}");
        let all = render_audio(&mut TimelineAudio::new(shared(p), plugins(), 48_000));
        assert!(((all.len() / 2) as f64 / 48_000.0 - dur).abs() < 0.03);
        // Nulldurchgänge je Sekunde ≈ 2 × Frequenz
        let freq = |s: f64| {
            let i = (s * 48_000.0) as usize * 2;
            let w: Vec<f32> = all[i..i + 9600].iter().step_by(2).copied().collect();
            w.windows(2).filter(|x| (x[0] < 0.0) != (x[1] < 0.0)).count() as f64 / 0.1 / 2.0
        };
        let (a, b) = (freq(0.05), freq(dur - 0.2));
        assert!((a - 880.0).abs() < 40.0 && (b - 450.0).abs() < 40.0, "{a} {b}");
    }

    #[test]
    fn audio_seek_mid_clip() {
        let p = project();
        let mut a = TimelineAudio::new(shared((*p).clone()), plugins(), 48_000);
        a.seek(secs(4.5)).unwrap();
        let c = a.next_chunk().unwrap().unwrap();
        assert_eq!(c.pts, secs(4.5));
        a.seek(secs(5.0)).unwrap();
        assert!(a.next_chunk().unwrap().is_none(), "Ende der Timeline");
    }

    #[test]
    fn timeline_player_starts_at_given_position() {
        let player = timeline_player(shared((*project()).clone()), plugins(), None, 480, 270, secs(3.5), SharedGeometry::default()).unwrap();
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
        let render = |p: &Project, t: f64| video(p.clone()).seek(secs(t)).unwrap().unwrap();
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
        let mut a = TimelineAudio::new(shared(p), plugins(), 48_000);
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
        let mut v = TimelineVideo::new(handle.clone(), plugins(), 480, 270);
        let before = v.seek(secs(0.5)).unwrap().unwrap();
        let mut p = (**handle.read().unwrap()).clone();
        let clip = p.timeline.tracks[0].clips[0].id.clone();
        p.apply(&Edit::SetParam { clip_id: clip, param: ParamName::Opacity, value: 0.0, at: Time::ZERO }).unwrap();
        *handle.write().unwrap() = Arc::new(p);
        let after = v.seek(secs(0.5)).unwrap().unwrap();
        assert!(!is_black(&before) && is_black(&after), "Änderung sofort sichtbar");
    }

    fn saturation(f: &VideoFrame) -> f64 {
        let s: f64 = f.rgba.chunks_exact(4).map(|p| (p[0].max(p[1]).max(p[2]) - p[0].min(p[1]).min(p[2])) as f64).sum();
        s / (f.width * f.height) as f64
    }

    #[test]
    fn effect_plugins_apply_and_missing_ones_are_skipped() {
        let mut p = (*project()).clone();
        let clip = p.timeline.tracks[0].clips[0].id.clone();
        let colorful = saturation(&video(p.clone()).seek(secs(0.5)).unwrap().unwrap());
        for id in ["meldori.black-white", "test.gibt-es-nicht"] {
            p.apply(&Edit::AddEffect { clip_id: clip.clone(), plugin_id: id.into(), plugin_version: "1.0.0".into(), params: Default::default(), index: None }).unwrap();
        }
        let grey = saturation(&video(p.clone()).seek(secs(0.5)).unwrap().unwrap());
        assert!(colorful > 50.0 && grey < 2.0, "bunt {colorful}, grau {grey}");
        let fx = p.timeline.tracks[0].clips[0].effects[0].id.clone();
        p.apply(&Edit::SetEffectEnabled { clip_id: clip, effect_id: fx, enabled: false }).unwrap();
        assert!(saturation(&video(p).seek(secs(0.5)).unwrap().unwrap()) > 50.0, "ausgeschaltet");
    }

    #[test]
    fn transition_dips_through_color() {
        let mut p = (*project()).clone();
        let vt = p.timeline.tracks[0].id.clone();
        // Lücke schließen: Bild direkt an das Video (endet bei 2 s)
        let img = p.timeline.tracks[0].clips[1].id.clone();
        p.apply(&Edit::MoveClip { clip_id: img.clone(), track_id: vt, start: secs(2.0) }).unwrap();
        let mut white = std::collections::BTreeMap::new();
        white.insert("color".to_string(), vec![1.0, 1.0, 1.0, 1.0]);
        p.apply(&Edit::SetTransition { clip_id: img, plugin_id: "meldori.dip-to-color".into(), plugin_version: "1.0.0".into(), duration: secs(1.0), params: white }).unwrap();
        let f = video(p).seek(secs(2.0)).unwrap().unwrap();
        assert!(f.rgba.chunks_exact(4).all(|px| px[0] > 245 && px[1] > 245 && px[2] > 245), "Mitte des Übergangs ist weiß");
    }

    #[test]
    fn watchdog_disables_plugin_after_strikes() {
        let mut v = video((*project()).clone());
        let ids = vec!["meldori.glitch".to_string()];
        v.strike(&ids, 1, "test");
        v.strike(&ids, 1, "test");
        assert!(v.plugins.read().unwrap().get("meldori.glitch").is_some());
        v.strike(&ids, 1, "test");
        assert!(v.plugins.read().unwrap().get("meldori.glitch").is_none());
    }

    fn bright(f: &VideoFrame) -> usize {
        f.rgba.chunks_exact(4).filter(|p| p[0] > 200 && p[1] > 200 && p[2] > 200).count()
    }

    fn title(anim: TextAnimation) -> Project {
        let mut p = Project::new();
        let spec = TextSpec { text: "MELDORI".into(), size: 160.0, animation_in: anim, animation_out: TextAnimation::None, animation_duration: secs(1.0), ..Default::default() };
        p.apply(&Edit::AddGenerator { track_id: None, start: secs(1.0), duration: secs(4.0), generator: Generator::Text(spec) }).unwrap();
        p
    }

    #[test]
    fn title_fades_in() {
        let mut v = video(title(TextAnimation::Fade));
        let before = bright(&v.seek(secs(0.5)).unwrap().unwrap());
        let early = bright(&v.seek(secs(1.1)).unwrap().unwrap());
        let done = bright(&v.seek(secs(2.5)).unwrap().unwrap());
        assert_eq!(before, 0, "vor dem Clip nichts");
        assert!(done > 1500, "Titel sichtbar: {done}");
        assert!(early < done / 2, "am Anfang noch blass: {early} von {done}");
    }

    #[test]
    fn typewriter_and_slide_animations() {
        let mut tw = video(title(TextAnimation::Typewriter));
        let part = bright(&tw.seek(secs(1.4)).unwrap().unwrap());
        let full = bright(&tw.seek(secs(2.5)).unwrap().unwrap());
        assert!(part > 0 && part < full * 3 / 4, "{part} von {full}");
        // Hereinschieben von unten: Schwerpunkt wandert nach oben
        let mut up = video(title(TextAnimation::SlideUp));
        let cy = |f: &VideoFrame| {
            let (mut s, mut n) = (0usize, 0usize);
            for (i, p) in f.rgba.chunks_exact(4).enumerate() {
                if p[0] > 128 { s += i / f.width as usize; n += 1; }
            }
            s as f64 / n.max(1) as f64
        };
        let y_early = cy(&up.seek(secs(1.3)).unwrap().unwrap());
        let y_done = cy(&up.seek(secs(2.5)).unwrap().unwrap());
        assert!(y_early > y_done + 3.0, "{y_early} → {y_done}");
    }

    #[test]
    fn generator_plugins_render_as_layers() {
        let mut p = Project::new();
        let shape = Generator::Plugin { plugin_id: "meldori.shape".into(), plugin_version: "1.0.0".into(), params: Default::default() };
        p.apply(&Edit::AddGenerator { track_id: None, start: Time::ZERO, duration: secs(2.0), generator: shape }).unwrap();
        let f = video(p).seek(secs(1.0)).unwrap().unwrap();
        let center = &f.rgba[((135 * 480 + 240) * 4)..((135 * 480 + 240) * 4 + 4)];
        assert_eq!(&f.rgba[0..3], &[0, 0, 0], "Rand schwarz");
        assert!(center[0] > 200 && center[1] > 200, "Form in der Mitte: {center:?}");
    }

    #[test]
    fn canvas_follows_project_format() {
        let mut p = Project::new();
        p.settings.width = 1080;
        p.settings.height = 1920;
        assert_eq!(canvas_size(&p, 960, 540), (302, 540));
    }
}
