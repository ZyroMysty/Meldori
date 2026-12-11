//! Ton-Automatik: Lautheit einzelner Clips messen (für „Lautstärke angleichen“).

use crate::Host;
use editor_export::{SAMPLE_RATE, loudness};
use editor_media::decode::AudioDecoder;
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipLoudness {
    pub clip_id: String,
    /// LUFS des Ausschnitts (ohne Lautstärke-Regler); `None` = kein Ton / still
    pub lufs: Option<f64>,
}

/// (blockiert: misst jeden Clip)
pub fn clips_loudness(host: &Host, clip_ids: Vec<String>) -> Vec<ClipLoudness> {
    let project = host.editor.project();
    let jobs: Vec<_> = clip_ids
        .into_iter()
        .filter_map(|id| {
            let c = project.timeline.clip(&id)?.clone();
            let m = project.media(&c.media_id)?.clone();
            Some((id, c, m))
        })
        .collect();
    {
        jobs.into_iter()
            .map(|(clip_id, c, m)| {
                let lufs = (m.info.audio.is_some() && !m.missing && !c.hold)
                    .then(|| {
                        let mut dec = AudioDecoder::open(&m.path, SAMPLE_RATE).ok()?;
                        loudness::measure(&mut dec, c.source_in, c.source_out).ok()
                    })
                    .flatten()
                    .filter(|l| *l > loudness::SILENCE_LUFS);
                ClipLoudness { clip_id, lufs }
            })
            .collect()
    }
}

// ------------------------------------------------------------------ Stille entfernen

/// Einstellungen für „Stille entfernen“.
#[derive(Debug, Clone, Copy, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SilenceOptions {
    /// Leiser als das gilt als Stille (dBFS, Effektivwert je 20 ms)
    pub threshold_db: f64,
    /// Erst so lange Pausen werden entfernt (s)
    pub min_silence: f64,
    /// So viel Ton bleibt an jeder Pause stehen (s), damit Wörter nicht abgeschnitten werden
    pub padding: f64,
}

impl Default for SilenceOptions {
    fn default() -> Self {
        Self { threshold_db: -40.0, min_silence: 0.6, padding: 0.12 }
    }
}

/// Stille Stellen je Clip als Timeline-Bereiche (für [`Edit::CutRanges`](editor_core::project::Edit)).
/// Blockiert (dekodiert den Ton mit 8 kHz).
pub fn find_silence(host: &Host, clip_ids: &[String], o: SilenceOptions) -> Vec<(String, Vec<(editor_core::time::Time, editor_core::time::Time)>)> {
    use editor_core::time::{TICKS_PER_SECOND, Time};
    const RATE: u32 = 8_000;
    const WIN: usize = (RATE / 50) as usize; // 20 ms
    let project = host.editor.project();
    let mut out = vec![];
    for id in clip_ids {
        let Some(c) = project.timeline.clip(id).cloned() else { continue };
        let Some(m) = project.media(&c.media_id).cloned() else { continue };
        if m.info.audio.is_none() || m.missing || c.hold || c.generator.is_some() {
            continue;
        }
        let Ok(mut dec) = AudioDecoder::open(&m.path, RATE) else { continue };
        if dec.seek(c.source_in).is_err() {
            continue;
        }
        let total = ((c.source_out - c.source_in).0 as i128 * RATE as i128 / TICKS_PER_SECOND as i128) as usize;
        // Effektivwert je Fenster (Stereo gemischt)
        let (mut levels, mut acc, mut n, mut seen) = (vec![], 0f64, 0usize, 0usize);
        'outer: while let Ok(Some(chunk)) = dec.next_chunk() {
            for fr in chunk.samples.chunks(2) {
                let s = fr.iter().sum::<f32>() as f64 / fr.len() as f64;
                acc += s * s;
                n += 1;
                seen += 1;
                if n == WIN {
                    levels.push(20.0 * (acc / n as f64).sqrt().max(1e-9).log10());
                    (acc, n) = (0.0, 0);
                }
                if seen >= total {
                    break 'outer;
                }
            }
        }
        let win_s = WIN as f64 / RATE as f64;
        let mut ranges = vec![];
        let mut k = 0;
        while k < levels.len() {
            if levels[k] < o.threshold_db {
                let a = k;
                while k < levels.len() && levels[k] < o.threshold_db {
                    k += 1;
                }
                let (sa, sb) = (a as f64 * win_s, k as f64 * win_s);
                if sb - sa >= o.min_silence {
                    // Am Anfang/Ende des Clips keine Polsterung nach außen nötig
                    let pa = if a == 0 { 0.0 } else { o.padding };
                    let pb = if k >= levels.len() { 0.0 } else { o.padding };
                    let (sa, sb) = (sa + pa, sb - pb);
                    if sb > sa {
                        // Quellzeit → Timeline (Geschwindigkeit beachten)
                        let tl = |s: f64| c.timeline_time(c.source_in + Time::from_seconds_f64(s));
                        ranges.push((tl(sa), tl(sb)));
                    }
                }
            } else {
                k += 1;
            }
        }
        out.push((id.clone(), ranges));
    }
    out
}

/// Bearbeitung für „Stille entfernen“ (ein Rückgängig-Schritt) und die entfernten Sekunden.
pub fn silence_edit(host: &Host, clip_ids: &[String], o: SilenceOptions) -> (Option<editor_core::project::Edit>, f64) {
    use editor_core::project::Edit;
    use editor_core::time::Time;
    let found = find_silence(host, clip_ids, o);
    let removed: f64 = found.iter().flat_map(|(_, r)| r.iter()).map(|(a, b)| (*b - *a).as_seconds_f64()).sum();
    let project = host.editor.project();
    let start = |id: &str| project.timeline.clip(id).map_or(Time::ZERO, |c| c.start);
    // Hinten anfangen: Kürzungen verschieben spätere Clips, nicht frühere
    let mut found: Vec<_> = found.into_iter().filter(|(_, r)| !r.is_empty()).collect();
    found.sort_by_key(|(id, _)| std::cmp::Reverse(start(id)));
    let edits: Vec<Edit> = found.into_iter().map(|(clip_id, ranges)| Edit::CutRanges { clip_id, ranges }).collect();
    ((!edits.is_empty()).then_some(Edit::Batch { edits }), removed)
}

/// Stille aus den Clips herausschneiden. Ergebnis: entfernte Sekunden.
pub fn remove_silence(host: &Host, clip_ids: &[String], o: SilenceOptions) -> Result<f64, String> {
    match silence_edit(host, clip_ids, o) {
        (Some(e), removed) => host.edit(&e, None).map(|_| removed),
        (None, _) => Ok(0.0),
    }
}
