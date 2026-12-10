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
