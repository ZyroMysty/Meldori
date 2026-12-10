//! Bedienelemente im Meldori-Look (wie die CSS-Regeln für `button`, Reiter, Regler).

use crate::theme::{self, ACCENT, BG, BORDER, BUTTON, TEXT};
use egui::{
    Align2, Color32, CornerRadius, FontId, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2,
    pos2, vec2,
};

#[derive(Clone, Copy, PartialEq)]
pub enum Look {
    /// Standardknopf: #2d2650, Rand, Ecken 8
    Normal,
    /// Hauptaktion (Exportieren): Akzentfarbe, dunkle fette Schrift
    Primary,
    /// Reiter in der Seitenleiste (ohne Hintergrund; aktiv mit Rand)
    Tab { active: bool },
    /// Umschalter, der an ist (Akzent-Rand und -Schrift)
    On,
}

pub struct Btn {
    text: String,
    font: FontId,
    pad: Vec2,
    look: Look,
    enabled: bool,
    min_width: f32,
    tooltip: Option<String>,
}

impl Btn {
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            font: theme::font(14.0),
            pad: vec2(12.0, 5.0),
            look: Look::Normal,
            enabled: true,
            min_width: 0.0,
            tooltip: None,
        }
    }
    /// Kleiner Knopf (Timeline-Leiste: 12 px, Polster 3×10)
    pub fn small(text: impl Into<String>) -> Self {
        Self::new(text).font(theme::font(12.0)).pad(10.0, 3.0)
    }
    pub fn font(mut self, f: FontId) -> Self {
        self.font = f;
        self
    }
    pub fn pad(mut self, x: f32, y: f32) -> Self {
        self.pad = vec2(x, y);
        self
    }
    pub fn look(mut self, l: Look) -> Self {
        self.look = l;
        self
    }
    pub fn enabled(mut self, e: bool) -> Self {
        self.enabled = e;
        self
    }
    pub fn min_width(mut self, w: f32) -> Self {
        self.min_width = w;
        self
    }
    pub fn tooltip(mut self, t: impl Into<String>) -> Self {
        self.tooltip = Some(t.into());
        self
    }

    pub fn show(self, ui: &mut Ui) -> Response {
        let font = if self.look == Look::Primary {
            theme::semibold(self.font.size)
        } else {
            self.font.clone()
        };
        let galley = ui.painter().layout_no_wrap(self.text.clone(), font, TEXT);
        // Zeilenhöhe wie im Browser (normal ≈ 1,33 × Schriftgröße)
        let line = (self.font.size * 1.33).round();
        let size = vec2(
            (galley.size().x + 2.0 * (self.pad.x + 1.0)).max(self.min_width),
            line + 2.0 * (self.pad.y + 1.0),
        );
        let sense = if self.enabled {
            Sense::click()
        } else {
            Sense::hover()
        };
        let (rect, resp) = ui.allocate_exact_size(size, sense);
        let hover = ui.ctx().animate_bool_with_time(resp.id, resp.hovered() && self.enabled, 0.12);
        paint_button_anim(ui, rect, &self.text, &self.font, self.look, self.enabled, hover);
        if resp.hovered() && self.enabled {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        match self.tooltip {
            Some(t) if !t.is_empty() => resp.on_hover_text(t),
            _ => resp,
        }
    }
}

/// Zeichnet einen Knopf in `rect` (auch für selbst gezeichnete Bereiche).
pub fn paint_button(
    ui: &Ui,
    rect: Rect,
    text: &str,
    font: &FontId,
    look: Look,
    enabled: bool,
    hovered: bool,
) {
    paint_button_anim(ui, rect, text, font, look, enabled, if hovered && enabled { 1.0 } else { 0.0 });
}

/// Mischfarbe zwischen `a` und `b` (t = 0 … 1).
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_premultiplied(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()), l(a.a(), b.a()))
}

/// Wie `paint_button`, mit Hover-Anteil 0 … 1 (für weiche Übergänge).
pub fn paint_button_anim(ui: &Ui, rect: Rect, text: &str, font: &FontId, look: Look, enabled: bool, hover: f32) {
    let p = ui.painter();
    let (fill, stroke, color, font) = match look {
        Look::Normal => (mix(BUTTON, theme::CARD_HOVER, hover), mix(BORDER, ACCENT, hover), TEXT, font.clone()),
        Look::Primary => {
            let f = mix(ACCENT, Color32::from_rgb(0xbf, 0xa8, 0xff), hover);
            (f, f, BG, theme::semibold(font.size))
        }
        Look::Tab { active: true } => (BUTTON, ACCENT, TEXT, font.clone()),
        Look::Tab { active: false } => (Color32::TRANSPARENT, mix(Color32::TRANSPARENT, ACCENT, hover), TEXT, font.clone()),
        Look::On => (BUTTON, ACCENT, ACCENT, font.clone()),
    };
    let alpha = if enabled { 1.0 } else { 0.5 };
    p.rect(
        rect,
        CornerRadius::same(8),
        fill.gamma_multiply(alpha),
        Stroke::new(1.0, stroke.gamma_multiply(alpha)),
        StrokeKind::Inside,
    );
    p.text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        font,
        color.gamma_multiply(alpha),
    );
}

/// Runder Abspielknopf (38 px, Akzentfarbe).
pub fn play_button(ui: &mut Ui, playing: bool, enabled: bool) -> Response {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(vec2(38.0, 38.0), sense);
    let alpha = if enabled { 1.0 } else { 0.5 };
    let p = ui.painter();
    p.circle_filled(rect.center(), 19.0, ACCENT.gamma_multiply(alpha));
    let c = rect.center();
    let col = BG.gamma_multiply(alpha);
    if playing {
        for dx in [-3.5, 3.5] {
            p.rect_filled(
                Rect::from_center_size(pos2(c.x + dx, c.y), vec2(3.5, 12.0)),
                CornerRadius::same(1),
                col,
            );
        }
    } else {
        p.add(egui::Shape::convex_polygon(
            vec![
                pos2(c.x - 4.0, c.y - 7.0),
                pos2(c.x + 7.0, c.y),
                pos2(c.x - 4.0, c.y + 7.0),
            ],
            col,
            Stroke::NONE,
        ));
    }
    if resp.hovered() && enabled {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

/// Schieberegler wie `<input type=range>` mit `accent-color`: dünne Spur, runder Griff.
/// Gibt den neuen Wert zurück, solange gezogen wird.
pub fn range(
    ui: &mut Ui,
    value: f64,
    max: f64,
    width: f32,
    enabled: bool,
) -> (Response, Option<f64>) {
    let (rect, resp) = ui.allocate_exact_size(
        vec2(width, 20.0),
        if enabled {
            Sense::click_and_drag()
        } else {
            Sense::hover()
        },
    );
    let p = ui.painter();
    let y = rect.center().y;
    let frac = if max > 0.0 {
        (value / max).clamp(0.0, 1.0) as f32
    } else {
        0.0
    };
    let x = rect.left() + 8.0 + frac * (rect.width() - 16.0);
    let track = Rect::from_min_max(
        pos2(rect.left() + 2.0, y - 2.0),
        pos2(rect.right() - 2.0, y + 2.0),
    );
    p.rect(
        track,
        CornerRadius::same(2),
        Color32::from_rgb(0x6f, 0x6a, 0x7d),
        Stroke::NONE,
        StrokeKind::Inside,
    );
    p.rect_filled(
        Rect::from_min_max(track.min, pos2(x, track.max.y)),
        CornerRadius::same(2),
        ACCENT,
    );
    p.circle_filled(pos2(x, y), 8.0, ACCENT);
    let mut out = None;
    if enabled
        && (resp.dragged() || resp.clicked() || resp.drag_started())
        && let Some(pos) = resp.interact_pointer_pos()
    {
        let f = ((pos.x - rect.left() - 8.0) / (rect.width() - 16.0)).clamp(0.0, 1.0) as f64;
        out = Some(f * max);
    }
    (resp, out)
}

/// Text auf eine Breite kürzen (…), wie `text-overflow: ellipsis`.
pub fn ellipsize(ui: &Ui, text: &str, font: &FontId, max_w: f32) -> String {
    let width = |s: &str| {
        ui.painter()
            .layout_no_wrap(s.to_string(), font.clone(), TEXT)
            .size()
            .x
    };
    if width(text) <= max_w {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    let (mut lo, mut hi) = (0, chars.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let s: String = chars[..mid].iter().collect::<String>() + "…";
        if width(&s) <= max_w {
            lo = mid
        } else {
            hi = mid - 1
        }
    }
    chars[..lo].iter().collect::<String>() + "…"
}

/// Zeit wie `formatTime` (m:ss.cc bzw. h:mm:ss.cc).
pub fn format_time(s: f64) -> String {
    let sign = if s < 0.0 { "-" } else { "" };
    let s = s.abs();
    let h = (s / 3600.0).floor() as i64;
    let m = ((s % 3600.0) / 60.0).floor() as i64;
    let sec = format!("{:05.2}", s % 60.0);
    if h > 0 {
        format!("{sign}{h}:{m:02}:{sec}")
    } else {
        format!("{sign}{m}:{sec}")
    }
}

/// Schieberegler von `min` bis `max` (wie `<input type=range>`). Gibt beim Ziehen den neuen Wert zurück.
pub fn slider(ui: &mut Ui, value: f64, min: f64, max: f64, width: f32) -> (Response, Option<f64>) {
    let span = (max - min).max(1e-9);
    let (resp, v) = range(ui, value - min, span, width, true);
    (resp, v.map(|x| x + min))
}

/// Kleines Zahlenfeld (Consolas 12, dunkel), z. B. im Profi-Modus. Gibt den neuen Wert zurück.
pub fn number(ui: &mut Ui, value: f64, step: f64, width: f32) -> Option<f64> {
    let mut v = value;
    let r = ui.add_sized(
        [width, 20.0],
        egui::DragValue::new(&mut v).speed(step).max_decimals(2),
    );
    (r.changed() && v != value).then_some(v)
}

/// Kleiner Knopf (12 px, Polster 2×9), optional „an“ (wie `.row button.on`).
pub fn toggle(ui: &mut Ui, text: &str, on: bool) -> Response {
    Btn::new(text)
        .font(theme::font(12.0))
        .pad(8.0, 1.0)
        .look(if on { Look::On } else { Look::Normal })
        .show(ui)
}

/// Auswahlfeld; gibt den neu gewählten Index zurück.
pub fn select(
    ui: &mut Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    selected: usize,
    options: &[String],
    width: f32,
) -> Option<usize> {
    let mut sel = selected;
    egui::ComboBox::from_id_salt(id)
        .width(width)
        .selected_text(
            egui::RichText::new(options.get(selected).cloned().unwrap_or_default())
                .font(theme::font(12.0)),
        )
        .show_ui(ui, |ui| {
            for (i, o) in options.iter().enumerate() {
                ui.selectable_value(&mut sel, i, egui::RichText::new(o).font(theme::font(12.0)));
            }
        });
    (sel != selected).then_some(sel)
}

/// Farbknopf (RGB 0–1). Gibt die neue Farbe zurück.
pub fn color(ui: &mut Ui, rgb: [f64; 3]) -> Option<[f64; 3]> {
    let mut c = [
        (rgb[0] * 255.0).round() as u8,
        (rgb[1] * 255.0).round() as u8,
        (rgb[2] * 255.0).round() as u8,
    ];
    let before = c;
    ui.color_edit_button_srgb(&mut c);
    (c != before).then(|| c.map(|v| v as f64 / 255.0))
}
