//! Bild-Generator für Meldori (läuft als WebAssembly auf der CPU). Bauen: meldori-plugin build
//! params[0] = rings, params[1..5] = color (RGBA 0–1).

use meldori_plugin_sdk::{Generator, generator};

struct MyGenerator;

impl Generator for MyGenerator {
    fn new() -> Self {
        MyGenerator
    }

    fn render(&mut self, px: &mut [u8], w: usize, h: usize, time: f32, params: &[f32]) {
        let rings = params[0];
        let color = [params[1], params[2], params[3]];
        for y in 0..h {
            for x in 0..w {
                let (u, v) = (x as f32 / w as f32 - 0.5, (y as f32 / h as f32 - 0.5) * h as f32 / w as f32);
                let d = (u * u + v * v).sqrt();
                let wave = 0.5 + 0.5 * (d * rings * 20.0 - time * 3.0).sin();
                let o = (y * w + x) * 4;
                for k in 0..3 {
                    px[o + k] = (color[k] * wave * 255.0) as u8;
                }
                px[o + 3] = 255;
            }
        }
    }
}

generator!(MyGenerator);
