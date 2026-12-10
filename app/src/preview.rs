//! Vorschau: Bild direkt aus dem Player (ohne Umweg über eine WebView), Abspielleiste und
//! Griffe zum Verschieben und Skalieren im Bild.

use crate::app::MeldoriApp;
use crate::i18n::t;
use crate::theme::{self, ACCENT, BORDER, CREAM, MUTED, PANEL};
use crate::widgets::{format_time, play_button, range};
use editor_core::project::{Edit, ParamName};
use editor_core::time::Time;
use editor_media::timeline::FrameGeometry;
use egui::{Align2, Color32, CornerRadius, Pos2, Rect, Sense, Stroke, Ui, pos2, vec2};
use std::time::Instant;

enum HandleDrag {
    Move { clip: String, start: Pos2, x0: f64, y0: f64, group: String },
    Scale { clip: String, center: Pos2, d0: f32, s0: f64, group: String },
}

pub struct Preview {
    tex: Option<egui::TextureHandle>,
    size: [usize; 2],
    scrubbing: bool,
    drag: Option<HandleDrag>,
    groups: u64,
    geo: FrameGeometry,
    /// Messung (MELDORI_PERF): Bilder und Bearbeitungen während eines Griff-Ziehens
    perf: Option<(Instant, u32, u32, f64)>,
    fps: (u32, Instant, u32),
}

impl Default for Preview {
    fn default() -> Self {
        Self { tex: None, size: [960, 540], scrubbing: false, drag: None, groups: 0, geo: FrameGeometry::default(), perf: None, fps: (0, Instant::now(), 0) }
    }
}

/// Punkt im (konvexen) Viereck?
fn inside(q: &[Pos2; 4], p: Pos2) -> bool {
    let mut sign = 0.0f32;
    for i in 0..4 {
        let (a, b) = (q[i], q[(i + 1) % 4]);
        let c = (b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x);
        if c.abs() < 1e-6 {
            continue;
        }
        if sign == 0.0 {
            sign = c.signum();
        } else if c.signum() != sign {
            return false;
        }
    }
    true
}

impl Preview {
    pub fn show(&mut self, ui: &mut Ui, app: &mut MeldoriApp) {
        let full = ui.available_rect_before_wrap();
        let controls_h = 58.0;
        let stage = Rect::from_min_max(full.min, pos2(full.max.x, full.max.y - controls_h - 1.0));
        let bar = Rect::from_min_max(pos2(full.min.x, stage.max.y), full.max);
        ui.painter().rect_filled(stage, CornerRadius::ZERO, theme::STAGE);
        ui.painter().rect_filled(bar, CornerRadius::ZERO, PANEL);
        ui.painter().line_segment([bar.left_top(), bar.right_top()], Stroke::new(1.0, BORDER));

        // Neues Bild vom Player holen
        let f = app.host.playback.frame();
        if !self.scrubbing {
            app.playhead = f.position;
        }
        app.playing = f.playing;
        if let Some(frame) = f.frame {
            let img = egui::ColorImage::from_rgba_unmultiplied([frame.width as usize, frame.height as usize], &frame.rgba);
            self.size = img.size();
            match &mut self.tex {
                Some(t) => t.set(img, egui::TextureOptions::LINEAR),
                None => self.tex = Some(ui.ctx().load_texture("preview", img, egui::TextureOptions::LINEAR)),
            }
            self.fps.2 += 1;
            if let Some(p) = &mut self.perf {
                p.1 += 1;
            }
        }
        if self.fps.1.elapsed().as_secs_f32() >= 1.0 {
            self.fps = (if app.playing { self.fps.2 } else { 0 }, Instant::now(), 0);
        }

        // Bild ins Feld einpassen (Rand 12 px)
        let empty = app.duration() <= 0.0;
        let area = stage.shrink(12.0);
        let [w, h] = self.size.map(|v| v as f32);
        let k = (area.width() / w).min(area.height() / h);
        let img = Rect::from_center_size(area.center(), vec2(w * k, h * k));
        let p = ui.painter_at(stage);
        p.rect_filled(img, CornerRadius::same(6), Color32::BLACK);
        if let Some(tex) = &self.tex
            && !empty
        {
            p.add(egui::epaint::RectShape::filled(img, CornerRadius::same(6), Color32::WHITE).with_texture(tex.id(), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0))));
        }
        if empty {
            p.text(stage.center(), Align2::CENTER_CENTER, t("preview.empty"), theme::font(14.0), MUTED);
        } else {
            self.handles(ui, app, img, stage);
        }
        if self.fps.0 > 0 {
            p.text(pos2(stage.right() - 12.0, stage.top() + 10.0), Align2::RIGHT_TOP, format!("{} fps", self.fps.0), theme::mono(12.0), MUTED);
        }

        // Abspielleiste
        let mut bar_ui = ui.new_child(egui::UiBuilder::new().max_rect(bar.shrink2(vec2(16.0, 10.0))).layout(egui::Layout::left_to_right(egui::Align::Center)));
        bar_ui.spacing_mut().item_spacing.x = 14.0;
        if play_button(&mut bar_ui, app.playing, !empty).clicked() {
            app.toggle_play();
        }
        let dur = app.duration();
        bar_ui.label(egui::RichText::new(format!("{} / {}", format_time(app.playhead), format_time(dur))).font(theme::mono(13.0)).color(MUTED));
        let width = bar_ui.available_width();
        let (resp, value) = range(&mut bar_ui, app.playhead, if dur > 0.0 { dur } else { 1.0 }, width, !empty);
        self.scrubbing = resp.dragged();
        if let Some(v) = value {
            app.seek(v);
        }
        ui.allocate_rect(full, Sense::hover());
    }

    /// Griffe: Ebene anklicken (auswählen), ziehen (verschieben), Ecke ziehen (skalieren).
    fn handles(&mut self, ui: &mut Ui, app: &mut MeldoriApp, img: Rect, stage: Rect) {
        if !app.playing || self.drag.is_some() {
            self.geo = app.host.playback.layers();
        }
        if self.geo.width == 0 {
            return;
        }
        let k = img.width() / self.geo.width as f32;
        let to_screen = |c: [f32; 2]| pos2(img.left() + c[0] * k, img.top() + c[1] * k);
        let quads: Vec<(String, [Pos2; 4])> = self.geo.layers.iter().map(|l| (l.clip_id.clone(), l.corners.map(to_screen))).collect();
        let selected = app.selection.first().cloned();
        let sel_quad = selected.as_ref().and_then(|id| quads.iter().find(|q| &q.0 == id).map(|q| q.1));

        let resp = ui.interact(stage, ui.scope_id().with("preview-handles"), Sense::click_and_drag());
        let pointer = resp.interact_pointer_pos().or(resp.hover_pos());
        // Projektpixel je Bildschirmpixel
        let proj_per_px = app.view.project.settings.width as f64 / img.width() as f64;
        let at = Time::from_seconds_f64(app.playhead);

        if resp.drag_started()
            && let Some(pos) = ui.ctx().input(|i| i.pointer.press_origin()).or(pointer)
        {
            let corner = sel_quad.and_then(|q| q.iter().any(|c| c.distance(pos) <= 9.0).then_some(q));
            if let (Some(q), Some(id)) = (corner, selected.clone()) {
                let center = pos2(q.iter().map(|c| c.x).sum::<f32>() / 4.0, q.iter().map(|c| c.y).sum::<f32>() / 4.0);
                if let Some(c) = app.view.project.timeline.clip(&id) {
                    self.groups += 1;
                    let st = c.source_time(at);
                    self.drag = Some(HandleDrag::Scale { clip: id, center, d0: center.distance(pos).max(1.0), s0: c.props.scale.at(st), group: format!("pv-{}", self.groups) });
                }
            } else if let Some((id, _)) = quads.iter().rev().find(|(_, q)| inside(q, pos)) {
                app.selection = vec![id.clone()];
                if let Some(c) = app.view.project.timeline.clip(id) {
                    self.groups += 1;
                    let st = c.source_time(at);
                    self.drag = Some(HandleDrag::Move { clip: id.clone(), start: pos, x0: c.props.x.at(st), y0: c.props.y.at(st), group: format!("pv-{}", self.groups) });
                }
            }
        }
        if resp.clicked()
            && let Some(pos) = pointer
        {
            match quads.iter().rev().find(|(_, q)| inside(q, pos)) {
                Some((id, _)) => app.selection = vec![id.clone()],
                None => app.selection.clear(),
            }
        }
        if resp.dragged()
            && let (Some(d), Some(pos)) = (&self.drag, pointer)
        {
            let edits = match d {
                HandleDrag::Move { clip, start, x0, y0, group } => {
                    let dx = (pos.x - start.x) as f64 * proj_per_px;
                    let dy = (pos.y - start.y) as f64 * proj_per_px;
                    (vec![(clip.clone(), ParamName::X, (x0 + dx).round()), (clip.clone(), ParamName::Y, (y0 + dy).round())], group.clone())
                }
                HandleDrag::Scale { clip, center, d0, s0, group } => {
                    let s = (s0 * (center.distance(pos) / d0) as f64).clamp(0.01, 20.0);
                    (vec![(clip.clone(), ParamName::Scale, (s * 1000.0).round() / 1000.0)], group.clone())
                }
            };
            let (list, group) = edits;
            let batch = Edit::Batch { edits: list.into_iter().map(|(clip_id, param, value)| Edit::SetParam { clip_id, param, value, at }).collect() };
            let t0 = Instant::now();
            app.edit_grouped(batch, Some(group));
            let p = self.perf.get_or_insert((Instant::now(), 0, 0, 0.0));
            p.2 += 1;
            p.3 = p.3.max(t0.elapsed().as_secs_f64() * 1000.0);
        }
        if resp.drag_stopped() {
            self.drag = None;
            if let Some((t0, frames, edits, worst)) = self.perf.take()
                && std::env::var_os("MELDORI_PERF").is_some()
            {
                let s = t0.elapsed().as_secs_f64();
                println!("PERF Griff: {:.2} s, {} Bilder ({:.0}/s), {} Bearbeitungen ({:.0}/s), längste Bearbeitung {:.1} ms", s, frames, frames as f64 / s, edits, edits as f64 / s, worst);
            }
        }

        // Rahmen der Auswahl mit Eckgriffen
        let p = ui.painter_at(stage);
        if let Some(q) = sel_quad {
            p.add(egui::Shape::closed_line(q.to_vec(), Stroke::new(1.5, ACCENT)));
            for c in q {
                let r = Rect::from_center_size(c, vec2(9.0, 9.0));
                p.rect(r, CornerRadius::same(2), CREAM, Stroke::new(1.0, theme::BG), egui::StrokeKind::Inside);
            }
        }
        if let Some(pos) = resp.hover_pos() {
            let on_corner = sel_quad.is_some_and(|q| q.iter().any(|c| c.distance(pos) <= 9.0));
            let on_layer = quads.iter().any(|(_, q)| inside(q, pos));
            ui.ctx().set_cursor_icon(if on_corner || matches!(self.drag, Some(HandleDrag::Scale { .. })) {
                egui::CursorIcon::ResizeNwSe
            } else if self.drag.is_some() {
                egui::CursorIcon::Grabbing
            } else if on_layer {
                egui::CursorIcon::Grab
            } else {
                egui::CursorIcon::Default
            });
        }
    }
}
