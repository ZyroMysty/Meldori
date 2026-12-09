//! Generator „Sternenhimmel“: dunkler Verlauf mit funkelnden, langsam ziehenden Sternen.
//! Parameter: density (Anzahl), speed, color (vec4), sky (vec4).

use meldori_plugin_sdk::{Generator, generator, random};

struct Stars;

impl Generator for Stars {
    fn new() -> Self {
        Stars
    }

    fn render(&mut self, px: &mut [u8], w: usize, h: usize, time: f32, params: &[f32]) {
        let (density, speed) = (params[0], params[1]);
        let star = [params[2], params[3], params[4]];
        let sky = [params[6], params[7], params[8]];
        // Himmel: oben dunkler, unten heller
        for y in 0..h {
            let t = y as f32 / h as f32;
            let c = sky.map(|k| ((k * (0.4 + 0.6 * t)) * 255.0) as u8);
            for p in px[y * w * 4..(y + 1) * w * 4].chunks_exact_mut(4) {
                p.copy_from_slice(&[c[0], c[1], c[2], 255]);
            }
        }
        let scale = h as f32 / 1080.0;
        let count = (density * (w * h) as f32 / 2500.0) as u32;
        for i in 0..count {
            let depth = 0.3 + random(i * 4 + 3) * 0.7;
            let x = (random(i * 4) + time * speed * 0.02 * depth).fract() * w as f32;
            let y = random(i * 4 + 1) * h as f32;
            let twinkle = 0.7 + 0.3 * (time * (1.0 + random(i * 4 + 2) * 3.0) + i as f32).sin();
            let bright = (0.5 + 0.5 * depth) * twinkle;
            let r = (depth * 2.2 * scale).max(0.6);
            let ri = r.ceil() as i32;
            for dy in -ri..=ri {
                for dx in -ri..=ri {
                    let (px_x, px_y) = (x as i32 + dx, y as i32 + dy);
                    if px_x < 0 || px_y < 0 || px_x >= w as i32 || px_y >= h as i32 {
                        continue;
                    }
                    let d = ((dx * dx + dy * dy) as f32).sqrt();
                    let a = ((1.0 - d / (r + 0.5)).max(0.0) * bright).min(1.0);
                    let o = (px_y as usize * w + px_x as usize) * 4;
                    for k in 0..3 {
                        let v = px[o + k] as f32 + (star[k] * 255.0 - px[o + k] as f32) * a;
                        px[o + k] = v as u8;
                    }
                }
            }
        }
    }
}

generator!(Stars);
