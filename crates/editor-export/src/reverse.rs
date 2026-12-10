//! Rückwärts abspielen: erzeugt eine umgedrehte Kopie eines Ausschnitts (Bild und Ton).
//!
//! Videos lassen sich nur vorwärts effizient lesen. Deshalb wird der Ausschnitt in kurzen
//! Abschnitten von hinten nach vorn dekodiert und in umgekehrter Reihenfolge neu kodiert –
//! mit denselben Encodern wie der Export (Grafikkarte zuerst). Die Kopie ist danach ein ganz
//! normales Medium, das vorwärts abgespielt wird.

use crate::{Container, ExportError, ExportReport, ExportSettings, Progress, Quality, SAMPLE_RATE, VideoCodec, encode};
use editor_core::time::{FrameRate, TICKS_PER_SECOND, Time};
use editor_media::decode::{AudioChunk, AudioDecoder, DecodeError, VideoDecoder, VideoFrame};
use editor_media::source::{AudioSource, VideoSource};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::Instant;

/// Länge eines rückwärts gelesenen Abschnitts.
const CHUNK: Time = Time(TICKS_PER_SECOND / 2);
/// Größte Länge, die umgedreht wird (Ton liegt dabei ganz im Speicher).
pub const MAX_LENGTH: Time = Time(TICKS_PER_SECOND * 300);

pub struct ReverseJob {
    pub src: PathBuf,
    pub from: Time,
    pub to: Time,
    pub dest: PathBuf,
    pub rate: FrameRate,
    /// Ausgabegröße; `None` = nur Ton
    pub video_size: Option<(u32, u32)>,
    pub has_audio: bool,
}

struct ReversedVideo {
    dec: VideoDecoder,
    from: Time,
    to: Time,
    rate: FrameRate,
    /// Ausgabegröße (gerade Zahlen, wie der Encoder sie braucht)
    size: (u32, u32),
    /// Bilder des aktuellen Abschnitts, aufsteigend; deckt [`start`, `end`) der Quelle ab
    chunk: Vec<VideoFrame>,
    start: Time,
    index: i64,
}

impl ReversedVideo {
    fn frame(&mut self, index: i64) -> Result<Option<VideoFrame>, DecodeError> {
        let dur = self.rate.frame_duration().unwrap_or(Time(TICKS_PER_SECOND / 30));
        let out_t = Time(dur.0 * index);
        // Quellzeit, die in diesem Ausgabebild zu sehen ist (Mitte des Bildes, rückwärts)
        let src_t = self.to - out_t - Time(dur.0 / 2);
        if src_t < self.from - Time(dur.0 / 2) || out_t >= self.to - self.from {
            return Ok(None);
        }
        let src_t = src_t.max(self.from);
        while self.chunk.is_empty() || src_t < self.start {
            let end = if self.chunk.is_empty() { self.to } else { self.start };
            let start = (end - CHUNK).max(self.from);
            let mut frames = vec![];
            if let Some(f) = self.dec.seek(start)? {
                frames.push(f);
            }
            while let Some(f) = self.dec.next_frame()? {
                if f.pts >= end {
                    break;
                }
                frames.push(f);
            }
            if frames.is_empty() {
                return Ok(None);
            }
            self.chunk = frames;
            self.start = start;
            if start <= self.from {
                break;
            }
        }
        let f = self.chunk.iter().rev().find(|f| f.pts <= src_t).or(self.chunk.first()).unwrap();
        let (w, h) = self.size;
        // Auf gerade Größe zuschneiden (ungerade Quellgrößen)
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h.min(f.height) {
            let s = (y * f.width * 4) as usize;
            rgba.extend_from_slice(&f.rgba[s..s + (w.min(f.width) * 4) as usize]);
        }
        Ok(Some(VideoFrame { pts: out_t, width: w, height: h, rgba }))
    }
}

impl VideoSource for ReversedVideo {
    fn seek(&mut self, t: Time) -> Result<Option<VideoFrame>, DecodeError> {
        self.index = self.rate.time_to_frame(t);
        self.frame(self.index)
    }
    fn next_frame(&mut self) -> Result<Option<VideoFrame>, DecodeError> {
        self.index += 1;
        self.frame(self.index)
    }
}

/// Ton rückwärts (liegt ganz im Speicher, Stereo, [`SAMPLE_RATE`]).
struct ReversedAudio {
    samples: Vec<f32>,
    pos: usize,
}

impl ReversedAudio {
    fn load(src: &Path, from: Time, to: Time) -> Result<Self, DecodeError> {
        let frames = ((to - from).0 as i128 * SAMPLE_RATE as i128 / TICKS_PER_SECOND as i128) as usize;
        let mut dec = AudioDecoder::open(src, SAMPLE_RATE)?;
        dec.seek(from)?;
        let mut samples = Vec::with_capacity(frames * 2);
        while samples.len() < frames * 2 {
            match dec.next_chunk()? {
                Some(c) => samples.extend(c.samples),
                None => break,
            }
        }
        samples.resize(frames * 2, 0.0);
        // Stereo-Paare umdrehen (nicht die einzelnen Werte, sonst tauschen links und rechts)
        let reversed: Vec<f32> = samples.chunks_exact(2).rev().flatten().copied().collect();
        Ok(Self { samples: reversed, pos: 0 })
    }
}

impl AudioSource for ReversedAudio {
    fn seek(&mut self, t: Time) -> Result<(), DecodeError> {
        self.pos = ((t.0 as i128 * SAMPLE_RATE as i128 / TICKS_PER_SECOND as i128) as usize * 2).min(self.samples.len());
        Ok(())
    }
    fn next_chunk(&mut self) -> Result<Option<AudioChunk>, DecodeError> {
        if self.pos >= self.samples.len() {
            return Ok(None);
        }
        let end = (self.pos + 8192).min(self.samples.len());
        let pts = Time((self.pos / 2) as i64 * TICKS_PER_SECOND / SAMPLE_RATE as i64);
        let chunk = AudioChunk { pts, samples: self.samples[self.pos..end].to_vec() };
        self.pos = end;
        Ok(Some(chunk))
    }
}

/// Stille, falls das Medium keinen Ton hat.
struct Silence;

impl AudioSource for Silence {
    fn seek(&mut self, _: Time) -> Result<(), DecodeError> {
        Ok(())
    }
    fn next_chunk(&mut self) -> Result<Option<AudioChunk>, DecodeError> {
        Ok(Some(AudioChunk { pts: Time::ZERO, samples: vec![0.0; 8192] }))
    }
}

/// Erzeugt die umgedrehte Kopie. Fortschritt wie beim Export.
pub fn reverse_proxy(job: &ReverseJob, cancel: &AtomicBool, mut progress: impl FnMut(&Progress)) -> Result<ExportReport, ExportError> {
    let len = job.to - job.from;
    if len <= Time::ZERO {
        return Err(ExportError::Empty);
    }
    if len > MAX_LENGTH {
        return Err(ExportError::Render("Ausschnitt ist zu lang zum Umdrehen (höchstens 5 Minuten)".into()));
    }
    let _ = editor_media::ffmpeg_info();
    let started = Instant::now();
    let audio: Box<dyn AudioSource> = if job.has_audio {
        Box::new(ReversedAudio::load(&job.src, job.from, job.to).map_err(|e| ExportError::Render(e.to_string()))?)
    } else {
        Box::new(Silence)
    };
    let (container, video, width, height) = match job.video_size {
        Some((w, h)) => {
            let dec = VideoDecoder::open(&job.src, w, h).map_err(|e| ExportError::Render(e.to_string()))?;
            let (w, h) = dec.output_size();
            let size = (w & !1, h & !1);
            let v = ReversedVideo { dec, from: job.from, to: job.to, rate: job.rate, size, chunk: vec![], start: job.to, index: 0 };
            (Container::Mov, Some(Box::new(v) as Box<dyn VideoSource>), size.0, size.1)
        }
        None => (Container::Wav, None, 0, 0),
    };
    let s = ExportSettings {
        path: job.dest.clone(),
        container,
        video_codec: VideoCodec::H264,
        width,
        height,
        quality: Quality::High,
        hardware: true,
        range: None,
        encoder_override: None,
        loudness_target: None,
    };
    let result = encode(video, audio, job.rate, &s, Time::ZERO, len, cancel, &mut progress, started);
    if result.is_err() {
        let _ = std::fs::remove_file(&job.dest);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use editor_media::probe::probe;

    fn media(name: &str) -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../test-media").join(name)
    }

    fn mean_diff(a: &VideoFrame, b: &VideoFrame) -> f64 {
        a.rgba.iter().zip(&b.rgba).map(|(x, y)| (*x as f64 - *y as f64).abs()).sum::<f64>() / a.rgba.len() as f64
    }

    #[test]
    fn reversed_copy_plays_backwards() {
        // Testclip wird gleichmäßig heller und lauter → rückwärts: erst hell/laut, dann dunkel/leise
        let src = media("ramp_5s.mp4");
        let info = probe(&src).unwrap();
        let dest = std::env::temp_dir().join(format!("meldori-rev-{}.mov", std::process::id()));
        let (from, to) = (Time::from_seconds_f64(1.0), Time::from_seconds_f64(4.0));
        let job = ReverseJob { src, from, to, dest: dest.clone(), rate: info.video.as_ref().unwrap().frame_rate, video_size: Some((320, 180)), has_audio: true };
        let t = Instant::now();
        let rep = reverse_proxy(&job, &AtomicBool::new(false), |_| {}).unwrap();
        eprintln!("3 s umgedreht in {:?} mit {:?}", t.elapsed(), rep.video_encoder);
        let out = probe(&dest).unwrap();
        assert!((out.duration.as_seconds_f64() - 3.0).abs() < 0.1, "{:?}", out.duration);
        let luma = |f: &VideoFrame| f.rgba.chunks_exact(4).map(|p| p[1] as f64).sum::<f64>() / (f.rgba.len() / 4) as f64;
        let mut rev = VideoDecoder::open(&dest, 320, 180).unwrap();
        let a = luma(&rev.seek(Time::from_seconds_f64(0.1)).unwrap().unwrap());
        let b = luma(&rev.seek(Time::from_seconds_f64(2.9)).unwrap().unwrap());
        eprintln!("Helligkeit Anfang {a:.0}, Ende {b:.0}");
        // Quelle bei 3,9 s ≈ 195, bei 1,1 s ≈ 55
        assert!(a > 170.0 && b < 80.0, "Anfang {a:.0}, Ende {b:.0}");
        let mut dec = AudioDecoder::open(&dest, SAMPLE_RATE).unwrap();
        let mut s = vec![];
        while let Some(c) = dec.next_chunk().unwrap() {
            s.extend(c.samples);
        }
        let rms = |x: &[f32]| (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt();
        let n = s.len();
        let (loud, quiet) = (rms(&s[..n / 6]), rms(&s[n * 5 / 6..]));
        assert!(loud > quiet * 2.0, "Ton rückwärts: Anfang {loud}, Ende {quiet}");
        let _ = std::fs::remove_file(&dest);
    }
}
