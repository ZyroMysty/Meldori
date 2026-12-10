//! Ton-Automatik: Lautheit einzelner Clips messen (für „Lautstärke angleichen“).

use crate::editor::Editor;
use editor_export::{SAMPLE_RATE, loudness};
use editor_media::decode::AudioDecoder;
use serde::Serialize;
use tauri::State;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipLoudness {
    clip_id: String,
    /// LUFS des Ausschnitts (ohne Lautstärke-Regler); `None` = kein Ton / still
    lufs: Option<f64>,
}

#[tauri::command]
pub async fn clips_loudness(clip_ids: Vec<String>, editor: State<'_, Editor>) -> Result<Vec<ClipLoudness>, String> {
    let project = editor.project();
    let jobs: Vec<_> = clip_ids
        .into_iter()
        .filter_map(|id| {
            let c = project.timeline.clip(&id)?.clone();
            let m = project.media(&c.media_id)?.clone();
            Some((id, c, m))
        })
        .collect();
    tauri::async_runtime::spawn_blocking(move || {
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
    })
    .await
    .map_err(|e| e.to_string())
}
