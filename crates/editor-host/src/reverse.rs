//! „Rückwärts“: umgedrehte Kopie im Hintergrund erzeugen und als Quelle des Clips einsetzen.
//! Zurückschalten stellt die ursprüngliche Quelle (mit dem passenden Ausschnitt) wieder her.

use crate::Host;
use editor_core::project::{Edit, ReverseOrigin};
use editor_core::time::Time;
use editor_export::reverse::{ReverseJob, reverse_proxy};
use serde::Serialize;
use std::hash::{Hash, Hasher};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ReverseProgress {
    clip_id: String,
    done: u64,
    total: u64,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ReverseFinished {
    clip_id: String,
    error: Option<String>,
}

/// Rückwärts an- oder ausschalten. Beim Anschalten läuft die Umkodierung im Hintergrund
/// (Ereignisse `reverse-progress`, `reverse-done`).
pub fn clip_reverse(host: &Arc<Host>, clip_id: String) -> Result<(), String> {
    let editor = &host.editor;
    let project = editor.project();
    let clip = project
        .timeline
        .clip(&clip_id)
        .cloned()
        .ok_or("Unbekannter Clip")?;
    if clip.hold || clip.generator.is_some() {
        return Err("Dieser Clip lässt sich nicht umdrehen".into());
    }
    // Ausschalten: Ausschnitt der umgedrehten Kopie auf das Original zurückrechnen
    if let Some(o) = &clip.reversed_from {
        let src_in = o.source_out - clip.source_out;
        let src_out = o.source_out - clip.source_in;
        let e = Edit::ReplaceSource {
            clip_id,
            media_id: o.media_id.clone(),
            source_in: src_in.max(o.source_in),
            source_out: src_out,
            reversed_from: None,
        };
        editor
            .doc
            .lock()
            .unwrap()
            .edit(&e)
            .map_err(|e| e.to_string())?;
        host.refresh_preview();
        return Ok(());
    }
    let media = project
        .media(&clip.media_id)
        .cloned()
        .ok_or("Unbekanntes Medium")?;
    if media.missing {
        return Err("Datei fehlt".into());
    }
    let cache = host.paths.cache.join("reversed");
    std::fs::create_dir_all(&cache).map_err(|e| e.to_string())?;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (
        &media.path,
        std::fs::metadata(&media.path)
            .ok()
            .and_then(|m| m.modified().ok()),
        clip.source_in,
        clip.source_out,
    )
        .hash(&mut h);
    let ext = if media.info.video.is_some() {
        "mov"
    } else {
        "wav"
    };
    let dest = cache.join(format!("{:016x}.{ext}", h.finish()));
    let job = ReverseJob {
        src: media.path.clone(),
        from: clip.source_in,
        to: clip.source_out,
        dest: dest.clone(),
        rate: media
            .info
            .video
            .as_ref()
            .map(|v| v.frame_rate)
            .unwrap_or(editor_core::time::FrameRate::new(30, 1)),
        video_size: media.info.video.as_ref().map(|_| (1920, 1080)),
        has_audio: media.info.audio.is_some(),
    };
    let origin = ReverseOrigin {
        media_id: media.id.clone(),
        source_in: clip.source_in,
        source_out: clip.source_out,
    };
    let host = host.clone();
    std::thread::spawn(move || {
        let finish = |error: Option<String>| {
            host.emit(
                "reverse-done",
                ReverseFinished {
                    clip_id: clip_id.clone(),
                    error,
                },
            );
        };
        let ready = dest.exists() || {
            let r = reverse_proxy(&job, &AtomicBool::new(false), |p| {
                host.emit(
                    "reverse-progress",
                    ReverseProgress {
                        clip_id: clip_id.clone(),
                        done: p.done,
                        total: p.total,
                    },
                );
            });
            match r {
                Ok(_) => true,
                Err(e) => {
                    finish(Some(e.to_string()));
                    false
                }
            }
        };
        if !ready {
            return;
        }
        let info = match editor_media::probe::probe(&dest) {
            Ok(i) => i,
            Err(e) => return finish(Some(e.to_string())),
        };
        let editor = &host.editor;
        let result = {
            let mut doc = editor.doc.lock().unwrap();
            let len = info.duration;
            let id = {
                let m = doc.project.add_media(dest.clone(), info);
                m.id.clone()
            };
            if let Some(m) = doc.project.media.iter_mut().find(|m| m.id == id) {
                m.generated = true;
                m.name = format!("⏪ {}", media.name);
            }
            // Gleicher Ausschnitt, nur umgedreht: Kopie beginnt bei 0
            let e = Edit::ReplaceSource {
                clip_id: clip_id.clone(),
                media_id: id,
                source_in: Time::ZERO,
                source_out: len.min(origin.source_out - origin.source_in),
                reversed_from: Some(origin),
            };
            doc.edit(&e).map_err(|e| e.to_string())
        };
        if result.is_ok() {
            host.rebuild_preview();
        }
        finish(result.err());
    });
    Ok(())
}
