//! Automatische Untertitel: Ton der Timeline (oder ausgewählter Clips) an die lokale
//! Spracherkennung geben; Modelle kommen als Plugins (`kind: model`) aus dem Katalog.

use crate::Host;
use editor_core::project::{Project, SubtitleLine, to_srt};
use editor_core::time::Time;
use editor_media::source::AudioSource;
use editor_media::timeline::TimelineAudio;
use editor_plugin_api::PluginKind;
use serde::Serialize;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};

#[derive(Default)]
pub struct Subtitles {
    cancel: Mutex<Option<Arc<AtomicBool>>>,
    /// laufende Modell-Downloads (Plugin-ID → Abbruch)
    downloads: Mutex<std::collections::HashMap<String, Arc<AtomicBool>>>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Done {
    lines: Vec<SubtitleLine>,
    language: String,
    error: Option<String>,
}

/// Ton als 16 kHz mono: ganze Timeline oder nur die angegebenen Clips (andere stumm).
fn audio_for(
    project: &Project,
    plugins: editor_media::timeline::SharedPlugins,
    clip_ids: &[String],
) -> Result<(Vec<f32>, Time), String> {
    let mut p = project.clone();
    for t in &mut p.timeline.tracks {
        t.clips
            .retain(|c| c.generator.is_none() && (clip_ids.is_empty() || clip_ids.contains(&c.id)));
    }
    let clips: Vec<_> = p.timeline.tracks.iter().flat_map(|t| &t.clips).collect();
    let from = clips
        .iter()
        .map(|c| c.start)
        .min()
        .ok_or("Kein Clip mit Ton")?;
    let to = clips.iter().map(|c| c.end()).max().unwrap();
    let mut src = TimelineAudio::new(
        Arc::new(RwLock::new(Arc::new(p))),
        plugins,
        editor_speech::SAMPLE_RATE,
    );
    src.seek(from).map_err(|e| e.to_string())?;
    let frames = ((to - from).as_seconds_f64() * editor_speech::SAMPLE_RATE as f64) as usize;
    let mut mono = Vec::with_capacity(frames);
    while mono.len() < frames {
        let Some(c) = src.next_chunk().map_err(|e| e.to_string())? else {
            break;
        };
        mono.extend(c.samples.chunks_exact(2).map(|s| (s[0] + s[1]) * 0.5));
    }
    mono.truncate(frames);
    Ok((mono, from))
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ModelProgress {
    id: String,
    done: u64,
    total: u64,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ModelDone {
    id: String,
    error: Option<String>,
}

impl Host {
    /// Untertitel erstellen (Hintergrund). Ereignisse: `subtitles-progress` (0–100), `subtitles-done`.
    pub fn subtitles_start(
        self: &Arc<Self>,
        model_id: &str,
        language: Option<String>,
        clip_ids: Vec<String>,
    ) -> Result<(), String> {
        let model = {
            let r = self.plugins.registry.read().unwrap();
            let p = r
                .get(model_id)
                .filter(|p| p.manifest.kind == PluginKind::Model)
                .ok_or("Modell nicht installiert")?;
            if !p.model_ready() {
                return Err("Modell ist noch nicht heruntergeladen".into());
            }
            p.model_path().unwrap()
        };
        let project = self.editor.project();
        let registry = self.plugins.registry.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        *self.subtitles.cancel.lock().unwrap() = Some(cancel.clone());
        let app = self.clone();
        std::thread::spawn(move || {
            let run = || -> Result<Done, String> {
                let (audio, from) = audio_for(&project, registry, &clip_ids)?;
                let a = app.clone();
                let t = editor_speech::transcribe(
                    &model,
                    &audio,
                    language.as_deref().filter(|l| *l != "auto"),
                    cancel,
                    move |p| {
                        a.emit("subtitles-progress", p);
                    },
                )
                .map_err(|e| e.to_string())?;
                let lines = t
                    .segments
                    .iter()
                    .map(|s| SubtitleLine {
                        start: from + Time::from_seconds_f64(s.start),
                        end: from + Time::from_seconds_f64(s.end.max(s.start + 0.3)),
                        text: editor_speech::wrap_lines(&s.text, 42),
                    })
                    .collect();
                Ok(Done {
                    lines,
                    language: t.language,
                    error: None,
                })
            };
            let done = run().unwrap_or_else(|e| Done {
                lines: vec![],
                language: String::new(),
                error: Some(e),
            });
            app.emit("subtitles-done", done);
        });
        Ok(())
    }

    pub fn subtitles_cancel(&self) {
        if let Some(c) = self.subtitles.cancel.lock().unwrap().as_ref() {
            c.store(true, Ordering::Relaxed);
        }
    }

    /// Untertitel einer Spur als SRT-Datei speichern.
    pub fn subtitles_srt(&self, track_id: &str, path: PathBuf) -> Result<(), String> {
        let p = self.editor.project();
        let track = p
            .timeline
            .tracks
            .iter()
            .find(|t| t.id == track_id)
            .ok_or("Unbekannte Spur")?;
        std::fs::write(path, to_srt(track)).map_err(|e| e.to_string())
    }

    /// Modelldatei eines installierten Modell-Plugins herunterladen (falls noch nicht da).
    pub fn model_download(self: &Arc<Self>, id: &str) -> Result<(), String> {
        let (spec, dest) = {
            let r = self.plugins.registry.read().unwrap();
            let p = r
                .get(id)
                .filter(|p| p.manifest.kind == PluginKind::Model)
                .ok_or("Kein Modell-Plugin")?;
            if p.model_ready() {
                return Ok(());
            }
            (p.manifest.model.clone().unwrap(), p.model_path().unwrap())
        };
        let subs = &self.subtitles;
        let cancel = Arc::new(AtomicBool::new(false));
        if subs
            .downloads
            .lock()
            .unwrap()
            .insert(id.to_string(), cancel.clone())
            .is_some()
        {
            return Ok(()); // läuft schon
        }
        let (app, id) = (self.clone(), id.to_string());
        std::thread::spawn(move || {
            let mut last = 0u64;
            let r = editor_catalog::model::download(&spec, &dest, &cancel, |done, total| {
                // höchstens alle ~1 MB melden
                if done - last >= 1 << 20 || done == total {
                    last = done;
                    app.emit(
                        "model-progress",
                        ModelProgress {
                            id: id.clone(),
                            done,
                            total,
                        },
                    );
                }
            });
            app.subtitles.downloads.lock().unwrap().remove(&id);
            app.plugins.reload();
            app.plugins_changed();
            app.emit(
                "model-done",
                ModelDone {
                    id,
                    error: r.err().map(|e| e.to_string()),
                },
            );
        });
        Ok(())
    }

    pub fn model_cancel(&self, id: &str) {
        if let Some(c) = self.subtitles.downloads.lock().unwrap().get(id) {
            c.store(true, Ordering::Relaxed);
        }
    }
}

impl Host {
    /// Untertitel erkennen und als Spur anlegen (blockiert; für MCP und fensterlosen Betrieb).
    /// Ohne `model_id` wird das erste heruntergeladene Modell genommen. Rückgabe: Anzahl, Sprache.
    pub fn subtitles_blocking(&self, model_id: Option<&str>, language: Option<String>, clip_ids: Vec<String>, style: editor_core::project::TextSpec) -> Result<(usize, String), String> {
        let model = {
            let r = self.plugins.registry.read().unwrap();
            let p = r
                .list()
                .filter(|p| p.manifest.kind == PluginKind::Model && p.model_ready())
                .find(|p| model_id.is_none_or(|id| p.id() == id))
                .ok_or("Kein heruntergeladenes Untertitel-Modell (im Katalog installieren)")?;
            p.model_path().unwrap()
        };
        let project = self.editor.project();
        let (audio, from) = audio_for(&project, self.plugins.registry.clone(), &clip_ids)?;
        let t = editor_speech::transcribe(&model, &audio, language.as_deref().filter(|l| *l != "auto"), Arc::new(AtomicBool::new(false)), |_| {}).map_err(|e| e.to_string())?;
        let lines: Vec<SubtitleLine> = t
            .segments
            .iter()
            .map(|s| SubtitleLine { start: from + Time::from_seconds_f64(s.start), end: from + Time::from_seconds_f64(s.end.max(s.start + 0.3)), text: editor_speech::wrap_lines(&s.text, 42) })
            .collect();
        if lines.is_empty() {
            return Err("Keine Sprache gefunden".into());
        }
        let n = lines.len();
        let y = (project.settings.height as f64 * 0.37).round();
        self.edit(&editor_core::project::Edit::AddSubtitles { lines, style, y }, None)?;
        Ok((n, t.language))
    }
}
