//! Vorschau: Bild direkt aus dem Player (ohne WebView), Abspielleiste und Griffe im Bild
//! (wie Preview.svelte und PreviewHandles.svelte): Ebene anklicken und verschieben, an den
//! Ecken skalieren, oben drehen, im Zuschnitt-Modus an den Kanten zuschneiden.

use crate::app::MeldoriApp;
use crate::i18n::t;
use crate::menu::{Item, Menu};
use crate::theme::{self, BAD, BG, BORDER, CREAM, MUTED, PANEL};
use crate::widgets::{Look, format_time, play_button, range};
use editor_core::project::{Edit, ParamName};
use editor_core::time::Time;
use editor_host::settings::{AppSettings, PreviewQuality};
use editor_media::timeline::{FrameGeometry, LayerGeometry};
use egui::{
    Align2, Color32, CornerRadius, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, Ui, pos2, vec2,
};
use std::time::Instant;

type Pt = [f32; 2];

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Move,
    Scale,
    Rotate,
    /// links, oben, rechts, unten
    Crop(usize),
}

struct HandleDrag {
    mode: Mode,
    clip: String,
    /// Startpunkt (Leinwandpixel)
    start: Pt,
    layer: LayerGeometry,
    x0: f64,
    y0: f64,
    scale0: f64,
    rot0: f64,
    group: String,
}

pub struct Preview {
    tex: Option<egui::TextureHandle>,
    size: [usize; 2],
    scrubbing: bool,
    drag: Option<HandleDrag>,
    groups: u64,
    geo: FrameGeometry,
    fps: (u32, Instant, u32),
    guides: (Option<f32>, Option<f32>),
    readout: Option<(String, Pos2)>,
    scope_tex: Option<egui::TextureHandle>,
}

impl Default for Preview {
    fn default() -> Self {
        Self {
            tex: None,
            size: [960, 540],
            scrubbing: false,
            drag: None,
            groups: 0,
            geo: FrameGeometry::default(),
            fps: (0, Instant::now(), 0),
            guides: (None, None),
            readout: None,
            scope_tex: None,
        }
    }
}

fn quad_point(c: &[Pt; 4], u: f32, v: f32) -> Pt {
    let top = [
        c[0][0] + (c[1][0] - c[0][0]) * u,
        c[0][1] + (c[1][1] - c[0][1]) * u,
    ];
    let bot = [
        c[3][0] + (c[2][0] - c[3][0]) * u,
        c[3][1] + (c[2][1] - c[3][1]) * u,
    ];
    [
        top[0] + (bot[0] - top[0]) * v,
        top[1] + (bot[1] - top[1]) * v,
    ]
}

/// Sichtbarer (zugeschnittener) Teil einer Ebene
fn visible_quad(l: &LayerGeometry) -> [Pt; 4] {
    let [a, b, cr, d] = l.crop;
    [
        quad_point(&l.corners, a, b),
        quad_point(&l.corners, 1.0 - cr, b),
        quad_point(&l.corners, 1.0 - cr, 1.0 - d),
        quad_point(&l.corners, a, 1.0 - d),
    ]
}

fn center(q: &[Pt; 4]) -> Pt {
    [(q[0][0] + q[2][0]) / 2.0, (q[0][1] + q[2][1]) / 2.0]
}

fn inside(q: &[Pt; 4], p: Pt) -> bool {
    let mut sign = 0.0f32;
    for i in 0..4 {
        let (a, b) = (q[i], q[(i + 1) % 4]);
        let c = (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]);
        if c != 0.0 {
            if sign != 0.0 && c.signum() != sign {
                return false;
            }
            sign = c.signum();
        }
    }
    true
}

/// Zeitcode hh:mm:ss:bb (Bilder) für den Profi-Modus
fn timecode(sec: f64, fps: f64) -> String {
    let r = fps.round().max(1.0) as i64;
    let total = (sec * fps).round() as i64;
    let (f, s) = (total % r, total / r);
    format!("{:02}:{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60, f)
}

impl Preview {
    pub fn show(&mut self, ui: &mut Ui, app: &mut MeldoriApp) {
        let full = ui.available_rect_before_wrap();
        let controls_h = 58.0;
        let stage = Rect::from_min_max(full.min, pos2(full.max.x, full.max.y - controls_h - 1.0));
        let bar = Rect::from_min_max(pos2(full.min.x, stage.max.y), full.max);
        ui.painter()
            .rect_filled(stage, CornerRadius::ZERO, theme::STAGE);
        ui.painter().rect_filled(bar, CornerRadius::ZERO, PANEL);
        ui.painter()
            .line_segment([bar.left_top(), bar.right_top()], Stroke::new(1.0, BORDER));

        // Neues Bild vom Player holen
        let f = app.host.playback.frame();
        if !self.scrubbing {
            app.playhead = f.position;
        }
        app.playing = f.playing;
        if let Some(frame) = &f.frame
            && let Some(scope) = app.scope.filter(|_| app.settings.pro_mode)
        {
            let s = editor_host::scopes::render(scope, &frame.rgba, frame.width, frame.height);
            let img = egui::ColorImage::from_rgba_unmultiplied([s.width as usize, s.height as usize], &s.rgba);
            match &mut self.scope_tex {
                Some(t) => t.set(img, egui::TextureOptions::LINEAR),
                None => self.scope_tex = Some(ui.ctx().load_texture("scope", img, egui::TextureOptions::LINEAR)),
            }
        }
        if let Some(frame) = f.frame {
            let img = egui::ColorImage::from_rgba_unmultiplied(
                [frame.width as usize, frame.height as usize],
                &frame.rgba,
            );
            self.size = img.resolution();
            match &mut self.tex {
                Some(t) => t.set(img, egui::TextureOptions::LINEAR),
                None => {
                    self.tex = Some(ui.ctx().load_texture(
                        "preview",
                        img,
                        egui::TextureOptions::LINEAR,
                    ))
                }
            }
            self.fps.2 += 1;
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
            p.add(
                egui::epaint::RectShape::filled(img, CornerRadius::same(6), Color32::WHITE)
                    .with_texture(tex.id(), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0))),
            );
        }
        let stage_resp = ui.interact(
            stage,
            ui.scope_id().with("preview-stage"),
            Sense::click_and_drag(),
        );
        // Ganz leeres Projekt: dort steht der Startbildschirm
        let blank = app.view.project.media.is_empty() && app.view.project.timeline.tracks.iter().all(|t| t.clips.is_empty());
        if empty && !blank {
            p.text(
                stage.center(),
                Align2::CENTER_CENTER,
                t("preview.empty"),
                theme::font(14.0),
                MUTED,
            );
        } else {
            self.handles(ui, app, img, stage, &stage_resp);
        }
        if let (Some(_), Some(tex), true, false) = (app.scope, &self.scope_tex, app.settings.pro_mode, empty) {
            let size = tex.resolution_vec2() * if tex.resolution()[0] == tex.resolution()[1] { 1.25 } else { 1.0 };
            // In kleiner Vorschau mitschrumpfen: höchstens ein Drittel der Breite, die Hälfte der Höhe
            let fit = (stage.width() * 0.34 / size.x).min(stage.height() * 0.5 / size.y).min(1.0);
            let size = size * fit;
            let r = Rect::from_min_size(pos2(stage.left() + 12.0, stage.bottom() - 12.0 - size.y), size);
            p.add(egui::epaint::RectShape::filled(r, CornerRadius::same(4), Color32::WHITE).with_texture(tex.id(), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0))));
        }
        if self.fps.0 > 0 {
            p.text(
                pos2(stage.right() - 12.0, stage.top() + 10.0),
                Align2::RIGHT_TOP,
                format!("{} fps", self.fps.0),
                theme::mono(12.0),
                MUTED,
            );
        }
        if stage_resp.secondary_clicked()
            && let Some(pos) = stage_resp.interact_pointer_pos()
        {
            let items = self.stage_menu(app, empty);
            app.menu = Menu::new(ui.ctx(), pos, items);
        }

        // Abspielleiste
        let mut bar_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(bar.shrink2(vec2(16.0, 10.0)))
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        bar_ui.spacing_mut().item_spacing.x = 14.0;
        if play_button(&mut bar_ui, app.playing, !empty).clicked() {
            app.toggle_play();
        }
        let dur = app.duration();
        let fr = app.view.project.settings.frame_rate;
        let fps = fr.num as f64 / fr.den.max(1) as f64;
        let time = if app.settings.pro_mode {
            format!("{} / {}", timecode(app.playhead, fps), timecode(dur, fps))
        } else {
            format!("{} / {}", format_time(app.playhead), format_time(dur))
        };
        bar_ui.label(
            egui::RichText::new(time)
                .font(theme::mono(13.0))
                .color(MUTED),
        );
        let width = bar_ui.available_width();
        let (resp, value) = range(
            &mut bar_ui,
            app.playhead,
            if dur > 0.0 { dur } else { 1.0 },
            width,
            !empty,
        );
        self.scrubbing = resp.dragged();
        if let Some(v) = value {
            app.seek(v);
        }
        ui.allocate_rect(full, Sense::hover());
    }

    /// Rechtsklick ins Bild
    fn stage_menu(&self, app: &MeldoriApp, empty: bool) -> Vec<Item> {
        let mut items = vec![];
        let clip = (app.selection.len() == 1)
            .then(|| app.view.project.timeline.clip(&app.selection[0]).cloned())
            .flatten();
        if let Some(c) = clip {
            let at = Time::from_seconds_f64(app.playhead);
            let set = move |id: &str, pairs: Vec<(ParamName, f64)>| Edit::Batch {
                edits: pairs
                    .into_iter()
                    .map(|(param, value)| Edit::SetParam {
                        clip_id: id.to_string(),
                        param,
                        value,
                        at,
                    })
                    .collect(),
            };
            let id = c.id.clone();
            let crop_id = id.clone();
            items.push(Item::act(t("menu.crop"), move |a| a.crop_clip = Some(crop_id)).icon("✂"));
            let e = set(
                &id,
                vec![
                    (ParamName::X, 0.0),
                    (ParamName::Y, 0.0),
                    (ParamName::Scale, fill_scale(app, &c)),
                ],
            );
            items.push(Item::act(t("menu.fill"), move |a| _ = a.edit(e)).icon("⤢"));
            let e = set(
                &id,
                vec![
                    (ParamName::X, 0.0),
                    (ParamName::Y, 0.0),
                    (ParamName::Scale, 1.0),
                ],
            );
            items.push(Item::act(t("menu.fit"), move |a| _ = a.edit(e)).icon("⊡"));
            let reset: Vec<(ParamName, f64)> = [
                ParamName::X,
                ParamName::Y,
                ParamName::Rotation,
                ParamName::CropLeft,
                ParamName::CropRight,
                ParamName::CropTop,
                ParamName::CropBottom,
            ]
            .iter()
            .map(|n| (*n, 0.0))
            .chain([(ParamName::Scale, 1.0)])
            .collect();
            let e = set(&id, reset);
            items.push(Item::act(t("menu.resetTransform"), move |a| _ = a.edit(e)).icon("↺"));
            items.push(Item::Sep);
        }
        items.push(
            Item::act(
                if app.playing {
                    t("preview.pause")
                } else {
                    t("preview.play")
                },
                |a| a.toggle_play(),
            )
            .icon(if app.playing { "❚❚" } else { "▶" })
            .key("Leertaste")
            .disabled(empty),
        );
        items.push(
            Item::act(t("menu.savePng"), |a| a.save_png())
                .icon("🖼")
                .disabled(empty),
        );
        items.push(Item::Sep);
        let q = app.settings.preview_quality;
        let qs = [
            (PreviewQuality::Full, "full"),
            (PreviewQuality::Half, "half"),
            (PreviewQuality::Quarter, "quarter"),
        ];
        if app.settings.pro_mode {
            let cur = app.scope;
            let mut list = vec![Item::act(t("scope.off"), |a| a.scope = None).checked(cur.is_none())];
            for sc in editor_host::scopes::Scope::ALL {
                list.push(
                    Item::act(t(&format!("scope.{}", sc.key())), move |a| {
                        a.scope = Some(sc);
                        // Bild neu holen, damit das Messbild sofort erscheint
                        let at = a.playhead;
                        a.seek(at);
                    })
                    .checked(cur == Some(sc)),
                );
            }
            items.push(Item::sub(t("scope.title"), list));
        }
        items.push(Item::sub(
            t("settings.preview"),
            qs.iter()
                .map(|(v, k)| {
                    let v = *v;
                    Item::act(t(&format!("settings.preview.{k}")), move |a| {
                        a.save_settings(AppSettings {
                            preview_quality: v,
                            ..a.settings.clone()
                        })
                    })
                    .checked(q == v)
                })
                .collect(),
        ));
        items
    }

    fn handles(
        &mut self,
        ui: &mut Ui,
        app: &mut MeldoriApp,
        img: Rect,
        stage: Rect,
        resp: &egui::Response,
    ) {
        if !app.playing || self.drag.is_some() {
            self.geo = app.host.playback.layers();
        }
        if self.geo.width == 0 || app.playing {
            return;
        }
        let (gw, gh) = (self.geo.width as f32, self.geo.height as f32);
        let k = img.width() / gw; // Bildschirm- pro Leinwandpixel
        let to_screen = |c: Pt| pos2(img.left() + c[0] * k, img.top() + c[1] * k);
        let to_canvas = |p: Pos2| -> Pt { [(p.x - img.left()) / k, (p.y - img.top()) / k] };
        let kproj = gw / app.view.project.settings.width.max(1) as f32; // Leinwand- pro Projektpixel
        let at = Time::from_seconds_f64(app.playhead);
        let selected = (app.selection.len() == 1).then(|| app.selection[0].clone());
        let layer = selected
            .as_ref()
            .and_then(|id| self.geo.layers.iter().find(|l| &l.clip_id == id).cloned());
        let cropping = layer
            .as_ref()
            .is_some_and(|l| app.crop_clip.as_deref() == Some(l.clip_id.as_str()));
        let pro = app.settings.pro_mode;

        // Griffpositionen (Bildschirm)
        let sq = layer.as_ref().map(|l| visible_quad(l).map(to_screen));
        let rot_handle = sq.map(|q| {
            let m = q[0].lerp(q[1], 0.5);
            let c = q[0].lerp(q[2], 0.5);
            let d = (m - c).length().max(1.0);
            (m, m + (m - c) / d * 26.0)
        });
        let edges = sq.map(|q| {
            [
                q[3].lerp(q[0], 0.5),
                q[0].lerp(q[1], 0.5),
                q[1].lerp(q[2], 0.5),
                q[2].lerp(q[3], 0.5),
            ]
        });
        let mode_at = |pos: Pos2| -> Option<Mode> {
            if cropping {
                return edges
                    .and_then(|e| e.iter().position(|m| (*m - pos).abs().max_elem() <= 8.0))
                    .map(Mode::Crop);
            }
            if rot_handle.is_some_and(|(_, r)| r.distance(pos) <= 8.0) {
                return Some(Mode::Rotate);
            }
            if sq.is_some_and(|q| q.iter().any(|c| (*c - pos).abs().max_elem() <= 7.0)) {
                return Some(Mode::Scale);
            }
            None
        };

        // „Fertig“ im Zuschnitt-Modus
        let done_rect = cropping.then(|| {
            let g = ui
                .painter()
                .layout_no_wrap(t("preview.cropDone"), theme::semibold(14.0), BG);
            Rect::from_center_size(
                pos2(stage.center().x, stage.top() + 14.0 + 15.0),
                g.size() + vec2(26.0, 12.0),
            )
        });

        let pointer = resp.interact_pointer_pos().or(resp.hover_pos());
        if resp.drag_started()
            && let Some(pos) = ui.ctx().input(|i| i.pointer.press_origin()).or(pointer)
            && !done_rect.is_some_and(|r| r.contains(pos))
        {
            let cp = to_canvas(pos);
            // Griff des gewählten Clips, sonst oberste Ebene unter dem Zeiger (verschieben)
            let target = match (mode_at(pos), &layer) {
                (Some(m), Some(l)) => Some((m, l.clone())),
                _ => self
                    .geo
                    .layers
                    .iter()
                    .rev()
                    .find(|l| inside(&visible_quad(l), cp))
                    .map(|l| (Mode::Move, l.clone())),
            };
            match target {
                Some((mode, l)) => {
                    if mode == Mode::Move && app.crop_clip.as_ref().is_some_and(|c| *c != l.clip_id)
                    {
                        app.crop_clip = None;
                    }
                    app.selection = vec![l.clip_id.clone()];
                    if let Some(c) = app.view.project.timeline.clip(&l.clip_id) {
                        let st = c.source_time(at);
                        self.groups += 1;
                        self.drag = Some(HandleDrag {
                            mode,
                            clip: l.clip_id.clone(),
                            start: cp,
                            x0: c.props.x.at(st),
                            y0: c.props.y.at(st),
                            scale0: c.props.scale.at(st),
                            rot0: c.props.rotation.at(st),
                            layer: l,
                            group: format!("handles-{}", self.groups),
                        });
                    }
                }
                None => app.crop_clip = None,
            }
        }
        if resp.clicked()
            && let Some(pos) = pointer
        {
            if done_rect.is_some_and(|r| r.contains(pos)) {
                app.crop_clip = None;
            } else {
                let cp = to_canvas(pos);
                match self
                    .geo
                    .layers
                    .iter()
                    .rev()
                    .find(|l| inside(&visible_quad(l), cp))
                {
                    Some(l) => app.selection = vec![l.clip_id.clone()],
                    None => {
                        app.selection.clear();
                        app.crop_clip = None;
                    }
                }
            }
        }
        if resp.dragged()
            && let (Some(d), Some(pos)) = (&self.drag, pointer)
        {
            let p = to_canvas(pos);
            let (alt, shift) = ui.ctx().input(|i| (i.modifiers.alt, i.modifiers.shift));
            let full = d.layer.corners;
            let ctr = center(&full);
            let edits: Vec<(ParamName, f64)> = match d.mode {
                Mode::Move => {
                    let (mut dx, mut dy) = (p[0] - d.start[0], p[1] - d.start[1]);
                    let (mut gv, mut gh2) = (None, None);
                    if !alt {
                        // Magnetisch: Mitte zur Bildmitte, Kanten zu den Bildrändern (6 Bildschirmpixel)
                        let snap = 6.0 / k;
                        let q = visible_quad(&d.layer);
                        let qc = center(&q);
                        let xs: Vec<f32> = q.iter().map(|pt| pt[0] + dx).collect();
                        let ys: Vec<f32> = q.iter().map(|pt| pt[1] + dy).collect();
                        let min = |v: &[f32]| v.iter().copied().fold(f32::MAX, f32::min);
                        let max = |v: &[f32]| v.iter().copied().fold(f32::MIN, f32::max);
                        let best = |cands: [(f32, f32); 3]| {
                            cands
                                .into_iter()
                                .filter(|c| c.0.abs() < snap)
                                .min_by(|a, b| a.0.abs().total_cmp(&b.0.abs()))
                        };
                        if let Some((off, line)) = best([
                            (gw / 2.0 - (qc[0] + dx), gw / 2.0),
                            (-min(&xs), 0.0),
                            (gw - max(&xs), gw),
                        ]) {
                            dx += off;
                            gv = Some(line);
                        }
                        if let Some((off, line)) = best([
                            (gh / 2.0 - (qc[1] + dy), gh / 2.0),
                            (-min(&ys), 0.0),
                            (gh - max(&ys), gh),
                        ]) {
                            dy += off;
                            gh2 = Some(line);
                        }
                    }
                    self.guides = (gv, gh2);
                    let nx = (d.x0 + (dx / kproj) as f64).round();
                    let ny = (d.y0 + (dy / kproj) as f64).round();
                    self.readout = Some((format!("X {nx} · Y {ny} px"), pos));
                    vec![(ParamName::X, nx), (ParamName::Y, ny)]
                }
                Mode::Scale => {
                    let d0 = ((d.start[0] - ctr[0]).hypot(d.start[1] - ctr[1])).max(1.0);
                    let d1 = (p[0] - ctr[0]).hypot(p[1] - ctr[1]);
                    let sc =
                        ((d.scale0 * (d1 / d0) as f64).clamp(0.01, 20.0) * 1000.0).round() / 1000.0;
                    self.readout = Some((format!("{} %", (sc * 100.0).round()), pos));
                    vec![(ParamName::Scale, sc)]
                }
                Mode::Rotate => {
                    let a0 = (d.start[1] - ctr[1]).atan2(d.start[0] - ctr[0]);
                    let a1 = (p[1] - ctr[1]).atan2(p[0] - ctr[0]);
                    let mut r = d.rot0 + ((a1 - a0) as f64).to_degrees();
                    // Einrasten auf 15°-Schritte (mit Umschalt immer)
                    let near = (r / 15.0).round() * 15.0;
                    if shift || (near - r).abs() < 3.0 {
                        r = near;
                    }
                    let r = (r * 10.0).round() / 10.0;
                    self.readout = Some((format!("{r}°"), pos));
                    vec![(ParamName::Rotation, r)]
                }
                Mode::Crop(side) => {
                    // Zeiger auf die Achse des ungeschnittenen Bildes projizieren
                    let ex = [full[1][0] - full[0][0], full[1][1] - full[0][1]];
                    let ey = [full[3][0] - full[0][0], full[3][1] - full[0][1]];
                    let rel = [p[0] - full[0][0], p[1] - full[0][1]];
                    let u = (rel[0] * ex[0] + rel[1] * ex[1]) / (ex[0] * ex[0] + ex[1] * ex[1]);
                    let v = (rel[0] * ey[0] + rel[1] * ey[1]) / (ey[0] * ey[0] + ey[1] * ey[1]);
                    let mut crop = d.layer.crop;
                    let clamp = |x: f32| x.clamp(0.0, 0.95);
                    match side {
                        0 => crop[0] = clamp(u.min(1.0 - crop[2] - 0.02)),
                        2 => crop[2] = clamp((1.0 - u).min(1.0 - crop[0] - 0.02)),
                        1 => crop[1] = clamp(v.min(1.0 - crop[3] - 0.02)),
                        _ => crop[3] = clamp((1.0 - v).min(1.0 - crop[1] - 0.02)),
                    }
                    let names = [
                        ParamName::CropLeft,
                        ParamName::CropTop,
                        ParamName::CropRight,
                        ParamName::CropBottom,
                    ];
                    self.readout = Some((format!("{} %", (crop[side] * 100.0).round()), pos));
                    vec![(names[side], (crop[side] as f64 * 1000.0).round() / 1000.0)]
                }
            };
            let (clip, group) = (d.clip.clone(), d.group.clone());
            let batch = Edit::Batch {
                edits: edits
                    .into_iter()
                    .map(|(param, value)| Edit::SetParam {
                        clip_id: clip.clone(),
                        param,
                        value,
                        at,
                    })
                    .collect(),
            };
            app.edit_grouped(batch, Some(group));
        }
        if resp.drag_stopped() {
            self.drag = None;
            self.guides = (None, None);
            self.readout = None;
        }
        if cropping
            && ui
                .ctx()
                .input(|i| i.key_pressed(egui::Key::Escape) || i.key_pressed(egui::Key::Enter))
        {
            app.crop_clip = None;
        }

        // Zeichnen
        let p = ui.painter_at(stage);
        let dash = |a: Pos2, b: Pos2, s: Stroke, on: f32, off: f32| {
            p.extend(Shape::dashed_line(&[a, b], s, on, off));
        };
        if pro {
            // Sicherheitsrahmen (90 %)
            let r = img.shrink2(img.size() * 0.05);
            let s = Stroke::new(1.0, Color32::from_white_alpha(64));
            for (a, b) in [
                (r.left_top(), r.right_top()),
                (r.right_top(), r.right_bottom()),
                (r.right_bottom(), r.left_bottom()),
                (r.left_bottom(), r.left_top()),
            ] {
                dash(a, b, s, 2.0, 4.0);
            }
        }
        let guide = Stroke::new(1.0, BAD);
        if let Some(v) = self.guides.0 {
            let x = to_screen([v, 0.0]).x;
            dash(pos2(x, img.top()), pos2(x, img.bottom()), guide, 4.0, 3.0);
        }
        if let Some(h) = self.guides.1 {
            let y = to_screen([0.0, h]).y;
            dash(pos2(img.left(), y), pos2(img.right(), y), guide, 4.0, 3.0);
        }
        if let (Some(l), Some(q)) = (&layer, sq) {
            if cropping {
                let fq = l.corners.map(to_screen);
                p.add(Shape::convex_polygon(
                    fq.to_vec(),
                    Color32::from_black_alpha(64),
                    Stroke::NONE,
                ));
                let s = Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 229, 189, 153));
                for i in 0..4 {
                    dash(fq[i], fq[(i + 1) % 4], s, 5.0, 4.0);
                }
                p.add(Shape::closed_line(q.to_vec(), Stroke::new(2.0, BAD)));
                for m in edges.unwrap_or_default() {
                    p.rect(
                        Rect::from_center_size(m, vec2(14.0, 14.0)),
                        CornerRadius::ZERO,
                        BAD,
                        Stroke::new(1.5, BG),
                        StrokeKind::Middle,
                    );
                }
            } else {
                p.add(Shape::closed_line(q.to_vec(), Stroke::new(1.5, CREAM)));
                if let Some((m, r)) = rot_handle {
                    p.line_segment([m, r], Stroke::new(1.0, CREAM));
                    p.circle(r, 6.0, CREAM, Stroke::new(1.5, BG));
                }
                for c in q {
                    p.rect(
                        Rect::from_center_size(c, vec2(12.0, 12.0)),
                        CornerRadius::ZERO,
                        BG,
                        Stroke::new(1.5, CREAM),
                        StrokeKind::Middle,
                    );
                }
            }
        }
        if let (Some((text, pos)), true) = (&self.readout, pro) {
            let g = p.layout_no_wrap(text.clone(), theme::mono(11.0), theme::TEXT);
            let r = Rect::from_min_size(*pos + vec2(14.0, 14.0), g.size() + vec2(12.0, 4.0));
            p.rect(
                r,
                CornerRadius::same(6),
                Color32::from_rgb(0x24, 0x1f, 0x3a),
                Stroke::new(1.0, BORDER),
                StrokeKind::Inside,
            );
            p.galley(r.min + vec2(6.0, 2.0), g, theme::TEXT);
        }
        if let Some(r) = done_rect {
            crate::widgets::paint_button(
                ui,
                r,
                &t("preview.cropDone"),
                &theme::font(14.0),
                Look::Primary,
                true,
                false,
            );
        }

        // Zeiger
        if let Some(pos) = resp.hover_pos() {
            let icon = match self.drag.as_ref().map(|d| d.mode).or_else(|| mode_at(pos)) {
                Some(Mode::Scale) => egui::CursorIcon::ResizeNwSe,
                Some(Mode::Rotate) => egui::CursorIcon::Grab,
                Some(Mode::Crop(_)) => egui::CursorIcon::Move,
                Some(Mode::Move) => egui::CursorIcon::Grabbing,
                None if done_rect.is_some_and(|r| r.contains(pos)) => {
                    egui::CursorIcon::PointingHand
                }
                None if self
                    .geo
                    .layers
                    .iter()
                    .any(|l| inside(&visible_quad(l), to_canvas(pos))) =>
                {
                    egui::CursorIcon::Grab
                }
                None => egui::CursorIcon::Default,
            };
            ui.ctx().set_cursor_icon(icon);
        }
    }
}

/// Größe, bei der der Clip die Leinwand ganz bedeckt (Bild wird zuerst eingepasst, Größe 1).
pub fn fill_scale(app: &MeldoriApp, c: &editor_core::project::Clip) -> f64 {
    let s = &app.view.project.settings;
    let Some(v) = app
        .view
        .project
        .media(&c.media_id)
        .and_then(|m| m.info.video.as_ref())
    else {
        return 1.0;
    };
    let (pw, ph, vw, vh) = (
        s.width as f64,
        s.height as f64,
        v.width as f64,
        v.height as f64,
    );
    let fit = (pw / vw).min(ph / vh);
    (pw / (vw * fit)).max(ph / (vh * fit))
}
