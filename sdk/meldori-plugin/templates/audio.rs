//! Audio-Effekt für Meldori. Bauen: meldori-plugin build
//! Parameter kommen in der Reihenfolge aus plugin/manifest.json: params[0] = gain (dB), params[1] = pan.

use meldori_plugin_sdk::{AudioEffect, audio_effect, db_to_gain};

struct MyEffect {
    /// Geglättete Verstärkung, damit Reglerbewegungen nicht knacksen (None = noch kein Wert)
    gain: Option<f32>,
}

impl AudioEffect for MyEffect {
    fn new(_sample_rate: u32, _channels: usize) -> Self {
        MyEffect { gain: None }
    }

    fn process(&mut self, buf: &mut [f32], channels: usize, params: &[f32]) {
        let target = db_to_gain(params[0]);
        let pan = params[1];
        let mut gain = self.gain.unwrap_or(target);
        for frame in buf.chunks_exact_mut(channels) {
            gain += (target - gain) * 0.001;
            for (c, s) in frame.iter_mut().enumerate() {
                let side = if channels == 2 { if c == 0 { 1.0 - pan.max(0.0) } else { 1.0 + pan.min(0.0) } } else { 1.0 };
                *s *= gain * side;
            }
        }
        self.gain = Some(gain);
    }

    fn reset(&mut self) {
        self.gain = None;
    }
}

audio_effect!(MyEffect);
