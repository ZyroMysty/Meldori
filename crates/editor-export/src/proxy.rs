//! Proxy-Dateien erzeugen: das Video verkleinert (höchstens 960×540) als H.264 neu kodieren.
//! Die Zeiten bleiben gleich, damit die Vorschau Bild für Bild dasselbe zeigt wie das Original.

use crate::{Container, ExportError, ExportReport, ExportSettings, Progress, Quality, VideoCodec, encode};
use editor_core::time::{FrameRate, Time};
use editor_media::decode::{AudioChunk, DecodeError, VideoDecoder};
use editor_media::source::AudioSource;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

/// Größte Kante des Proxys.
pub const MAX_SIZE: (u32, u32) = (960, 540);

struct Silence;

impl AudioSource for Silence {
    fn seek(&mut self, _: Time) -> Result<(), DecodeError> {
        Ok(())
    }
    fn next_chunk(&mut self) -> Result<Option<AudioChunk>, DecodeError> {
        Ok(Some(AudioChunk { pts: Time::ZERO, samples: vec![0.0; 8192] }))
    }
}

/// Proxy für `src` nach `dest` schreiben (erst unter einem Zwischennamen, dann umbenannt:
/// eine halbfertige Datei wird nie benutzt).
pub fn make_proxy(src: &Path, dest: &Path, rate: FrameRate, duration: Time, cancel: &AtomicBool, mut progress: impl FnMut(&Progress)) -> Result<ExportReport, ExportError> {
    let _ = editor_media::ffmpeg_info();
    if let Some(d) = dest.parent() {
        std::fs::create_dir_all(d).map_err(|e| ExportError::Render(e.to_string()))?;
    }
    let dec = VideoDecoder::open(src, MAX_SIZE.0, MAX_SIZE.1).map_err(|e| ExportError::Render(e.to_string()))?;
    let (w, h) = dec.output_size();
    let part = dest.with_extension("part.mp4");
    let s = ExportSettings {
        path: part.clone(),
        container: Container::Mp4,
        video_codec: VideoCodec::H264,
        width: w & !1,
        height: h & !1,
        quality: Quality::Medium,
        hardware: true,
        range: None,
        encoder_override: None,
        loudness_target: None,
        alpha: false,
    };
    let result = encode(Some(Box::new(dec)), Box::new(Silence), rate, &s, Time::ZERO, duration, cancel, &mut progress, Instant::now());
    match result {
        Ok(r) => {
            std::fs::rename(&part, dest).map_err(|e| ExportError::Render(e.to_string()))?;
            Ok(r)
        }
        Err(e) => {
            let _ = std::fs::remove_file(&part);
            Err(e)
        }
    }
}
