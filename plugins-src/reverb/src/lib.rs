//! Hall nach dem bekannten „Freeverb“-Aufbau: 8 Kammfilter parallel, dann 4 Allpässe, je Kanal.
//! Parameter: size (Raumgröße), damping (Dämpfung der Höhen), mix (Anteil des Halls).

use meldori_plugin_sdk::{AudioEffect, audio_effect};

const COMBS: [usize; 8] = [1116, 1188, 1277, 1356, 1422, 1491, 1557, 1617];
const ALLPASSES: [usize; 4] = [556, 441, 341, 225];
const SPREAD: usize = 23;

struct Comb {
    buf: Vec<f32>,
    pos: usize,
    store: f32,
}

impl Comb {
    fn process(&mut self, x: f32, feedback: f32, damp: f32) -> f32 {
        let y = self.buf[self.pos];
        self.store = y * (1.0 - damp) + self.store * damp;
        self.buf[self.pos] = x + self.store * feedback;
        self.pos = (self.pos + 1) % self.buf.len();
        y
    }
}

struct Allpass {
    buf: Vec<f32>,
    pos: usize,
}

impl Allpass {
    fn process(&mut self, x: f32) -> f32 {
        let b = self.buf[self.pos];
        self.buf[self.pos] = x + b * 0.5;
        self.pos = (self.pos + 1) % self.buf.len();
        b - x
    }
}

struct Channel {
    combs: Vec<Comb>,
    allpasses: Vec<Allpass>,
}

struct Reverb {
    channels: Vec<Channel>,
}

impl AudioEffect for Reverb {
    fn new(sample_rate: u32, channels: usize) -> Self {
        let scale = sample_rate as f32 / 44_100.0;
        let len = |n: usize, c: usize| (((n + c * SPREAD) as f32 * scale) as usize).max(1);
        let channels = (0..channels)
            .map(|c| Channel {
                combs: COMBS.iter().map(|&n| Comb { buf: vec![0.0; len(n, c)], pos: 0, store: 0.0 }).collect(),
                allpasses: ALLPASSES.iter().map(|&n| Allpass { buf: vec![0.0; len(n, c)], pos: 0 }).collect(),
            })
            .collect();
        Reverb { channels }
    }

    fn process(&mut self, buf: &mut [f32], channels: usize, params: &[f32]) {
        let (size, damping, mix) = (params[0], params[1], params[2]);
        let feedback = 0.7 + size * 0.28;
        let damp = damping * 0.4;
        for frame in buf.chunks_exact_mut(channels) {
            for (s, ch) in frame.iter_mut().zip(&mut self.channels) {
                let input = *s * 0.015;
                let mut wet: f32 = ch.combs.iter_mut().map(|c| c.process(input, feedback, damp)).sum();
                for a in &mut ch.allpasses {
                    wet = a.process(wet);
                }
                *s = *s * (1.0 - mix) + wet * mix * 3.0;
            }
        }
    }

    fn reset(&mut self) {
        for ch in &mut self.channels {
            for c in &mut ch.combs {
                c.buf.fill(0.0);
                c.store = 0.0;
            }
            for a in &mut ch.allpasses {
                a.buf.fill(0.0);
            }
        }
    }
}

audio_effect!(Reverb);
