//! Echo: Verzögerung mit Rückkopplung. Parameter: time (ms), feedback, mix.

use meldori_plugin_sdk::{AudioEffect, audio_effect};

struct Echo {
    buf: Vec<f32>,
    pos: usize,
    rate: f32,
}

impl AudioEffect for Echo {
    fn new(sample_rate: u32, channels: usize) -> Self {
        // bis 2 s Verzögerung
        Echo { buf: vec![0.0; sample_rate as usize * 2 * channels + channels], pos: 0, rate: sample_rate as f32 }
    }

    fn process(&mut self, buf: &mut [f32], channels: usize, params: &[f32]) {
        let (time_ms, feedback, mix) = (params[0], params[1].min(0.95), params[2]);
        let frames = self.buf.len() / channels;
        let delay = ((time_ms / 1000.0 * self.rate) as usize).clamp(1, frames - 1);
        for frame in buf.chunks_exact_mut(channels) {
            let read = (self.pos + frames - delay) % frames;
            for (c, s) in frame.iter_mut().enumerate() {
                let delayed = self.buf[read * channels + c];
                self.buf[self.pos * channels + c] = *s + delayed * feedback;
                *s += delayed * mix;
            }
            self.pos = (self.pos + 1) % frames;
        }
    }

    fn reset(&mut self) {
        self.buf.fill(0.0);
    }
}

audio_effect!(Echo);
