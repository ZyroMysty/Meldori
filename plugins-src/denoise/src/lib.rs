//! Rauschentfernung (spektrales Gate): Das Grundrauschen wird je Frequenz laufend geschätzt
//! (aus den Stellen, die wie Rauschen klingen; bei Nutzsignal steigt es nur langsam) und überall dort abgesenkt, wo das Signal
//! kaum darüber liegt. Kurzzeit-FFT mit 1024 Punkten, 75 % Überlappung (Verzögerung ≈ 21 ms).
//! Parameter: amount (maximale Absenkung in dB), sensitivity (wie streng, 1–5).

use meldori_plugin_sdk::{AudioEffect, audio_effect, db_to_gain};

const N: usize = 1024;
const HOP: usize = N / 4;
const BINS: usize = N / 2 + 1;

struct Channel {
    input: Vec<f32>,
    out: Vec<f32>,
    pending: usize,
    noise: Vec<f32>,
    gain: Vec<f32>,
    frames: u32,
}

impl Channel {
    fn new() -> Self {
        Channel { input: vec![0.0; N], out: vec![0.0; N], pending: 0, noise: vec![0.0; BINS], gain: vec![1.0; BINS], frames: 0 }
    }
}

struct Denoise {
    ch: Vec<Channel>,
    window: Vec<f32>,
    cos: Vec<f32>,
    sin: Vec<f32>,
    re: Vec<f32>,
    im: Vec<f32>,
}

/// Komplexe FFT an Ort (Radix 2). `inverse` ohne Normierung.
fn fft(re: &mut [f32], im: &mut [f32], cos: &[f32], sin: &[f32], inverse: bool) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let step = n / len;
        for start in (0..n).step_by(len) {
            for k in 0..len / 2 {
                let (c, s) = (cos[k * step], if inverse { sin[k * step] } else { -sin[k * step] });
                let (a, b) = (start + k, start + k + len / 2);
                let tr = re[b] * c - im[b] * s;
                let ti = re[b] * s + im[b] * c;
                re[b] = re[a] - tr;
                im[b] = im[a] - ti;
                re[a] += tr;
                im[a] += ti;
            }
        }
        len <<= 1;
    }
}

impl Denoise {
    fn frame(&mut self, c: usize, floor: f32, k: f32) {
        let ch = &mut self.ch[c];
        for i in 0..N {
            self.re[i] = ch.input[i] * self.window[i];
            self.im[i] = 0.0;
        }
        fft(&mut self.re, &mut self.im, &self.cos, &self.sin, false);
        let mut g = [0f32; BINS];
        for b in 0..BINS {
            let pow = self.re[b] * self.re[b] + self.im[b] * self.im[b];
            let nz = &mut ch.noise[b];
            if ch.frames < 8 {
                // Anfang: Mittelwert der ersten Blöcke
                *nz += (pow - *nz) / (ch.frames + 1) as f32;
            } else if pow < *nz * 4.0 {
                // klingt wie Rauschen: Schätzung nachführen
                *nz = 0.95 * *nz + 0.05 * pow;
            } else {
                // Nutzsignal: nur ganz langsam anheben (falls das Rauschen lauter wird)
                *nz *= 1.003;
            }
            let ratio = if pow > 1e-18 { *nz / pow } else { 1.0 };
            g[b] = (1.0 - k * ratio).max(floor);
        }
        ch.frames = ch.frames.saturating_add(1);
        for b in 0..BINS {
            // Nachbarn mitteln und langsam abklingen lassen: weniger „Blubbern“
            let gb = (g[b.saturating_sub(1)] + 2.0 * g[b] + g[(b + 1).min(BINS - 1)]) * 0.25;
            let s = &mut ch.gain[b];
            *s = if gb > *s { gb } else { 0.6 * *s + 0.4 * gb };
            self.re[b] *= *s;
            self.im[b] *= *s;
            if b > 0 && b < N / 2 {
                self.re[N - b] = self.re[b];
                self.im[N - b] = -self.im[b];
            }
        }
        fft(&mut self.re, &mut self.im, &self.cos, &self.sin, true);
        ch.out.copy_within(HOP.., 0);
        ch.out[N - HOP..].fill(0.0);
        // Hann² mit 75 % Überlappung summiert sich zu 1,5
        let scale = 1.0 / (N as f32 * 1.5);
        for i in 0..N {
            ch.out[i] += self.re[i] * self.window[i] * scale;
        }
        ch.input.copy_within(HOP.., 0);
    }
}

impl AudioEffect for Denoise {
    fn new(_sample_rate: u32, channels: usize) -> Self {
        let window = (0..N).map(|i| 0.5 - 0.5 * (2.0 * core::f32::consts::PI * i as f32 / N as f32).cos()).collect();
        let ang = |i: usize| 2.0 * core::f32::consts::PI * i as f32 / N as f32;
        Denoise {
            ch: (0..channels.max(1)).map(|_| Channel::new()).collect(),
            window,
            cos: (0..N / 2).map(|i| ang(i).cos()).collect(),
            sin: (0..N / 2).map(|i| ang(i).sin()).collect(),
            re: vec![0.0; N],
            im: vec![0.0; N],
        }
    }

    fn process(&mut self, buf: &mut [f32], channels: usize, params: &[f32]) {
        let floor = db_to_gain(-params[0].clamp(0.0, 60.0));
        let k = params[1].clamp(0.5, 8.0);
        let chans = channels.min(self.ch.len());
        for f in 0..buf.len() / channels {
            for c in 0..chans {
                let ch = &mut self.ch[c];
                let x = buf[f * channels + c];
                ch.input[N - HOP + ch.pending] = x;
                buf[f * channels + c] = ch.out[ch.pending];
                ch.pending += 1;
                if ch.pending == HOP {
                    ch.pending = 0;
                    self.frame(c, floor, k);
                }
            }
        }
    }

    fn reset(&mut self) {
        for ch in &mut self.ch {
            *ch = Channel::new();
        }
    }
}

audio_effect!(Denoise);
