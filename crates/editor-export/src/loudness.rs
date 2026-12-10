//! Lautheit nach EBU R128 messen und angleichen (z. B. −14 LUFS für YouTube/TikTok).

use crate::SAMPLE_RATE;
use editor_core::time::{TICKS_PER_SECOND, Time};
use editor_media::decode::{AudioChunk, DecodeError};
use editor_media::source::AudioSource;
use ebur128::{EbuR128, Mode};

/// Unterhalb davon gilt der Ton als still (nichts angleichen).
pub const SILENCE_LUFS: f64 = -70.0;
/// Begrenzer: höchster Ausgangspegel (−1 dBFS)
const CEILING: f32 = 0.891;

/// Integrierte Lautheit (LUFS) eines Stereo-Signals mit [`SAMPLE_RATE`] von `from` bis `to`.
pub fn measure(src: &mut dyn AudioSource, from: Time, to: Time) -> Result<f64, DecodeError> {
    let mut meter = EbuR128::new(2, SAMPLE_RATE, Mode::I).map_err(|e| DecodeError::Image(format!("{e:?}")))?;
    src.seek(from)?;
    let mut left = ((to - from).0 as i128 * SAMPLE_RATE as i128 / TICKS_PER_SECOND as i128) as usize * 2;
    while left > 0 {
        let Some(chunk) = src.next_chunk()? else { break };
        let n = chunk.samples.len().min(left);
        let _ = meter.add_frames_f32(&chunk.samples[..n - n % 2]);
        left -= n;
    }
    Ok(meter.loudness_global().unwrap_or(f64::NEG_INFINITY).max(-200.0))
}

/// Verstärkung in dB, um von `measured` auf `target` zu kommen (begrenzt auf ±30 dB).
pub fn gain_db(measured: f64, target: f64) -> f64 {
    if measured < SILENCE_LUFS { 0.0 } else { (target - measured).clamp(-30.0, 30.0) }
}

/// Tonquelle mit fester Verstärkung und Begrenzer gegen Übersteuern.
pub struct Normalized {
    inner: Box<dyn AudioSource>,
    gain: f32,
    /// aktuelle Absenkung des Begrenzers (1 = keine)
    env: f32,
}

impl Normalized {
    pub fn new(inner: Box<dyn AudioSource>, gain_db: f64) -> Self {
        Self { inner, gain: 10f64.powf(gain_db / 20.0) as f32, env: 1.0 }
    }
}

impl AudioSource for Normalized {
    fn seek(&mut self, t: Time) -> Result<(), DecodeError> {
        self.env = 1.0;
        self.inner.seek(t)
    }

    fn next_chunk(&mut self) -> Result<Option<AudioChunk>, DecodeError> {
        let Some(mut c) = self.inner.next_chunk()? else { return Ok(None) };
        // Rückkehr des Begrenzers in ca. 80 ms
        let release = 1.0 - (-1.0 / (0.08 * SAMPLE_RATE as f32)).exp();
        for frame in c.samples.chunks_exact_mut(2) {
            let peak = frame[0].abs().max(frame[1].abs()) * self.gain;
            let needed = if peak > CEILING { CEILING / peak } else { 1.0 };
            // Sofort absenken, langsam zurück
            self.env = if needed < self.env { needed } else { self.env + (needed.min(1.0) - self.env) * release };
            for s in frame.iter_mut() {
                *s *= self.gain * self.env;
            }
        }
        Ok(Some(c))
    }
}
