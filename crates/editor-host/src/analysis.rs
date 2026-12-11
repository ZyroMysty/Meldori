//! Automatische Analyse: Szenenwechsel finden, Takt erkennen, Ton zweier Aufnahmen angleichen.
//! Alles blockiert (dekodiert die Quelle) und liefert normale Bearbeitungen.

use editor_core::project::{Clip, Edit, Project};
use editor_core::time::{TICKS_PER_SECOND, Time};
use editor_media::decode::{AudioDecoder, VideoDecoder};

fn clip_media<'a>(p: &'a Project, clip_id: &str) -> Result<(&'a Clip, &'a editor_core::project::MediaAsset), String> {
    let c = p.timeline.clip(clip_id).ok_or("Unbekannter Clip")?;
    if c.generator.is_some() || c.hold {
        return Err("Clip hat keine Mediendatei".into());
    }
    let m = p.media(&c.media_id).ok_or("Unbekanntes Medium")?;
    if m.missing {
        return Err("Datei fehlt".into());
    }
    Ok((c, m))
}

/// Quellzeit → Timeline-Zeit eines Clips.
fn to_timeline(c: &Clip, src: Time) -> Time {
    c.timeline_time(src)
}

// ------------------------------------------------------------------ Szenen

/// Merkmale eines kleinen Bildes: 8×8-Raster der Farben und ein Helligkeits-Histogramm.
fn features(rgba: &[u8], w: u32, h: u32) -> (Vec<f32>, [f32; 16]) {
    let (w, h) = (w as usize, h as usize);
    let mut grid = vec![0f32; 8 * 8 * 3];
    let mut count = vec![0f32; 64];
    let mut hist = [0f32; 16];
    for y in 0..h {
        for x in 0..w {
            let i = (y * w + x) * 4;
            let (r, g, b) = (rgba[i] as f32, rgba[i + 1] as f32, rgba[i + 2] as f32);
            let cell = (y * 8 / h) * 8 + x * 8 / w;
            grid[cell * 3] += r;
            grid[cell * 3 + 1] += g;
            grid[cell * 3 + 2] += b;
            count[cell] += 1.0;
            let l = (0.299 * r + 0.587 * g + 0.114 * b) as usize;
            hist[(l / 16).min(15)] += 1.0;
        }
    }
    for (k, v) in grid.iter_mut().enumerate() {
        *v /= count[k / 3].max(1.0) * 255.0;
    }
    let n = (w * h).max(1) as f32;
    for v in &mut hist {
        *v /= n;
    }
    (grid, hist)
}

/// Unterschied zweier Bilder (0 = gleich, 1 = völlig anders).
fn difference(a: &(Vec<f32>, [f32; 16]), b: &(Vec<f32>, [f32; 16])) -> f32 {
    let g = a.0.iter().zip(&b.0).map(|(x, y)| (x - y).abs()).sum::<f32>() / a.0.len() as f32;
    let h = a.1.iter().zip(&b.1).map(|(x, y)| (x - y).abs()).sum::<f32>() / 2.0;
    0.5 * g * 3.0 + 0.5 * h
}

/// Szenenwechsel in einem Clip (Timeline-Zeiten, ohne Anfang und Ende).
/// `sensitivity` 0–1: höher findet auch weichere Wechsel.
pub fn scene_cuts(p: &Project, clip_id: &str, sensitivity: f64) -> Result<Vec<Time>, String> {
    let (c, m) = clip_media(p, clip_id)?;
    if m.info.video.is_none() {
        return Err("Clip hat kein Bild".into());
    }
    let threshold = (0.45 - 0.35 * sensitivity.clamp(0.0, 1.0)) as f32;
    let mut dec = VideoDecoder::open(&m.path, 64, 64).map_err(|e| e.to_string())?;
    let first = dec.seek(c.source_in).map_err(|e| e.to_string())?;
    let min_gap = Time::from_seconds_f64(0.5);
    let (mut prev, mut recent, mut cuts): (Option<_>, Vec<f32>, Vec<Time>) = (None, vec![], vec![]);
    let mut frame = first;
    loop {
        let f = match frame.take() {
            Some(f) => f,
            None => match dec.next_frame().map_err(|e| e.to_string())? {
                Some(f) => f,
                None => break,
            },
        };
        if f.pts >= c.source_out {
            break;
        }
        let feat = features(&f.rgba, f.width, f.height);
        if let Some(pf) = &prev {
            let d = difference(pf, &feat);
            // Gegen den Durchschnitt der letzten Bilder: schnelle Bewegung ist kein Schnitt
            let avg = if recent.is_empty() { 0.0 } else { recent.iter().sum::<f32>() / recent.len() as f32 };
            let far = cuts.last().is_none_or(|&t: &Time| f.pts - t >= min_gap) && f.pts - c.source_in >= min_gap;
            if d > threshold && d > avg * 3.0 + 0.02 && far && c.source_out - f.pts >= Time(min_gap.0 / 2) {
                cuts.push(f.pts);
            }
            recent.push(d);
            if recent.len() > 8 {
                recent.remove(0);
            }
        }
        prev = Some(feat);
    }
    Ok(cuts.into_iter().map(|t| to_timeline(c, t)).collect())
}

/// Bearbeitung „an Szenenwechseln teilen“ (ein Schritt) und die Zahl der Schnitte.
pub fn scene_split_edit(p: &Project, clip_ids: &[String], sensitivity: f64) -> Result<(Option<Edit>, usize), String> {
    let mut edits = vec![];
    for id in clip_ids {
        let cuts = scene_cuts(p, id, sensitivity)?;
        // Von hinten teilen: der Clip behält vorne seine ID
        edits.extend(cuts.into_iter().rev().map(|at| Edit::SplitClip { clip_id: id.clone(), at }));
    }
    let n = edits.len();
    Ok(((n > 0).then_some(Edit::Batch { edits }), n))
}

// ------------------------------------------------------------------ Ton-Hilfen

/// Lautstärkeverlauf (Effektivwert) eines Clip-Ausschnitts mit `rate` Werten pro Sekunde.
fn envelope(c: &Clip, m: &editor_core::project::MediaAsset, rate: u32) -> Result<Vec<f32>, String> {
    if m.info.audio.is_none() {
        return Err("Clip hat keinen Ton".into());
    }
    const SR: u32 = 8_000;
    let win = (SR / rate) as usize;
    let mut dec = AudioDecoder::open(&m.path, SR).map_err(|e| e.to_string())?;
    dec.seek(c.source_in).map_err(|e| e.to_string())?;
    let total = ((c.source_out - c.source_in).0 as i128 * SR as i128 / TICKS_PER_SECOND as i128) as usize;
    let (mut out, mut acc, mut n, mut seen) = (vec![], 0f64, 0usize, 0usize);
    'outer: while let Some(chunk) = dec.next_chunk().map_err(|e| e.to_string())? {
        for fr in chunk.samples.chunks(2) {
            let s = fr.iter().sum::<f32>() as f64 / fr.len() as f64;
            acc += s * s;
            n += 1;
            seen += 1;
            if n == win {
                out.push((acc / n as f64).sqrt() as f32);
                (acc, n) = (0.0, 0);
            }
            if seen >= total {
                break 'outer;
            }
        }
    }
    Ok(out)
}

/// Einsätze: wo der Pegel sprunghaft steigt (Differenz der Log-Pegel, nur Anstiege).
fn onsets(env: &[f32]) -> Vec<f32> {
    let log: Vec<f32> = env.iter().map(|v| (v + 1e-4).ln()).collect();
    let mut o = vec![0f32; env.len()];
    for i in 1..env.len() {
        o[i] = (log[i] - log[i - 1]).max(0.0);
    }
    o
}

// ------------------------------------------------------------------ Takt

/// Ergebnis der Takt-Erkennung.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Beats {
    pub bpm: f64,
    /// Schläge als Timeline-Zeiten
    #[serde(skip)]
    pub times: Vec<Time>,
}

/// Tempo und Taktschläge eines Clips (Musik). Sucht zwischen 60 und 180 BPM.
pub fn beats(p: &Project, clip_id: &str) -> Result<Beats, String> {
    const RATE: f64 = 200.0; // Werte pro Sekunde (5 ms)
    let (c, m) = clip_media(p, clip_id)?;
    let env = envelope(c, m, RATE as u32)?;
    if env.len() < (RATE * 3.0) as usize {
        return Err("Clip zu kurz für die Takt-Erkennung (mind. 3 s)".into());
    }
    let o = onsets(&env);
    let mean = o.iter().sum::<f32>() / o.len() as f32;
    let o: Vec<f32> = o.iter().map(|v| (v - mean).max(0.0)).collect();
    // Tempo: Autokorrelation der Einsätze; leichte Vorliebe für 120 BPM gegen Oktavfehler
    let (min_lag, max_lag) = ((RATE * 60.0 / 180.0) as usize, (RATE * 60.0 / 60.0) as usize);
    let mut best = (0usize, f32::MIN);
    for lag in min_lag..=max_lag.min(o.len() / 2) {
        let ac: f32 = o.iter().zip(&o[lag..]).map(|(a, b)| a * b).sum::<f32>() / (o.len() - lag) as f32;
        let bpm = RATE * 60.0 / lag as f64;
        let weight = (-(bpm / 120.0).log2().powi(2) / 2.0).exp() as f32;
        let score = ac * (0.6 + 0.4 * weight);
        if score > best.1 {
            best = (lag, score);
        }
    }
    let lag = best.0;
    if best.1 <= 0.0 || lag == 0 {
        return Err("Kein Takt erkannt".into());
    }
    // genauer: Periode auf Bruchteile verfeinern (Parabel durch die Nachbarn)
    let ac = |l: usize| o.iter().zip(&o[l..]).map(|(a, b)| a * b).sum::<f32>() / (o.len() - l) as f32;
    let (y0, y1, y2) = (ac(lag - 1), ac(lag), ac(lag + 1));
    let denom = y0 - 2.0 * y1 + y2;
    let period = lag as f64 + if denom.abs() > 1e-12 { (0.5 * (y0 - y2) / denom).clamp(-0.5, 0.5) as f64 } else { 0.0 };
    // Phase: das Raster, das die meisten Einsätze trifft
    let mut best_phase = (0usize, f32::MIN);
    for ph in 0..lag {
        let mut s = 0.0;
        let mut k = 0.0;
        while ((ph as f64) + k * period) < o.len() as f64 {
            let i = (ph as f64 + k * period).round() as usize;
            s += o[i.min(o.len() - 1)];
            k += 1.0;
        }
        if s > best_phase.1 {
            best_phase = (ph, s);
        }
    }
    let mut times = vec![];
    let mut k = 0.0;
    loop {
        let i = best_phase.0 as f64 + k * period;
        if i >= o.len() as f64 {
            break;
        }
        // Onset liegt am Anfang des Fensters: Fenstermitte zurückrechnen
        let src = c.source_in + Time::from_seconds_f64((i - 0.5).max(0.0) / RATE);
        times.push(to_timeline(c, src));
        k += 1.0;
    }
    Ok(Beats { bpm: RATE * 60.0 / period * c.speed, times })
}

// ------------------------------------------------------------------ Ton-Sync

/// Komplexe FFT an Ort (Radix 2), Länge Zweierpotenz.
fn fft(re: &mut [f64], im: &mut [f64], inverse: bool) {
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
        let ang = 2.0 * std::f64::consts::PI / len as f64 * if inverse { 1.0 } else { -1.0 };
        let (wr, wi) = (ang.cos(), ang.sin());
        for start in (0..n).step_by(len) {
            let (mut cr, mut ci) = (1.0, 0.0);
            for k in 0..len / 2 {
                let (a, b) = (start + k, start + k + len / 2);
                let tr = re[b] * cr - im[b] * ci;
                let ti = re[b] * ci + im[b] * cr;
                re[b] = re[a] - tr;
                im[b] = im[a] - ti;
                re[a] += tr;
                im[a] += ti;
                (cr, ci) = (cr * wr - ci * wi, cr * wi + ci * wr);
            }
        }
        len <<= 1;
    }
}

/// Versatz in Sekunden, um den `b` gegenüber `a` verschoben werden muss, damit der Ton
/// übereinanderliegt: Inhalt von `b` bei lokaler Zeit t = Inhalt von `a` bei t + Versatz.
/// Zweiter Wert: Sicherheit 0–1 (wie deutlich die Spitze ist).
fn audio_lag(a: &[f32], b: &[f32], rate: f64) -> (f64, f64) {
    let prep = |x: &[f32]| -> Vec<f64> {
        let o = onsets(x);
        let mean = o.iter().map(|v| *v as f64).sum::<f64>() / o.len().max(1) as f64;
        o.iter().map(|v| *v as f64 - mean).collect()
    };
    let (a, b) = (prep(a), prep(b));
    let n = (a.len() + b.len()).next_power_of_two();
    let (mut ar, mut ai) = (vec![0.0; n], vec![0.0; n]);
    let (mut br, mut bi) = (vec![0.0; n], vec![0.0; n]);
    ar[..a.len()].copy_from_slice(&a);
    br[..b.len()].copy_from_slice(&b);
    fft(&mut ar, &mut ai, false);
    fft(&mut br, &mut bi, false);
    // Kreuzkorrelation: A · conj(B)
    let (mut cr, mut ci) = (vec![0.0; n], vec![0.0; n]);
    for k in 0..n {
        cr[k] = ar[k] * br[k] + ai[k] * bi[k];
        ci[k] = ai[k] * br[k] - ar[k] * bi[k];
    }
    fft(&mut cr, &mut ci, true);
    // Index k ≙ Versatz k (b liegt k Werte später in a); negative Versätze am Ende
    let (mut best, mut second) = ((0isize, f64::MIN), f64::MIN);
    for (k, v) in cr.iter().enumerate() {
        let lag = if k < n / 2 { k as isize } else { k as isize - n as isize };
        if *v > best.1 {
            if (lag - best.0).abs() > (rate * 0.1) as isize {
                second = second.max(best.1);
            }
            best = (lag, *v);
        } else if (lag - best.0).abs() > (rate * 0.1) as isize {
            second = second.max(*v);
        }
    }
    let confidence = if best.1 > 0.0 { (1.0 - second.max(0.0) / best.1).clamp(0.0, 1.0) } else { 0.0 };
    (best.0 as f64 / rate, confidence)
}

/// Bearbeitung, die die Clips `others` so verschiebt, dass ihr Ton zu `reference` passt.
/// Liefert auch die Verschiebungen (Sekunden) je Clip.
pub fn sync_edit(p: &Project, reference: &str, others: &[String]) -> Result<(Edit, Vec<(String, f64)>), String> {
    const RATE: u32 = 100;
    let (rc, rm) = clip_media(p, reference)?;
    if rc.speed != 1.0 || !rc.ramp.is_empty() {
        return Err("Ton-Sync geht nur mit normaler Geschwindigkeit".into());
    }
    let ra = envelope(rc, rm, RATE)?;
    let mut edits = vec![];
    let mut moved = vec![];
    for id in others.iter().filter(|id| *id != reference) {
        let (c, m) = clip_media(p, id)?;
        if c.speed != 1.0 || !c.ramp.is_empty() {
            return Err("Ton-Sync geht nur mit normaler Geschwindigkeit".into());
        }
        let env = envelope(c, m, RATE)?;
        let (lag, confidence) = audio_lag(&ra, &env, RATE as f64);
        if confidence < 0.05 {
            return Err("Keine gemeinsame Tonspur gefunden".into());
        }
        // b(t) = a(t + lag) → b gehört an Referenz-Start + lag
        let target = rc.start.as_seconds_f64() + lag;
        let track = p.timeline.tracks.iter().find(|t| t.clips.iter().any(|x| x.id == *id)).map(|t| t.id.clone()).unwrap_or_default();
        if target >= 0.0 {
            edits.push(Edit::MoveClip { clip_id: id.clone(), track_id: track, start: Time::from_seconds_f64(target) });
        } else {
            // Vorne abschneiden, was vor 0 läge
            let cut = Time::from_seconds_f64(-target);
            if c.source_in + cut >= c.source_out {
                return Err("Clip läge ganz vor dem Anfang".into());
            }
            edits.push(Edit::TrimClip { clip_id: id.clone(), start: Time::ZERO, source_in: c.source_in + cut, source_out: c.source_out });
        }
        moved.push((id.clone(), target - c.start.as_seconds_f64()));
    }
    Ok((Edit::Batch { edits }, moved))
}


// ------------------------------------------------------------------ Stabilisieren

/// Graustufenbild in fester Größe.
struct Gray {
    w: usize,
    h: usize,
    px: Vec<f32>,
}

impl Gray {
    fn from_rgba(rgba: &[u8], sw: u32, sh: u32, w: usize, h: usize) -> Self {
        let (sw, sh) = (sw as usize, sh as usize);
        let mut px = vec![0f32; w * h];
        for y in 0..h {
            for x in 0..w {
                // Mittelwert des Quellblocks
                let (x0, x1) = (x * sw / w, ((x + 1) * sw / w).max(x * sw / w + 1));
                let (y0, y1) = (y * sh / h, ((y + 1) * sh / h).max(y * sh / h + 1));
                let mut acc = 0.0;
                for yy in y0..y1.min(sh) {
                    for xx in x0..x1.min(sw) {
                        let i = (yy * sw + xx) * 4;
                        acc += 0.299 * rgba[i] as f32 + 0.587 * rgba[i + 1] as f32 + 0.114 * rgba[i + 2] as f32;
                    }
                }
                px[y * w + x] = acc / ((x1 - x0) * (y1 - y0)) as f32;
            }
        }
        Gray { w, h, px }
    }

    fn half(&self) -> Gray {
        let (w, h) = (self.w / 2, self.h / 2);
        let px = (0..w * h)
            .map(|i| {
                let (x, y) = (i % w * 2, i / w * 2);
                (self.px[y * self.w + x] + self.px[y * self.w + x + 1] + self.px[(y + 1) * self.w + x] + self.px[(y + 1) * self.w + x + 1]) / 4.0
            })
            .collect();
        Gray { w, h, px }
    }

    /// Mittlere Abweichung, wenn `cur` um (dx, dy) gegen `self` verschoben ist.
    fn sad(&self, cur: &Gray, dx: i32, dy: i32, margin: i32) -> f32 {
        let (w, h) = (self.w as i32, self.h as i32);
        let mut acc = 0.0;
        let mut n = 0;
        for y in margin..h - margin {
            let py = y - dy;
            for x in margin..w - margin {
                let px = x - dx;
                acc += (cur.px[(y * w + x) as usize] - self.px[(py * w + px) as usize]).abs();
                n += 1;
            }
        }
        acc / n.max(1) as f32
    }
}

/// Verschiebung des Bildinhalts von `prev` nach `cur` (Pixel in voller Analysegröße).
fn motion(prev: &Gray, cur: &Gray) -> (f64, f64) {
    const R: i32 = 7;
    let (pc, cc) = (prev.half(), cur.half());
    let mut best = (0, 0, f32::MAX);
    for dy in -R..=R {
        for dx in -R..=R {
            // leichte Vorliebe für wenig Bewegung: bei gleichförmigen Flächen nicht raten
            let v = pc.sad(&cc, dx, dy, R + 1) + 0.05 * (dx.abs() + dy.abs()) as f32;
            if v < best.2 {
                best = (dx, dy, v);
            }
        }
    }
    // fein: ±1 um die doppelte grobe Lösung, dann Parabel für Bruchteile
    let (cx, cy) = (best.0 * 2, best.1 * 2);
    let m = 2 * R + 3;
    let mut fine = (cx, cy, f32::MAX);
    for dy in cy - 1..=cy + 1 {
        for dx in cx - 1..=cx + 1 {
            let v = prev.sad(cur, dx, dy, m);
            if v < fine.2 {
                fine = (dx, dy, v);
            }
        }
    }
    let sub = |a: f32, b: f32, c: f32| {
        let d = a - 2.0 * b + c;
        if d.abs() < 1e-6 { 0.0 } else { (0.5 * (a - c) / d).clamp(-0.5, 0.5) as f64 }
    };
    let (fx, fy, v) = fine;
    let ox = sub(prev.sad(cur, fx - 1, fy, m), v, prev.sad(cur, fx + 1, fy, m));
    let oy = sub(prev.sad(cur, fx, fy - 1, m), v, prev.sad(cur, fx, fy + 1, m));
    (fx as f64 + ox, fy as f64 + oy)
}

/// Bewegung der Kamera: Inhaltsposition je Bild (Quellzeit, x, y als Anteil der Bildgröße).
pub fn trajectory(p: &Project, clip_id: &str) -> Result<Vec<(Time, f64, f64)>, String> {
    const W: usize = 192;
    let (c, m) = clip_media(p, clip_id)?;
    let v = m.info.video.as_ref().filter(|v| !v.still).ok_or("Clip hat kein bewegtes Bild")?;
    let h = ((W as f64 * v.height as f64 / v.width as f64).round() as usize).max(32) & !1;
    let mut dec = VideoDecoder::open(&m.path, 320, 320).map_err(|e| e.to_string())?;
    let mut frame = dec.seek(c.source_in).map_err(|e| e.to_string())?;
    let (mut prev, mut out, mut pos): (Option<Gray>, Vec<(Time, f64, f64)>, (f64, f64)) = (None, vec![], (0.0, 0.0));
    loop {
        let f = match frame.take() {
            Some(f) => f,
            None => match dec.next_frame().map_err(|e| e.to_string())? {
                Some(f) => f,
                None => break,
            },
        };
        if f.pts >= c.source_out {
            break;
        }
        let g = Gray::from_rgba(&f.rgba, f.width, f.height, W, h);
        if let Some(pg) = &prev {
            let (dx, dy) = motion(pg, &g);
            pos = (pos.0 + dx / W as f64, pos.1 + dy / h as f64);
        }
        out.push((f.pts, pos.0, pos.1));
        prev = Some(g);
    }
    if out.len() < 2 {
        return Err("Clip zu kurz zum Stabilisieren".into());
    }
    Ok(out)
}

/// Keyframes ausdünnen (Douglas-Peucker): Punkte, die auf der Linie der Nachbarn liegen, fallen weg.
fn simplify(pts: &[(Time, f64)], eps: f64) -> Vec<(Time, f64)> {
    if pts.len() < 3 {
        return pts.to_vec();
    }
    let mut keep = vec![false; pts.len()];
    keep[0] = true;
    keep[pts.len() - 1] = true;
    let mut stack = vec![(0, pts.len() - 1)];
    while let Some((a, b)) = stack.pop() {
        let (ta, va) = (pts[a].0.0 as f64, pts[a].1);
        let (tb, vb) = (pts[b].0.0 as f64, pts[b].1);
        let mut worst = (0, 0.0);
        for (i, (t, v)) in pts.iter().enumerate().take(b).skip(a + 1) {
            let line = va + (vb - va) * (t.0 as f64 - ta) / (tb - ta).max(1.0);
            let d = (v - line).abs();
            if d > worst.1 {
                worst = (i, d);
            }
        }
        if worst.1 > eps {
            keep[worst.0] = true;
            stack.push((a, worst.0));
            stack.push((worst.0, b));
        }
    }
    pts.iter().zip(keep).filter(|(_, k)| *k).map(|(p, _)| *p).collect()
}

/// Parameter für den Effekt „Stabilisieren“: Ausgleich je Bild als Keyframes und ein Zoom,
/// der die Ränder verdeckt. `smoothing` 0–1: wie ruhig das Ergebnis wird.
pub fn stabilize_params(p: &Project, clip_id: &str, smoothing: f64) -> Result<editor_core::project::PluginParams, String> {
    use editor_core::anim::{Keyframe, Param};
    let tr = trajectory(p, clip_id)?;
    let radius = (4.0 + smoothing.clamp(0.0, 1.0) * 36.0) as isize;
    let n = tr.len() as isize;
    // geglätteter Weg: gleitender Mittelwert (Gauß-gewichtet), an den Enden gespiegelt
    let smooth = |k: usize, sel: fn(&(Time, f64, f64)) -> f64| -> f64 {
        let (mut acc, mut wsum) = (0.0, 0.0);
        for o in -radius..=radius {
            let mut i = k as isize + o;
            if i < 0 {
                i = -i;
            }
            if i >= n {
                i = 2 * (n - 1) - i;
            }
            let i = i.clamp(0, n - 1) as usize;
            let w = (-(o as f64).powi(2) / (2.0 * (radius as f64 / 2.0).powi(2))).exp();
            acc += sel(&tr[i]) * w;
            wsum += w;
        }
        acc / wsum
    };
    let sx: Vec<(Time, f64)> = tr.iter().enumerate().map(|(k, t)| (t.0, t.1 - smooth(k, |x| x.1))).collect();
    let sy: Vec<(Time, f64)> = tr.iter().enumerate().map(|(k, t)| (t.0, t.2 - smooth(k, |x| x.2))).collect();
    let max = sx.iter().chain(&sy).fold(0f64, |m, (_, v)| m.max(v.abs()));
    let zoom = (1.0 + 2.0 * max + 0.01).clamp(1.0, 1.5);
    let curve = |pts: &[(Time, f64)]| {
        let kf: Vec<Keyframe> = simplify(pts, 0.0004).into_iter().map(|(time, value)| Keyframe { time, value: value.clamp(-0.5, 0.5), easing: Default::default() }).collect();
        vec![Param { value: 0.0, keyframes: kf }]
    };
    let mut params = editor_core::project::PluginParams::new();
    params.insert("shift_x".into(), curve(&sx));
    params.insert("shift_y".into(), curve(&sy));
    params.insert("zoom".into(), vec![Param::constant((zoom * 1000.0).round() / 1000.0)]);
    Ok(params)
}

/// Bearbeitung „Stabilisieren“ für einen Clip (ersetzt eine frühere Stabilisierung).
pub fn stabilize_edit(p: &Project, clip_id: &str, smoothing: f64, plugin_version: &str) -> Result<Edit, String> {
    let params = stabilize_params(p, clip_id, smoothing)?;
    Ok(Edit::AddEffectAnimated { clip_id: clip_id.into(), plugin_id: STABILIZE.into(), plugin_version: plugin_version.into(), params })
}

/// Clip stabilisieren (blockiert: analysiert jedes Bild).
pub fn stabilize(host: &crate::Host, clip_id: &str, smoothing: f64) -> Result<Edit, String> {
    let version = host.plugins.registry.read().unwrap().get(STABILIZE).map(|p| p.manifest.version.clone()).ok_or("Effekt „Stabilisieren“ fehlt")?;
    stabilize_edit(&host.editor.project(), clip_id, smoothing, &version)
}

/// Plugin-ID des Effekts „Stabilisieren“.
pub const STABILIZE: &str = "meldori.stabilize";

#[cfg(test)]
mod tests {
    use super::*;
    use editor_core::project::Edit;
    use editor_media::probe::probe;

    fn media(name: &str) -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../test-media").join(name)
    }

    fn project_with(name: &str, n: usize) -> (Project, Vec<String>) {
        let mut p = Project::new();
        let id = p.add_media(media(name), probe(&media(name)).unwrap()).id.clone();
        let mut ids = vec![];
        for k in 0..n {
            use editor_core::project::TrackKind;
            let kind = if p.media(&id).unwrap().info.video.is_some() { TrackKind::Video } else { TrackKind::Audio };
            let tr = match p.timeline.tracks.iter().find(|t| t.kind == kind && t.clips.is_empty()) {
                Some(t) => t.id.clone(),
                None => {
                    p.apply(&Edit::AddTrack { kind }).unwrap();
                    p.timeline.tracks.iter().rev().find(|t| t.kind == kind && t.clips.is_empty()).unwrap().id.clone()
                }
            };
            let _ = k;
            p.apply(&Edit::AddClip { track_id: tr.clone(), media_id: id.clone(), start: Time::ZERO, source_in: None, source_out: None }).unwrap();
            ids.push(p.timeline.tracks.iter().find(|t| t.id == tr).unwrap().clips[0].id.clone());
        }
        (p, ids)
    }

    #[test]
    fn finds_scene_cuts() {
        let (p, ids) = project_with("scenes_6s.mp4", 1);
        let cuts = scene_cuts(&p, &ids[0], 0.5).unwrap();
        let s: Vec<f64> = cuts.iter().map(|t| t.as_seconds_f64()).collect();
        assert_eq!(s.len(), 2, "{s:?}");
        assert!((s[0] - 2.0).abs() < 0.05 && (s[1] - 4.0).abs() < 0.05, "{s:?}");
        let (e, n) = scene_split_edit(&p, &ids, 0.5).unwrap();
        let mut p2 = p.clone();
        p2.apply(&e.unwrap()).unwrap();
        assert_eq!(n, 2);
        assert_eq!(p2.timeline.tracks.iter().map(|t| t.clips.len()).sum::<usize>(), 3);
    }

    #[test]
    fn detects_tempo_and_beats() {
        let (p, ids) = project_with("beats_120.wav", 1);
        let b = beats(&p, &ids[0]).unwrap();
        assert!((b.bpm - 120.0).abs() < 1.5, "{}", b.bpm);
        let first = b.times[0].as_seconds_f64();
        assert!((first - 0.1).abs() < 0.03, "erster Schlag {first}");
        assert!((15..=17).contains(&b.times.len()), "{}", b.times.len());
    }

    #[test]
    fn syncs_two_recordings_by_sound() {
        let (mut p, ids) = project_with("speech_bursts.wav", 2);
        // zweite Aufnahme beginnt 1,3 s später im Material, liegt aber auch bei 0
        let c = p.timeline.clip(&ids[1]).unwrap().clone();
        p.apply(&Edit::TrimClip { clip_id: ids[1].clone(), start: Time::ZERO, source_in: c.source_in + Time::from_seconds_f64(1.3), source_out: c.source_out }).unwrap();
        let (e, moved) = sync_edit(&p, &ids[0], &ids[1..]).unwrap();
        assert!((moved[0].1 - 1.3).abs() < 0.02, "{moved:?}");
        p.apply(&e).unwrap();
        let s = p.timeline.clip(&ids[1]).unwrap().start.as_seconds_f64();
        assert!((s - 1.3).abs() < 0.02, "{s}");
    }

    #[test]
    fn measures_camera_shake_and_builds_stabilizer() {
        let (p, ids) = project_with("shaky_4s.mp4", 1);
        let tr = trajectory(&p, &ids[0]).unwrap();
        // Bekannte Bewegung: Ausschnitt x = 40 + 20·sin(13t) von 400 px → Inhalt wandert entgegen
        let mut err: f64 = 0.0;
        for (t, x, y) in &tr {
            let s = t.as_seconds_f64();
            let ex = -(20.0 * (13.0 * s).sin()) / 320.0;
            let ey = -(15.0 * (17.0 * s + 1.0).sin() - 15.0 * 1f64.sin()) / 180.0;
            err = err.max((x - ex).abs()).max((y - ey).abs());
        }
        assert!(err < 0.03, "Abweichung {err}");
        let params = stabilize_params(&p, &ids[0], 0.5).unwrap();
        let kx = &params["shift_x"][0].keyframes;
        assert!(kx.len() > 10 && kx.len() <= tr.len(), "{}", kx.len());
        let zoom = params["zoom"][0].value;
        assert!(zoom > 1.05 && zoom < 1.5, "{zoom}");
        let mut p2 = p.clone();
        p2.apply(&stabilize_edit(&p, &ids[0], 0.5, "1.0.0").unwrap()).unwrap();
        p2.apply(&stabilize_edit(&p, &ids[0], 0.8, "1.0.0").unwrap()).unwrap();
        assert_eq!(p2.timeline.clip(&ids[0]).unwrap().effects.len(), 1, "ersetzt statt doppelt");
    }

    #[test]
    fn stabilized_render_shakes_less() {
        use editor_plugins::{Origin, Registry, builtin_dir_in_repo};
        use std::sync::{Arc, RwLock};
        let (p, ids) = project_with("shaky_4s.mp4", 1);
        let plugins: editor_media::timeline::SharedPlugins = Arc::new(RwLock::new(Registry::load(&[(builtin_dir_in_repo(), Origin::Builtin)])));
        let mut stab = p.clone();
        stab.apply(&stabilize_edit(&p, &ids[0], 1.0, "1.0.0").unwrap()).unwrap();
        // Bewegung zwischen aufeinanderfolgenden Bildern, aufsummiert
        let shake = |proj: &Project| -> f64 {
            use editor_media::source::VideoSource;
            let shared = Arc::new(RwLock::new(Arc::new(proj.clone())));
            let mut v = editor_media::timeline::TimelineVideo::with_size(shared, plugins.clone(), 320, 180);
            let mut prev: Option<Gray> = None;
            let mut sum = 0.0;
            let mut f = v.seek(Time::from_seconds_f64(10.0 / 30.0)).unwrap();
            for _ in 0..40 {
                let fr = f.take().unwrap();
                let g = Gray::from_rgba(&fr.rgba, fr.width, fr.height, 192, 108);
                if let Some(pg) = &prev {
                    let (dx, dy) = motion(pg, &g);
                    sum += dx.abs() + dy.abs();
                }
                prev = Some(g);
                f = v.next_frame().unwrap();
            }
            sum
        };
        let (raw, calm) = (shake(&p), shake(&stab));
        assert!(calm < raw * 0.4, "vorher {raw:.1}, nachher {calm:.1}");
    }
}
