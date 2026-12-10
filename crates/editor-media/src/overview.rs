//! Übersichten für die Timeline: Filmstreifen (kleine Vorschaubilder) und Wellenform.
//! Beides wird einmal pro Medium berechnet und vom Aufrufer zwischengespeichert.

use crate::decode::{AudioDecoder, DecodeError, VideoDecoder};
use editor_core::time::Time;
use image::codecs::jpeg::JpegEncoder;
use std::path::Path;

/// Höchstzahl der Bilder im Filmstreifen.
pub const MAX_FRAMES: usize = 400;
/// Wellenform-Auflösung: Spitzenwerte pro Sekunde.
pub const PEAKS_PER_SECOND: u32 = 100;

pub struct Filmstrip {
    /// Quellzeit jedes Bildes in Sekunden
    pub times: Vec<f32>,
    pub width: u32,
    pub height: u32,
    /// Alle Bilder nebeneinander in einem JPEG (Breite = Anzahl × `width`)
    pub jpeg: Vec<u8>,
}

/// Filmstreifen aus Schlüsselbildern, etwa gleichmäßig über die Dauer verteilt.
pub fn filmstrip(path: &Path, duration: Time, height: u32) -> Result<Filmstrip, DecodeError> {
    let mut dec = VideoDecoder::open_with_threads(path, height * 4, height, crate::decode::PREVIEW_THREADS)?;
    dec.keyframes_only();
    let total = duration.as_seconds_f64().max(0.001);
    let interval = (total / MAX_FRAMES as f64).max(0.5);
    let mut frames = vec![];
    let mut next = 0.0f64;
    while let Some(f) = dec.next_frame()? {
        let t = f.pts.as_seconds_f64();
        if t + 1e-6 < next && !frames.is_empty() {
            continue;
        }
        next = t + interval;
        frames.push((t as f32, f));
        if frames.len() >= MAX_FRAMES {
            break;
        }
    }
    let Some((_, first)) = frames.first() else { return Err(DecodeError::NoStream("Video")) };
    let (w, h) = (first.width, first.height);
    let n = frames.len() as u32;
    // Zu einem Streifen zusammensetzen (RGB, JPEG kennt kein Alpha)
    let mut rgb = vec![0u8; (w * n * h * 3) as usize];
    for (i, (_, f)) in frames.iter().enumerate() {
        for y in 0..h.min(f.height) {
            for x in 0..w.min(f.width) {
                let s = ((y * f.width + x) * 4) as usize;
                let d = ((y * w * n + i as u32 * w + x) * 3) as usize;
                rgb[d..d + 3].copy_from_slice(&f.rgba[s..s + 3]);
            }
        }
    }
    let mut jpeg = Vec::new();
    JpegEncoder::new_with_quality(&mut jpeg, 70)
        .encode(&rgb, w * n, h, image::ExtendedColorType::Rgb8)
        .map_err(|e| DecodeError::Image(e.to_string()))?;
    Ok(Filmstrip { times: frames.iter().map(|(t, _)| *t).collect(), width: w, height: h, jpeg })
}

/// Wellenform: Spitzenwert (0–255) je 1/[`PEAKS_PER_SECOND`] s, beide Kanäle zusammen.
pub fn waveform(path: &Path) -> Result<Vec<u8>, DecodeError> {
    const RATE: u32 = 8_000;
    let per_bucket = (RATE / PEAKS_PER_SECOND) as usize * 2; // Stereo
    let mut dec = AudioDecoder::open(path, RATE)?;
    let (mut peaks, mut peak, mut n) = (Vec::new(), 0f32, 0usize);
    while let Some(chunk) = dec.next_chunk()? {
        for s in chunk.samples {
            peak = peak.max(s.abs());
            n += 1;
            if n == per_bucket {
                peaks.push((peak.min(1.0).sqrt() * 255.0) as u8); // Wurzel: leise Stellen sichtbar
                (peak, n) = (0.0, 0);
            }
        }
    }
    if n > 0 {
        peaks.push((peak.min(1.0).sqrt() * 255.0) as u8);
    }
    Ok(peaks)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::probe::probe;
    use crate::test_media;

    #[test]
    fn filmstrip_and_waveform() {
        let path = test_media("h264_1080p30_aac.mp4");
        let info = probe(&path).unwrap();
        let t = std::time::Instant::now();
        let fs = filmstrip(&path, info.duration, 54).unwrap();
        assert_eq!(fs.height, 54);
        assert_eq!(fs.width, 96);
        assert!(fs.times.len() >= 2, "{:?}", fs.times);
        assert!(fs.times.windows(2).all(|w| w[0] < w[1]));
        let img = image::load_from_memory(&fs.jpeg).unwrap();
        assert_eq!(img.width(), 96 * fs.times.len() as u32);
        let wave = waveform(&path).unwrap();
        let secs = info.duration.as_seconds_f64();
        assert!((wave.len() as f64 - secs * PEAKS_PER_SECOND as f64).abs() < 5.0, "{} für {secs} s", wave.len());
        assert!(wave.iter().any(|&p| p > 50), "Ton ist zu hören");
        eprintln!("Filmstreifen {} Bilder + Wellenform in {:?}", fs.times.len(), t.elapsed());

        let tone = waveform(&test_media("tone_48k_mono.wav")).unwrap();
        eprintln!("Ton-Spitzen: {:?}", &tone[50..55]);
        let (lo, hi) = (tone[50..150].iter().min().unwrap(), tone[50..150].iter().max().unwrap());
        assert!(*lo > 30 && hi - lo < 20, "gleichmäßiger Ton: {lo}..{hi}");
        assert!(filmstrip(&test_media("tone_48k_mono.wav"), Time::ZERO, 54).is_err());
    }
}
