//! Kurveneditor (Profi): Verlauf einer animierten Eigenschaft als Kurve. Keyframes ziehen
//! (Zeit und Wert), Doppelklick fügt einen hinzu, Rechtsklick wählt den Verlauf oder löscht.

use crate::app::MeldoriApp;
use crate::i18n::t;
use crate::inspector::{EASINGS, easing_label};
use crate::theme::{self, ACCENT, BAD, BORDER, CREAM, INPUT, MUTED, PANEL, TEXT};
use crate::widgets::{Btn, Look};
use crate::widgets::select;
use editor_core::anim::Keyframe;
use editor_core::project::{Clip, Edit, ParamName};
use editor_core::time::Time;
use egui::{Align2, Pos2, Rect, Sense, Stroke, Ui, pos2, vec2};

fn label(p: ParamName) -> String {
    t(match p {
        ParamName::X => "inspector.x",
        ParamName::Y => "inspector.y",
        ParamName::Scale => "inspector.scale",
        ParamName::Rotation => "inspector.rotation",
        ParamName::Opacity => "inspector.opacity",
        ParamName::Volume => "inspector.volume",
        ParamName::CropLeft => "inspector.cropL",
        ParamName::CropRight => "inspector.cropR",
        ParamName::CropTop => "inspector.cropT",
        ParamName::CropBottom => "inspector.cropB",
    })
}

/// Anzeige-Faktor (Prozent-Eigenschaften ×100).
fn factor(p: ParamName) -> f64 {
    match p {
        ParamName::X | ParamName::Y | ParamName::Rotation => 1.0,
        _ => 100.0,
    }
}

/// Fenster zeigen, solange `app.curve` gesetzt ist.
pub fn window(ctx: &egui::Context, app: &mut MeldoriApp) {
    let Some((clip_id, param)) = app.curve.clone() else { return };
    let Some(c) = app.view.project.timeline.clip(&clip_id).cloned() else {
        app.curve = None;
        return;
    };
    let mut open = true;
    let screen = ctx.content_rect();
    egui::Window::new(t("curve.title"))
        .id(egui::Id::unique("curve-editor"))
        .title_bar(false)
        .frame(egui::Frame::new().fill(PANEL).stroke(Stroke::new(1.0, BORDER)).corner_radius(14).inner_margin(egui::Margin::symmetric(16, 12)))
        .default_pos(pos2(screen.center().x - 330.0, screen.center().y - 200.0))
        .default_size([660.0, 300.0])
        .min_size([380.0, 220.0])
        .resizable(true)
        .collapsible(false)
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(t("curve.title")).font(theme::semibold(15.0)).color(TEXT));
                ui.add_space(8.0);
                let opts: Vec<String> = ParamName::ALL.iter().map(|p| label(*p)).collect();
                let cur = ParamName::ALL.iter().position(|p| *p == param).unwrap_or(0);
                if let Some(i) = select(ui, ("curve-param", &clip_id), cur, &opts, 130.0) {
                    app.curve = Some((clip_id.clone(), ParamName::ALL[i]));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if Btn::new("✕").look(Look::Tab { active: false }).show(ui).on_hover_text(t("common.close")).clicked() {
                        open = false;
                    }
                });
            });
            ui.add(egui::Label::new(egui::RichText::new(t("curve.hint")).font(theme::font(11.0)).color(MUTED)).wrap());
            graph(ui, app, &c, param);
        });
    if !open {
        app.curve = None;
    }
}

fn graph(ui: &mut Ui, app: &mut MeldoriApp, c: &Clip, param: ParamName) {
    let size = vec2(ui.available_width(), ui.available_height().max(160.0));
    let (rect, bg) = ui.allocate_exact_size(size, Sense::click());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 4.0, INPUT);
    let inner = rect.shrink2(vec2(36.0, 14.0));
    let p = c.props.get(param);
    let f = factor(param);
    let (lo_r, hi_r) = param.range();
    // Wertebereich: Keyframes und Kurve, etwas Luft
    let (t0, t1) = (c.start.as_seconds_f64(), c.end().as_seconds_f64().max(c.start.as_seconds_f64() + 0.01));
    let sample = |tl: f64| p.at(c.source_time(Time::from_seconds_f64(tl)));
    let mut lo = f64::MAX;
    let mut hi = f64::MIN;
    for i in 0..=64 {
        let v = sample(t0 + (t1 - t0) * i as f64 / 64.0);
        lo = lo.min(v);
        hi = hi.max(v);
    }
    for k in &p.keyframes {
        lo = lo.min(k.value);
        hi = hi.max(k.value);
    }
    let pad = ((hi - lo) * 0.15).max(0.05 * (hi.abs().max(1.0 / f)));
    let (lo, hi) = ((lo - pad).max(lo_r), (hi + pad).min(hi_r));
    let x_of = |tl: f64| inner.left() + ((tl - t0) / (t1 - t0)) as f32 * inner.width();
    let y_of = |v: f64| inner.bottom() - ((v - lo) / (hi - lo).max(1e-9)) as f32 * inner.height();
    let tl_at = |x: f32| t0 + ((x - inner.left()) / inner.width()).clamp(0.0, 1.0) as f64 * (t1 - t0);
    let v_at = |y: f32| (lo + ((inner.bottom() - y) / inner.height()) as f64 * (hi - lo)).clamp(lo_r, hi_r);

    // Raster mit Beschriftung
    for i in 0..=4 {
        let v = lo + (hi - lo) * i as f64 / 4.0;
        let y = y_of(v);
        painter.line_segment([pos2(inner.left(), y), pos2(inner.right(), y)], Stroke::new(1.0, BORDER));
        painter.text(pos2(rect.left() + 4.0, y), Align2::LEFT_CENTER, format!("{:.0}", v * f), theme::font(10.0), MUTED);
    }
    // Abspielkopf
    if (t0..=t1).contains(&app.playhead) {
        let x = x_of(app.playhead);
        painter.line_segment([pos2(x, rect.top()), pos2(x, rect.bottom())], Stroke::new(1.5, BAD));
    }
    // Kurve
    let n = (inner.width() / 2.0).max(16.0) as usize;
    let pts: Vec<Pos2> = (0..=n).map(|i| {
        let tl = t0 + (t1 - t0) * i as f64 / n as f64;
        pos2(x_of(tl), y_of(sample(tl)))
    }).collect();
    painter.add(egui::Shape::line(pts, Stroke::new(2.0, ACCENT)));

    // Keyframes
    let drag_id = egui::Id::unique(("curve-drag", &c.id, param as u8));
    let mut change: Option<(Vec<Keyframe>, bool)> = None; // (neue Liste, Ziehen?)
    let keys = p.keyframes.clone();
    let min_gap = Time::from_seconds_f64(1.0 / 120.0);
    for (i, k) in keys.iter().enumerate() {
        let pos = pos2(x_of(c.timeline_time(k.time).as_seconds_f64()), y_of(k.value));
        let hit = Rect::from_center_size(pos, vec2(14.0, 14.0));
        let resp = ui.interact(hit, egui::Id::unique(("curve-kf", &c.id, param as u8, i)), Sense::click_and_drag());
        let hot = resp.hovered() || resp.dragged();
        painter.circle_filled(pos, if hot { 6.0 } else { 4.5 }, if hot { CREAM } else { TEXT });
        if resp.dragged()
            && let Some(m) = resp.interact_pointer_pos()
        {
            let mut v = keys.clone();
            let src = c.source_time(Time::from_seconds_f64(tl_at(m.x)));
            let lo_t = if i > 0 { keys[i - 1].time + min_gap } else { Time(i64::MIN / 4) };
            let hi_t = if i + 1 < keys.len() { keys[i + 1].time - min_gap } else { Time(i64::MAX / 4) };
            // Umschalt: nur den Wert ändern
            if !ui.input(|x| x.modifiers.shift) {
                v[i].time = src.max(lo_t).min(hi_t);
            }
            v[i].value = v_at(m.y);
            change = Some((v, true));
            let txt = format!("{:.1}", v_at(m.y) * f);
            painter.text(pos + vec2(0.0, -12.0), Align2::CENTER_BOTTOM, txt, theme::font(11.0), CREAM);
        }
        if resp.drag_started() {
            ui.data_mut(|d| *d.get_temp_mut_or_default::<u64>(drag_id) += 1);
        }
        resp.context_menu(|ui| {
            for e in EASINGS {
                let on = k.easing == e;
                if ui.selectable_label(on, t(&format!("easing.{}", easing_label(e)))).clicked() {
                    let mut v = keys.clone();
                    v[i].easing = e;
                    change = Some((v, false));
                    ui.close();
                }
            }
            ui.separator();
            if ui.button(t("curve.delete")).clicked() {
                let mut v = keys.clone();
                v.remove(i);
                change = Some((v, false));
                ui.close();
            }
        });
    }
    // Doppelklick: neuer Keyframe an dieser Stelle
    if bg.double_clicked()
        && let Some(m) = bg.interact_pointer_pos()
    {
        let src = c.source_time(Time::from_seconds_f64(tl_at(m.x)));
        let mut v = keys.clone();
        if !v.iter().any(|k| (k.time - src).0.abs() < min_gap.0) {
            v.push(Keyframe { time: src, value: v_at(m.y), easing: Default::default() });
            v.sort_by_key(|k| k.time);
            change = Some((v, false));
        }
    } else if bg.clicked()
        && let Some(m) = bg.interact_pointer_pos()
    {
        app.seek(tl_at(m.x));
    }
    if keys.is_empty() {
        painter.text(inner.center(), Align2::CENTER_CENTER, t("curve.empty"), theme::font(12.0), MUTED);
    }
    if let Some((keyframes, dragging)) = change {
        let e = Edit::SetCurve { clip_id: c.id.clone(), param, keyframes };
        if dragging {
            let n = ui.data(|d| d.get_temp::<u64>(drag_id).unwrap_or(0));
            app.edit_grouped(e, Some(format!("curve-{}-{}-{n}", c.id, param as u8)));
        } else {
            app.edit(e);
        }
    }
}
