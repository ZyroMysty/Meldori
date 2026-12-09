//! Audio-Effekt für Meldori. Bauen: meldori-plugin build
//! Parameter kommen in der Reihenfolge aus plugin/manifest.json: params[0] = gain (dB), params[1] = pan.

use meldori_plugin_sdk::{AudioEffect, audio_effect, db_to_gain};

struct MyEffect {
    /// Geglättete Verstärkung, damit Reglerbewegungen nicht knacksen
    gain: f32,
}

impl AudioEffect for MyEffect {
    fn new(_sample_rate: u32, _channels: usize) -> Self {
        MyEffect { gain: 1.0 }
    }

    fn process(&mut self, buf: &mut [f32], channels: usize, params: &[f32]) {
        let target = db_to_gain(params[0]);
        let pan = params[1];
        for frame in buf.chunks_exact_mut(channels) {
            self.gain += (target - self.gain) * 0.001;
            for (c, s) in frame.iter_mut().enumerate() {
                let side = if channels == 2 { if c == 0 { 1.0 - pan.max(0.0) } else { 1.0 + pan.min(0.0) } } else { 1.0 };
                *s *= self.gain * side;
            }
        }
    }

    fn reset(&mut self) {}
}

audio_effect!(MyEffect);
