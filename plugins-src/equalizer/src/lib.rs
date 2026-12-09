//! 3-Band-Equalizer mit Biquad-Filtern (Formeln nach R. Bristow-Johnson, „Audio EQ Cookbook“).
//! Parameter: low (dB, Kuhschwanz 120 Hz), mid (dB, Glocke), mid_freq (Hz), high (dB, Kuhschwanz 8 kHz).

use meldori_plugin_sdk::{AudioEffect, audio_effect, db_to_gain};
use std::f32::consts::PI;

#[derive(Clone, Copy, Default)]
struct Biquad {
    b: [f32; 3],
    a: [f32; 2],
}

#[derive(Clone, Copy, Default)]
struct State {
    x: [f32; 2],
    y: [f32; 2],
}

#[derive(Clone, Copy)]
enum Shape {
    LowShelf,
    Peak,
    HighShelf,
}

impl Biquad {
    fn new(shape: Shape, rate: f32, freq: f32, db: f32, q: f32) -> Self {
        let a = db_to_gain(db / 2.0);
        let w = 2.0 * PI * freq.min(rate * 0.45) / rate;
        let (sin, cos) = w.sin_cos();
        let alpha = sin / (2.0 * q);
        let sq = 2.0 * a.sqrt() * alpha;
        let (b0, b1, b2, a0, a1, a2) = match shape {
            Shape::Peak => (1.0 + alpha * a, -2.0 * cos, 1.0 - alpha * a, 1.0 + alpha / a, -2.0 * cos, 1.0 - alpha / a),
            Shape::LowShelf => (
                a * ((a + 1.0) - (a - 1.0) * cos + sq),
                2.0 * a * ((a - 1.0) - (a + 1.0) * cos),
                a * ((a + 1.0) - (a - 1.0) * cos - sq),
                (a + 1.0) + (a - 1.0) * cos + sq,
                -2.0 * ((a - 1.0) + (a + 1.0) * cos),
                (a + 1.0) + (a - 1.0) * cos - sq,
            ),
            Shape::HighShelf => (
                a * ((a + 1.0) + (a - 1.0) * cos + sq),
                -2.0 * a * ((a - 1.0) + (a + 1.0) * cos),
                a * ((a + 1.0) + (a - 1.0) * cos - sq),
                (a + 1.0) - (a - 1.0) * cos + sq,
                2.0 * ((a - 1.0) - (a + 1.0) * cos),
                (a + 1.0) - (a - 1.0) * cos - sq,
            ),
        };
        Biquad { b: [b0 / a0, b1 / a0, b2 / a0], a: [a1 / a0, a2 / a0] }
    }

    fn run(&self, s: &mut State, x: f32) -> f32 {
        let y = self.b[0] * x + self.b[1] * s.x[0] + self.b[2] * s.x[1] - self.a[0] * s.y[0] - self.a[1] * s.y[1];
        s.x = [x, s.x[0]];
        s.y = [y, s.y[0]];
        y
    }
}

struct Eq {
    rate: f32,
    last: [f32; 4],
    filters: [Biquad; 3],
    state: Vec<[State; 3]>,
}

impl AudioEffect for Eq {
    fn new(sample_rate: u32, channels: usize) -> Self {
        Eq { rate: sample_rate as f32, last: [f32::NAN; 4], filters: [Biquad::default(); 3], state: vec![[State::default(); 3]; channels] }
    }

    fn process(&mut self, buf: &mut [f32], channels: usize, params: &[f32]) {
        let p = [params[0], params[1], params[2], params[3]];
        // Koeffizienten nur neu berechnen, wenn sich ein Regler bewegt hat
        if p != self.last {
            let [low, mid, freq, high] = p;
            self.filters = [
                Biquad::new(Shape::LowShelf, self.rate, 120.0, low, 0.707),
                Biquad::new(Shape::Peak, self.rate, freq, mid, 0.9),
                Biquad::new(Shape::HighShelf, self.rate, 8000.0, high, 0.707),
            ];
            self.last = p;
        }
        for frame in buf.chunks_exact_mut(channels) {
            for (s, st) in frame.iter_mut().zip(&mut self.state) {
                let mut x = *s;
                for (f, fs) in self.filters.iter().zip(st.iter_mut()) {
                    x = f.run(fs, x);
                }
                *s = x;
            }
        }
    }

    fn reset(&mut self) {
        for st in &mut self.state {
            *st = [State::default(); 3];
        }
    }
}

audio_effect!(Eq);
