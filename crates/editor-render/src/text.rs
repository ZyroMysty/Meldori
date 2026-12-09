//! Text setzen und rastern (cosmic-text, Systemschriften).
//!
//! Ergebnis ist ein RGBA-Bild in Leinwandpixeln, das wie jede andere Ebene platziert wird.
//! Für die Schreibmaschinen-Animation wird der ganze Text gesetzt, aber nur der sichtbare Teil
//! gezeichnet – so springt die Position der Buchstaben nicht.

use cosmic_text::{Align, Attrs, Buffer, Color, Family, FontSystem, Metrics, Shaping, Style, SwashCache, Weight};

pub struct TextStyle<'a> {
    pub text: &'a str,
    pub font: &'a str,
    /// Schriftgröße in Pixeln (bereits auf die Leinwand umgerechnet)
    pub size: f32,
    pub color: [u8; 4],
    pub bold: bool,
    pub italic: bool,
    pub align: TextAlignment,
    pub outline_color: [u8; 4],
    pub outline_width: f32,
    /// Alpha 0 = kein Kasten
    pub box_color: [u8; 4],
    /// Nur so viele Zeichen zeichnen (Schreibmaschine); `None` = alle
    pub visible_chars: Option<usize>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TextAlignment {
    Left,
    Center,
    Right,
}

pub struct TextImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

pub struct TextRenderer {
    fonts: FontSystem,
    cache: SwashCache,
}

impl Default for TextRenderer {
    fn default() -> Self {
        Self::new()
    }
}

impl TextRenderer {
    /// Lädt die Systemschriften (dauert beim ersten Mal einen Moment).
    pub fn new() -> Self {
        Self { fonts: FontSystem::new(), cache: SwashCache::new() }
    }

    /// Alle installierten Schriftfamilien, sortiert.
    pub fn families(&self) -> Vec<String> {
        let mut v: Vec<String> = self.fonts.db().faces().filter_map(|f| f.families.first().map(|(n, _)| n.clone())).collect();
        v.sort_by_key(|a| a.to_lowercase());
        v.dedup();
        v
    }

    pub fn render(&mut self, s: &TextStyle) -> TextImage {
        let size = s.size.clamp(1.0, 2000.0);
        let mut buffer = Buffer::new(&mut self.fonts, Metrics::new(size, size * 1.2));
        let family = if s.font.trim().is_empty() { Family::SansSerif } else { Family::Name(s.font) };
        let base = Attrs::new()
            .family(family)
            .weight(if s.bold { Weight::BOLD } else { Weight::NORMAL })
            .style(if s.italic { Style::Italic } else { Style::Normal });
        let align = match s.align {
            TextAlignment::Left => Align::Left,
            TextAlignment::Center => Align::Center,
            TextAlignment::Right => Align::Right,
        };
        // Byte-Grenze des sichtbaren Teils (Schreibmaschine)
        let split = s.visible_chars.map_or(s.text.len(), |n| s.text.char_indices().nth(n).map_or(s.text.len(), |(i, _)| i));
        let set = |buffer: &mut Buffer, fonts: &mut FontSystem| {
            buffer.set_text(s.text, &base, Shaping::Advanced, Some(align));
            buffer.shape_until_scroll(fonts, false);
        };
        buffer.set_size(None, None);
        set(&mut buffer, &mut self.fonts);
        let (mut w, mut h) = (0f32, 0f32);
        for run in buffer.layout_runs() {
            w = w.max(run.line_w);
            h = h.max(run.line_top + run.line_height);
        }
        // Mit fester Breite noch einmal setzen, damit die Ausrichtung mehrzeilig greift
        buffer.set_size(Some(w.max(1.0)), None);
        set(&mut buffer, &mut self.fonts);

        let outline = s.outline_width.max(0.0);
        let pad = outline.ceil() + if s.box_color[3] > 0 { size * 0.3 } else { 2.0 };
        let (iw, ih) = ((w + pad * 2.0).ceil().max(2.0) as u32, (h + pad * 2.0).ceil().max(2.0) as u32);
        // Text zuerst auf eine leere Ebene, Kasten erst am Ende darunter
        let mut rgba = vec![0u8; (iw * ih * 4) as usize];
        let mut draw = |buffer: &mut Buffer, fonts: &mut FontSystem, cache: &mut SwashCache, color: [u8; 4], dx: f32, dy: f32| {
            let c = Color::rgba(color[0], color[1], color[2], color[3]);
            buffer.draw(fonts, cache, c, |x, y, gw, gh, col| {
                if col.a() == 0 {
                    return;
                }
                let paint = [color[0], color[1], color[2], (col.a() as u32 * color[3] as u32 / 255) as u8];
                for yy in 0..gh as i32 {
                    for xx in 0..gw as i32 {
                        let px = (x + xx) as f32 + pad + dx;
                        let py = (y + yy) as f32 + pad + dy;
                        if px < 0.0 || py < 0.0 || px >= iw as f32 || py >= ih as f32 {
                            continue;
                        }
                        let i = ((py as u32 * iw + px as u32) * 4) as usize;
                        blend(&mut rgba[i..i + 4], paint);
                    }
                }
            });
        };
        if outline > 0.0 && s.outline_color[3] > 0 {
            let steps = 16;
            for k in 0..steps {
                let a = k as f32 / steps as f32 * std::f32::consts::TAU;
                draw(&mut buffer, &mut self.fonts, &mut self.cache, s.outline_color, a.cos() * outline, a.sin() * outline);
            }
        }
        draw(&mut buffer, &mut self.fonts, &mut self.cache, s.color, 0.0, 0.0);

        // Schreibmaschine: Glyphen hinter der Grenze (samt Umriss) wieder entfernen
        if split < s.text.len() {
            let line_starts: Vec<usize> = std::iter::once(0).chain(s.text.match_indices('\n').map(|(i, _)| i + 1)).collect();
            for run in buffer.layout_runs() {
                let offset = line_starts.get(run.line_i).copied().unwrap_or(0);
                for g in run.glyphs.iter().filter(|g| offset + g.start >= split) {
                    let x0 = (g.x + pad - outline - 1.0).floor().max(0.0) as u32;
                    let x1 = ((g.x + g.w + pad + outline + 1.0).ceil() as u32).min(iw);
                    let y0 = (run.line_top + pad - outline - 1.0).floor().max(0.0) as u32;
                    let y1 = ((run.line_top + run.line_height + pad + outline + 1.0).ceil() as u32).min(ih);
                    for y in y0..y1 {
                        for x in x0..x1 {
                            let i = ((y * iw + x) * 4) as usize;
                            rgba[i..i + 4].fill(0);
                        }
                    }
                }
            }
        }

        if s.box_color[3] > 0 {
            let mut boxed: Vec<u8> = s.box_color.iter().copied().cycle().take(rgba.len()).collect();
            for (d, src) in boxed.chunks_exact_mut(4).zip(rgba.chunks_exact(4)) {
                blend(d, [src[0], src[1], src[2], src[3]]);
            }
            rgba = boxed;
        }
        TextImage { width: iw, height: ih, rgba }
    }
}

/// „Über“-Mischung mit gerader (nicht vormultiplizierter) Deckkraft.
fn blend(dst: &mut [u8], src: [u8; 4]) {
    let sa = src[3] as f32 / 255.0;
    if sa <= 0.0 {
        return;
    }
    let da = dst[3] as f32 / 255.0;
    let out_a = sa + da * (1.0 - sa);
    for c in 0..3 {
        let v = (src[c] as f32 * sa + dst[c] as f32 * da * (1.0 - sa)) / out_a.max(1e-6);
        dst[c] = v.round().clamp(0.0, 255.0) as u8;
    }
    dst[3] = (out_a * 255.0).round() as u8;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn style(text: &str) -> TextStyle<'_> {
        TextStyle {
            text,
            font: "Segoe UI",
            size: 48.0,
            color: [255, 255, 255, 255],
            bold: false,
            italic: false,
            align: TextAlignment::Center,
            outline_color: [0, 0, 0, 255],
            outline_width: 0.0,
            box_color: [0, 0, 0, 0],
            visible_chars: None,
        }
    }

    fn count(img: &TextImage, f: impl Fn(&[u8]) -> bool) -> usize {
        img.rgba.chunks_exact(4).filter(|p| f(p)).count()
    }

    #[test]
    fn renders_text_with_umlauts_and_lines() {
        let mut r = TextRenderer::new();
        assert!(r.families().iter().any(|f| f == "Segoe UI"), "Systemschriften geladen");
        let one = r.render(&style("Größe"));
        assert!(one.width > 80 && one.height > 40, "{}×{}", one.width, one.height);
        assert!(count(&one, |p| p[3] > 200 && p[0] > 200) > 200, "weiße Buchstaben");
        let two = r.render(&style("Zeile eins\nZwei"));
        assert!(two.height > one.height * 3 / 2, "zwei Zeilen");
        let bold = r.render(&TextStyle { bold: true, ..style("Größe") });
        assert!(count(&bold, |p| p[3] > 200) > count(&one, |p| p[3] > 200), "fett hat mehr Fläche");
    }

    #[test]
    fn typewriter_keeps_size_and_hides_rest() {
        let mut r = TextRenderer::new();
        let full = r.render(&style("Schreibmaschine"));
        let none = r.render(&TextStyle { visible_chars: Some(0), ..style("Schreibmaschine") });
        let half = r.render(&TextStyle { visible_chars: Some(7), ..style("Schreibmaschine") });
        assert_eq!((none.width, none.height), (full.width, full.height));
        assert_eq!(count(&none, |p| p[3] > 0), 0);
        let (h, f) = (count(&half, |p| p[3] > 128), count(&full, |p| p[3] > 128));
        assert!(h > f / 4 && h < f, "{h} von {f}");
    }

    #[test]
    fn outline_and_box() {
        let mut r = TextRenderer::new();
        let outlined = r.render(&TextStyle { outline_width: 3.0, ..style("A") });
        assert!(count(&outlined, |p| p[3] > 200 && p[0] < 30) > 50, "schwarzer Umriss");
        let boxed = r.render(&TextStyle { box_color: [255, 0, 0, 255], ..style("A") });
        assert_eq!(&boxed.rgba[0..4], &[255, 0, 0, 255], "Kasten in der Ecke");
    }
}
