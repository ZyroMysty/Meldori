//! Filmstreifen und Tonwellen für die Timeline. Pro Medium einmal im Hintergrund geladen
//! (der Kern speichert sie auf der Festplatte zwischen), nacheinander, damit nichts stockt.

use editor_core::project::MediaAsset;
use editor_host::Host;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

pub const PEAKS_PER_SECOND: f64 = 100.0;

pub struct Strip {
    pub tex: egui::TextureHandle,
    /// Quellzeit (s) je Vorschaubild
    pub times: Vec<f32>,
    /// Größe eines Bildes im Streifen
    pub w: u32,
    pub h: u32,
}

enum Loaded {
    Strip(String, Option<(egui::ColorImage, Vec<f32>, u32, u32)>),
    Wave(String, Option<Vec<u8>>),
}

enum Job {
    Strip(String, String),
    Wave(String, String),
}

pub struct Overview {
    strips: HashMap<String, Option<Strip>>,
    waves: HashMap<String, Option<Arc<Vec<u8>>>>,
    jobs: Sender<Job>,
    done: Receiver<Loaded>,
}

/// IDs beginnen in jedem Projekt neu, deshalb mit Pfad.
fn key_of(m: &MediaAsset) -> String {
    format!("{}|{}", m.id, m.path.display())
}

fn decode_strip(raw: &[u8]) -> Option<(egui::ColorImage, Vec<f32>, u32, u32)> {
    let u =
        |i: usize| -> Option<u32> { Some(u32::from_le_bytes(raw.get(i..i + 4)?.try_into().ok()?)) };
    let n = u(0)?;
    let (w, h) = (u(4)?, u(8)?);
    let times_end = 12 + n as usize * 4;
    let times = raw
        .get(12..times_end)?
        .chunks_exact(4)
        .map(|c| f32::from_le_bytes(c.try_into().unwrap()))
        .collect();
    let img = image::load_from_memory(raw.get(times_end..)?)
        .ok()?
        .to_rgba8();
    let ci = egui::ColorImage::from_rgba_unmultiplied(
        [img.width() as usize, img.height() as usize],
        &img,
    );
    Some((ci, times, w, h))
}

impl Overview {
    pub fn new(host: Arc<Host>, ctx: egui::Context) -> Self {
        let (jobs, rx) = channel::<Job>();
        let (tx, done) = channel();
        std::thread::Builder::new()
            .name("overview".into())
            .spawn(move || {
                while let Ok(job) = rx.recv() {
                    let msg = match job {
                        Job::Strip(key, id) => Loaded::Strip(
                            key,
                            editor_host::overview::media_filmstrip(&host, &id)
                                .ok()
                                .and_then(|r| decode_strip(&r)),
                        ),
                        Job::Wave(key, id) => Loaded::Wave(
                            key,
                            editor_host::overview::media_waveform(&host, &id).ok(),
                        ),
                    };
                    if tx.send(msg).is_err() {
                        return;
                    }
                    ctx.request_repaint();
                }
            })
            .expect("Thread konnte nicht starten");
        Self {
            strips: HashMap::new(),
            waves: HashMap::new(),
            jobs,
            done,
        }
    }

    /// Fertig geladene Daten übernehmen (einmal pro Bild).
    pub fn poll(&mut self, ctx: &egui::Context) {
        while let Ok(l) = self.done.try_recv() {
            match l {
                Loaded::Strip(key, data) => {
                    let s = data.map(|(img, times, w, h)| Strip {
                        tex: ctx.load_texture(
                            format!("strip-{key}"),
                            img,
                            egui::TextureOptions::LINEAR,
                        ),
                        times,
                        w,
                        h,
                    });
                    self.strips.insert(key, s);
                }
                Loaded::Wave(key, data) => {
                    self.waves.insert(key, data.map(Arc::new));
                }
            }
        }
    }

    pub fn strip(&mut self, m: &MediaAsset) -> Option<&Strip> {
        if m.missing || m.info.video.is_none() {
            return None;
        }
        let key = key_of(m);
        if !self.strips.contains_key(&key) {
            self.strips.insert(key.clone(), None);
            let _ = self.jobs.send(Job::Strip(key.clone(), m.id.clone()));
        }
        self.strips.get(&key)?.as_ref()
    }

    pub fn wave(&mut self, m: &MediaAsset) -> Option<Arc<Vec<u8>>> {
        if m.missing || m.info.audio.is_none() {
            return None;
        }
        let key = key_of(m);
        if !self.waves.contains_key(&key) {
            self.waves.insert(key.clone(), None);
            let _ = self.jobs.send(Job::Wave(key.clone(), m.id.clone()));
        }
        self.waves.get(&key)?.clone()
    }
}

/// Index des Vorschaubilds, das zur Quellzeit `t` (s) gehört.
pub fn frame_index(times: &[f32], t: f64) -> usize {
    let t = t as f32;
    match times.binary_search_by(|x| x.partial_cmp(&t).unwrap_or(std::cmp::Ordering::Less)) {
        Ok(i) => i,
        Err(0) => 0,
        Err(i) => i - 1,
    }
}
