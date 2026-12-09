//! Kompressor: macht laute Stellen leiser, damit der Ton gleichmäßiger klingt.
//! Parameter: threshold (dB), ratio, attack (ms), release (ms), makeup (dB). Kanäle gekoppelt.

use meldori_plugin_sdk::{AudioEffect, audio_effect, db_to_gain, gain_to_db};

struct Compressor {
    rate: f32,
    env_db: f32,
}

impl AudioEffect for Compressor {
    fn new(sample_rate: u32, _channels: usize) -> Self {
        Compressor { rate: sample_rate as f32, env_db: -120.0 }
    }

    fn process(&mut self, buf: &mut [f32], channels: usize, params: &[f32]) {
        let [threshold, ratio, attack, release, makeup] = [params[0], params[1].max(1.0), params[2], params[3], params[4]];
        let coef = |ms: f32| (-1.0 / (ms.max(0.1) * 0.001 * self.rate)).exp();
        let (att, rel) = (coef(attack), coef(release));
        let makeup = db_to_gain(makeup);
        for frame in buf.chunks_exact_mut(channels) {
            let peak = frame.iter().fold(0.0f32, |m, s| m.max(s.abs()));
            let level = gain_to_db(peak);
            let c = if level > self.env_db { att } else { rel };
            self.env_db = level + c * (self.env_db - level);
            let over = (self.env_db - threshold).max(0.0);
            let gain = db_to_gain(-(over - over / ratio)) * makeup;
            for s in frame {
                *s *= gain;
            }
        }
    }

    fn reset(&mut self) {
        self.env_db = -120.0;
    }
}

audio_effect!(Compressor);
