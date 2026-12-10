//! Farben, Schriften und Maße – 1:1 aus `src/app.css` und den Svelte-Komponenten übernommen.

use egui::{Color32, FontData, FontDefinitions, FontFamily, FontId};
use std::sync::Arc;

const fn hex(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

pub const BG: Color32 = hex(0x19152a);
pub const PANEL: Color32 = hex(0x221d38);
pub const BORDER: Color32 = hex(0x352e52);
pub const TEXT: Color32 = hex(0xe8e8ee);
pub const MUTED: Color32 = hex(0x9a9aa8);
pub const ACCENT: Color32 = hex(0xaa8bff);
pub const OK: Color32 = hex(0x34d399);
pub const BAD: Color32 = hex(0xff8ea8);
pub const CREAM: Color32 = hex(0xffe5bd);
/// Knopf-Hintergrund
pub const BUTTON: Color32 = hex(0x2d2650);
/// Eingabefelder, Vorschaubild-Rahmen
pub const INPUT: Color32 = hex(0x120f1f);
pub const CARD_HOVER: Color32 = hex(0x2a2445);
pub const STAGE: Color32 = hex(0x0d0b16);
pub const TIMELINE_BG: Color32 = hex(0x16121f);
pub const CLIP_TEXT: Color32 = hex(0xf4f0ff);

/// rgba(r, g, b, a) wie im CSS
pub fn rgba(r: u8, g: u8, b: u8, a: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(r, g, b, (a * 255.0).round() as u8)
}

pub fn font(size: f32) -> FontId {
    FontId::proportional(size)
}

/// Segoe UI Semibold (CSS `font-weight: 600`)
pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semibold".into()))
}

/// Consolas (Zeiten, Zeitcode)
pub fn mono(size: f32) -> FontId {
    FontId::monospace(size)
}

fn system_font(file: &str) -> Option<Arc<FontData>> {
    let dir = std::env::var_os("WINDIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| "C:\\Windows".into());
    std::fs::read(dir.join("Fonts").join(file))
        .ok()
        .map(|b| Arc::new(FontData::from_owned(b)))
}

/// Segoe UI wie im Browser; Symbole und Emoji aus Segoe UI Symbol/Emoji als Rückfall.
pub fn install(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let mut add = |name: &str, file: &str| {
        if let Some(f) = system_font(file) {
            fonts.font_data.insert(name.into(), f);
            true
        } else {
            false
        }
    };
    let have_ui = add("segoe", "segoeui.ttf");
    let have_sb = add("segoe-sb", "seguisb.ttf");
    let have_mono = add("consolas", "consola.ttf");
    let have_sym = add("segoe-sym", "seguisym.ttf");
    let have_emoji = add("segoe-emoji", "seguiemj.ttf");
    let fallback: Vec<String> = [(have_sym, "segoe-sym"), (have_emoji, "segoe-emoji")]
        .iter()
        .filter(|x| x.0)
        .map(|x| x.1.to_string())
        .collect();
    let builtin_prop = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    let builtin_mono = fonts
        .families
        .get(&FontFamily::Monospace)
        .cloned()
        .unwrap_or_default();

    let mut prop: Vec<String> = vec![];
    if have_ui {
        prop.push("segoe".into());
    }
    prop.extend(fallback.iter().cloned());
    prop.extend(builtin_prop.iter().cloned());
    let mut sb: Vec<String> = vec![];
    if have_sb {
        sb.push("segoe-sb".into());
    }
    sb.extend(prop.iter().cloned());
    let mut mono_f: Vec<String> = vec![];
    if have_mono {
        mono_f.push("consolas".into());
    }
    mono_f.extend(fallback.iter().cloned());
    mono_f.extend(builtin_mono);

    fonts.families.insert(FontFamily::Proportional, prop);
    fonts
        .families
        .insert(FontFamily::Name("semibold".into()), sb);
    fonts.families.insert(FontFamily::Monospace, mono_f);
    ctx.set_fonts(fonts);

    let mut v = egui::Visuals::dark();
    v.panel_fill = PANEL;
    v.window_fill = PANEL;
    v.extreme_bg_color = INPUT;
    v.override_text_color = Some(TEXT);
    v.selection.bg_fill = ACCENT.linear_multiply(0.45);
    v.selection.stroke = egui::Stroke::new(1.0, ACCENT);
    ctx.set_visuals(v);
    ctx.all_styles_mut(|s| {
        s.spacing.item_spacing = egui::vec2(6.0, 6.0);
        s.interaction.tooltip_delay = 0.4;
    });
}
