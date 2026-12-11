//! Messbilder für die Farbkorrektur: Waveform, RGB-Histogramm und Vektorskop.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    Waveform,
    Histogram,
    Vectorscope,
}

impl Scope {
    pub const ALL: [Scope; 3] = [Scope::Waveform, Scope::Histogram, Scope::Vectorscope];

    pub fn key(self) -> &'static str {
        match self {
            Scope::Waveform => "waveform",
            Scope::Histogram => "histogram",
            Scope::Vectorscope => "vectorscope",
        }
    }

    pub fn from_key(k: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.key() == k)
    }
}

/// Fertiges Messbild (RGBA, nicht vormultipliziert, halbdurchsichtiger Hintergrund).
pub struct ScopeImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Kennzahlen eines Bildes (Helligkeit 0–255).
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct FrameStats {
    pub luma_min: f64,
    pub luma_max: f64,
    pub luma_avg: f64,
    /// Anteil (0–1) fast schwarzer bzw. fast weißer Pixel.
    pub crushed_blacks: f64,
    pub clipped_whites: f64,
    pub avg_rgb: [f64; 3],
    /// Mittlere Sättigung 0–1.
    pub saturation: f64,
}

fn luma(p: &[u8]) -> f32 {
    0.2126 * p[0] as f32 + 0.7152 * p[1] as f32 + 0.0722 * p[2] as f32
}

/// Jedes n-te Pixel, damit große Bilder schnell bleiben (etwa 80 000 Stichproben).
fn samples(rgba: &[u8], w: u32, h: u32) -> impl Iterator<Item = (u32, u32, &[u8])> {
    let step = (((w as f64 * h as f64) / 80_000.0).sqrt().floor() as u32).max(1);
    (0..h).step_by(step as usize).flat_map(move |y| {
        (0..w).step_by(step as usize).filter_map(move |x| {
            let i = ((y * w + x) * 4) as usize;
            rgba.get(i..i + 4).map(|p| (x, y, p))
        })
    })
}

pub fn render(scope: Scope, rgba: &[u8], w: u32, h: u32) -> ScopeImage {
    match scope {
        Scope::Waveform => waveform(rgba, w, h),
        Scope::Histogram => histogram(rgba, w, h),
        Scope::Vectorscope => vectorscope(rgba, w, h),
    }
}

fn canvas(w: u32, h: u32) -> Vec<u8> {
    [10u8, 8, 20, 200].repeat((w * h) as usize)
}

fn put(img: &mut [u8], w: u32, x: u32, y: u32, c: [u8; 3], a: f32) {
    let i = ((y * w + x) * 4) as usize;
    for k in 0..3 {
        let v = img[i + k] as f32 + c[k] as f32 * a;
        img[i + k] = v.min(255.0) as u8;
    }
    img[i + 3] = img[i + 3].max((200.0 + 55.0 * a).min(255.0) as u8);
}

/// Hilfslinien bei 0, 25, 50, 75 und 100 %.
fn guides(img: &mut [u8], w: u32, h: u32) {
    for q in 0..=4 {
        let y = ((h - 1) as f32 * q as f32 / 4.0) as u32;
        for x in (0..w).step_by(3) {
            put(img, w, x, y, [70, 70, 90], 1.0);
        }
    }
}

fn waveform(rgba: &[u8], w: u32, h: u32) -> ScopeImage {
    let (ow, oh) = (256u32, 128u32);
    let mut counts = vec![0u32; (ow * oh) as usize];
    for (x, _, p) in samples(rgba, w, h) {
        let cx = (x as u64 * ow as u64 / w.max(1) as u64) as u32;
        let cy = oh - 1 - (luma(p) / 255.0 * (oh - 1) as f32).round() as u32;
        counts[(cy * ow + cx) as usize] += 1;
    }
    let max = *counts.iter().max().unwrap_or(&1) as f32;
    let mut img = canvas(ow, oh);
    guides(&mut img, ow, oh);
    for (i, &n) in counts.iter().enumerate() {
        if n > 0 {
            let a = (n as f32 / max).sqrt().max(0.25);
            put(&mut img, ow, i as u32 % ow, i as u32 / ow, [120, 255, 170], a);
        }
    }
    ScopeImage { width: ow, height: oh, rgba: img }
}

fn histogram(rgba: &[u8], w: u32, h: u32) -> ScopeImage {
    let (ow, oh) = (256u32, 128u32);
    let mut bins = [[0u32; 256]; 3];
    for (_, _, p) in samples(rgba, w, h) {
        for c in 0..3 {
            bins[c][p[c] as usize] += 1;
        }
    }
    let max = bins.iter().flat_map(|b| b.iter()).copied().max().unwrap_or(1).max(1) as f32;
    let mut img = canvas(ow, oh);
    guides(&mut img, ow, oh);
    let colors = [[230, 70, 90], [70, 220, 110], [80, 120, 255]];
    for (c, b) in bins.iter().enumerate() {
        for x in 0..ow {
            let v = (b[x as usize] as f32 / max).sqrt();
            let top = oh - (v * oh as f32).round().min(oh as f32) as u32;
            for y in top..oh {
                put(&mut img, ow, x, y, colors[c], 0.7);
            }
        }
    }
    ScopeImage { width: ow, height: oh, rgba: img }
}

fn vectorscope(rgba: &[u8], w: u32, h: u32) -> ScopeImage {
    let s = 128u32;
    let mut counts = vec![0u32; (s * s) as usize];
    let half = (s / 2) as f32;
    for (_, _, p) in samples(rgba, w, h) {
        let (r, g, b) = (p[0] as f32, p[1] as f32, p[2] as f32);
        let cb = -0.1146 * r - 0.3854 * g + 0.5 * b;
        let cr = 0.5 * r - 0.4542 * g - 0.0458 * b;
        let x = (half + cb / 128.0 * (half - 2.0)).clamp(0.0, (s - 1) as f32) as u32;
        let y = (half - cr / 128.0 * (half - 2.0)).clamp(0.0, (s - 1) as f32) as u32;
        counts[(y * s + x) as usize] += 1;
    }
    let max = *counts.iter().max().unwrap_or(&1) as f32;
    let mut img = canvas(s, s);
    // Kreis und Achsen
    for i in 0..720 {
        let a = i as f32 / 720.0 * std::f32::consts::TAU;
        let (x, y) = (half + a.cos() * (half - 2.0), half + a.sin() * (half - 2.0));
        put(&mut img, s, x as u32, y as u32, [70, 70, 90], 1.0);
    }
    for k in (0..s).step_by(3) {
        put(&mut img, s, k, s / 2, [50, 50, 70], 1.0);
        put(&mut img, s, s / 2, k, [50, 50, 70], 1.0);
    }
    for (i, &n) in counts.iter().enumerate() {
        if n > 0 {
            let (x, y) = (i as u32 % s, i as u32 / s);
            // Farbe des Punkts entspricht seinem Farbton
            let (cb, cr) = ((x as f32 - half) / half * 128.0, (half - y as f32) / half * 128.0);
            let c = [(180.0 + 1.4 * cr).clamp(60.0, 255.0) as u8, (180.0 - 0.34 * cb - 0.71 * cr).clamp(60.0, 255.0) as u8, (180.0 + 1.77 * cb).clamp(60.0, 255.0) as u8];
            put(&mut img, s, x, y, c, (n as f32 / max).sqrt().max(0.3));
        }
    }
    ScopeImage { width: s, height: s, rgba: img }
}

pub fn stats(rgba: &[u8], w: u32, h: u32) -> FrameStats {
    let (mut n, mut sum, mut lo, mut hi, mut black, mut white, mut sat) = (0f64, 0f64, 255f64, 0f64, 0f64, 0f64, 0f64);
    let mut rgb = [0f64; 3];
    for (_, _, p) in samples(rgba, w, h) {
        let l = luma(p) as f64;
        n += 1.0;
        sum += l;
        lo = lo.min(l);
        hi = hi.max(l);
        black += (l <= 4.0) as u8 as f64;
        white += (l >= 251.0) as u8 as f64;
        let (mx, mn) = (p[0].max(p[1]).max(p[2]) as f64, p[0].min(p[1]).min(p[2]) as f64);
        sat += if mx > 0.0 { (mx - mn) / mx } else { 0.0 };
        for c in 0..3 {
            rgb[c] += p[c] as f64;
        }
    }
    let n = n.max(1.0);
    let r = |v: f64| (v * 1000.0).round() / 1000.0;
    FrameStats {
        luma_min: r(lo.min(hi)),
        luma_max: r(hi),
        luma_avg: r(sum / n),
        crushed_blacks: r(black / n),
        clipped_whites: r(white / n),
        avg_rgb: rgb.map(|v| r(v / n)),
        saturation: r(sat / n),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scopes_and_stats_reflect_the_image() {
        let (w, h) = (64u32, 32u32);
        // links schwarz, rechts reines Rot
        let img: Vec<u8> = (0..w * h).flat_map(|i| if i % w < w / 2 { [0, 0, 0, 255] } else { [255, 0, 0, 255] }).collect();
        let s = stats(&img, w, h);
        assert_eq!(s.luma_min, 0.0);
        assert!((s.crushed_blacks - 0.5).abs() < 0.01 && s.clipped_whites == 0.0);
        assert!(s.avg_rgb[0] > 120.0 && s.avg_rgb[1] == 0.0);
        for sc in Scope::ALL {
            let o = render(sc, &img, w, h);
            assert_eq!(o.rgba.len(), (o.width * o.height * 4) as usize);
            assert_eq!(Scope::from_key(sc.key()), Some(sc));
        }
        // Waveform: unten links (Schwarz) leuchtet, oben links nicht
        let wf = render(Scope::Waveform, &img, w, h);
        let at = |x: u32, y: u32| wf.rgba[((y * wf.width + x) * 4 + 1) as usize];
        assert!(at(8, 127) > 100 && at(8, 60) < 100);
    }
}
