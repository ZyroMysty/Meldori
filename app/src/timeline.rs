//! Timeline: wie die bisherige Canvas-Timeline gezeichnet (gleiche Maße und Farben).
//! Ziehen und Trimmen wird nur angezeigt; erst beim Loslassen geht eine Bearbeitung an den Kern.

use crate::app::{Dragged, MeldoriApp};
use crate::i18n::t;
use crate::menu::{Item, Menu};
use crate::overview::{PEAKS_PER_SECOND, frame_index};
use crate::theme::{self, BAD, BORDER, CLIP_TEXT, CREAM, MUTED, TIMELINE_BG, rgba};
use crate::widgets::{Btn, format_time};
use editor_core::project::{Clip, Edit, Generator, MediaAsset, ParamName, Track, TrackKind};
use editor_core::time::{TICKS_PER_SECOND, Time};
use egui::{
    Align2, Color32, CornerRadius, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, Ui, pos2, vec2,
};

pub const HEADER_W: f32 = 56.0;
pub const RULER_H: f32 = 26.0;
pub const TRACK_H: f32 = 58.0;
const EDGE: f32 = 7.0;
const FADE_GRIP: f32 = 7.0;
const SNAP_PX: f32 = 8.0;
const T: f64 = TICKS_PER_SECOND as f64;

#[derive(Clone)]
enum Drag {
    Scrub,
    Move {
        clip: Clip,
        ti: usize,
        grab: i64,
        start: i64,
        moved: bool,
    },
    Trim {
        left: bool,
        clip: Clip,
        ti: usize,
        start: i64,
        source_in: i64,
        source_out: i64,
    },
    /// Lautstärke-Linie im Clip ziehen (Profi, Tonspuren). `at` = Timeline-Zeit des Griffs.
    Volume {
        clip: Clip,
        at: i64,
        value: f64,
        keyframe: bool,
    },
    Fade {
        clip: Clip,
        fade_in_side: bool,
        fade_in: i64,
        fade_out: i64,
    },
}

#[derive(Clone, Copy)]
pub struct DropHint {
    ti: usize,
    start: i64,
    len: i64,
}

pub struct Timeline {
    pub px_per_sec: f32,
    pub scroll_sec: f32,
    scroll_y: f32,
    drag: Option<Drag>,
    pub drop_hint: Option<DropHint>,
    /// Zeichenfläche (Bildschirm) und Höhe des Inhalts
    canvas: Rect,
    /// Größter Anteil der Fensterhöhe für die Spuren (an der Oberkante ziehbar)
    height_frac: f32,
}

impl Default for Timeline {
    fn default() -> Self {
        Self {
            px_per_sec: 60.0,
            scroll_sec: 0.0,
            scroll_y: 0.0,
            drag: None,
            drop_hint: None,
            canvas: Rect::NOTHING,
            height_frac: 0.4,
        }
    }
}

fn clip_color(c: &Clip, kind: TrackKind, missing: bool) -> Color32 {
    let hex = |v: u32| Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8);
    if missing {
        hex(0x5a2433)
    } else {
        match &c.generator {
            Some(Generator::Text(_)) => hex(0xa0487a),
            Some(_) => hex(0x3d6f8f),
            None if kind == TrackKind::Video => hex(0x6b55b8),
            None => hex(0x2f7a63),
        }
    }
}

pub(crate) fn track_label(tracks: &[Track], ti: usize) -> String {
    let tr = &tracks[ti];
    let n = match tr.kind {
        TrackKind::Video => tracks[ti..]
            .iter()
            .filter(|x| x.kind == TrackKind::Video)
            .count(),
        TrackKind::Audio => tracks[..=ti]
            .iter()
            .filter(|x| x.kind == TrackKind::Audio)
            .count(),
    };
    format!(
        "{}{n}",
        if tr.kind == TrackKind::Video {
            "V"
        } else {
            "A"
        }
    )
}

impl Timeline {
    pub fn contains(&self, p: Pos2) -> bool {
        self.canvas.contains(p)
    }

    // -------------------------------------------------------- Umrechnung

    /// Marker unter dem Zeiger (nur im Lineal, ±6 px).
    fn marker_at(&self, app: &MeldoriApp, p: Pos2) -> Option<editor_core::project::Marker> {
        if p.y >= self.canvas.top() + RULER_H {
            return None;
        }
        app.view.project.timeline.markers.iter().filter(|m| !m.beat).find(|m| (self.x_of(m.time.0) - p.x).abs() <= 6.0).cloned()
    }

    fn x_of(&self, ticks: i64) -> f32 {
        self.canvas.left()
            + HEADER_W
            + ((ticks as f64 / T) as f32 - self.scroll_sec) * self.px_per_sec
    }
    fn ticks_at(&self, x: f32) -> i64 {
        ((((x - self.canvas.left() - HEADER_W) / self.px_per_sec + self.scroll_sec) as f64) * T)
            .round()
            .max(0.0) as i64
    }
    fn top(&self) -> f32 {
        self.canvas.top() - self.scroll_y
    }
    fn track_at(&self, y: f32) -> i64 {
        ((y - self.top() - RULER_H) / TRACK_H).floor() as i64
    }

    // -------------------------------------------------------- Einrasten

    fn snap(&self, app: &MeldoriApp, value: i64, exclude: Option<&str>) -> i64 {
        if !app.snap_on && app.settings.pro_mode {
            return value;
        }
        let tol = (SNAP_PX / self.px_per_sec) as f64 * T;
        let mut pts = vec![0, (app.playhead * T) as i64];
        pts.extend(app.view.project.timeline.markers.iter().map(|m| m.time.0));
        for tr in &app.view.project.timeline.tracks {
            for c in &tr.clips {
                if Some(c.id.as_str()) != exclude {
                    pts.push(c.start.0);
                    pts.push(c.end().0);
                }
            }
        }
        let (mut best, mut dist) = (value, tol);
        for p in pts {
            let d = (p - value).abs() as f64;
            if d < dist {
                best = p;
                dist = d;
            }
        }
        best
    }

    fn snap_clip(&self, app: &MeldoriApp, start: i64, len: i64, exclude: Option<&str>) -> i64 {
        let a = self.snap(app, start, exclude);
        let b = self.snap(app, start + len, exclude) - len;
        (if (a - start).abs() <= (b - start).abs() {
            a
        } else {
            b
        })
        .max(0)
    }

    // -------------------------------------------------------- Treffer

    fn fade_hit(&self, tracks: &[Track], p: Pos2) -> Option<(Clip, bool)> {
        let ti = self.track_at(p.y);
        let tr = tracks.get(usize::try_from(ti).ok()?)?;
        if p.x < self.canvas.left() + HEADER_W {
            return None;
        }
        let top = self.top() + RULER_H + ti as f32 * TRACK_H + 4.0;
        if p.y < top || p.y > top + 12.0 {
            return None;
        }
        for c in &tr.clips {
            let (x0, x1) = (self.x_of(c.start.0), self.x_of(c.end().0));
            if x1 - x0 <= 36.0 {
                continue;
            }
            let gi = x0 + ((c.fade_in.0 as f64 / T) as f32 * self.px_per_sec).max(5.0);
            let go = x1 - ((c.fade_out.0 as f64 / T) as f32 * self.px_per_sec).max(5.0);
            if (p.x - gi).abs() <= FADE_GRIP {
                return Some((c.clone(), true));
            }
            if (p.x - go).abs() <= FADE_GRIP {
                return Some((c.clone(), false));
            }
        }
        None
    }

    /// Clip unter dem Zeiger: (Clip, Spur, Kante links/rechts)
    /// Höhe der Lautstärke-Linie (0–200 %) im Clip-Rechteck.
    fn volume_y(top: f32, h: f32, v: f64) -> f32 {
        top + h - 3.0 - (v / 2.0).clamp(0.0, 1.0) as f32 * (h - 6.0)
    }

    /// Liegt `p` auf der Lautstärke-Linie eines Clips einer Tonspur?
    fn volume_hit(&self, tracks: &[Track], p: Pos2) -> Option<Clip> {
        let ti = usize::try_from(self.track_at(p.y)).ok()?;
        let tr = tracks.get(ti).filter(|t| t.kind == TrackKind::Audio)?;
        let top = self.top() + RULER_H + ti as f32 * TRACK_H + 4.0;
        let at = Time(self.ticks_at(p.x));
        let c = tr.clips.iter().find(|c| at > c.start && at < c.end())?;
        let ly = Self::volume_y(top, TRACK_H - 8.0, c.prop_at(ParamName::Volume, at));
        ((p.y - ly).abs() <= 4.0).then(|| c.clone())
    }

    fn hit(&self, tracks: &[Track], p: Pos2) -> Option<(Clip, usize, Option<bool>)> {
        let ti = usize::try_from(self.track_at(p.y)).ok()?;
        let tr = tracks.get(ti)?;
        if p.x < self.canvas.left() + HEADER_W {
            return None;
        }
        for c in &tr.clips {
            let (x0, x1) = (self.x_of(c.start.0), self.x_of(c.end().0));
            if p.x >= x0 - 2.0 && p.x <= x1 + 2.0 {
                let edge = if p.x - x0 < EDGE {
                    Some(true)
                } else if x1 - p.x < EDGE {
                    Some(false)
                } else {
                    None
                };
                return Some((c.clone(), ti, edge));
            }
        }
        None
    }

    // -------------------------------------------------------- Anzeige

    pub fn show(&mut self, ui: &mut Ui, app: &mut MeldoriApp, win_h: f32) {
        // Trennkante zur Vorschau: nach oben ziehen = mehr Platz für Spuren
        let top = ui.max_rect().top();
        let edge = Rect::from_min_max(pos2(ui.max_rect().left(), top - 3.0), pos2(ui.max_rect().right(), top + 3.0));
        let er = ui.interact(edge, egui::Id::unique("timeline-split"), Sense::drag());
        if er.hovered() || er.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
        }
        if er.dragged() {
            self.height_frac = (self.height_frac - er.drag_delta().y / win_h.max(1.0)).clamp(0.2, 0.7);
        }
        if er.double_clicked() {
            self.height_frac = 0.4;
        }
        // Leiste
        egui::Frame::new()
            .inner_margin(egui::Margin::symmetric(10, 6))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if Btn::small(t("timeline.addVideo")).show(ui).clicked() {
                        app.edit(Edit::AddTrack {
                            kind: TrackKind::Video,
                        });
                    }
                    if Btn::small(t("timeline.addAudio")).show(ui).clicked() {
                        app.edit(Edit::AddTrack {
                            kind: TrackKind::Audio,
                        });
                    }
                    if Btn::small(t("timeline.removeEmpty")).show(ui).clicked() {
                        remove_empty_tracks(app);
                    }
                    if app.settings.pro_mode {
                        let look = if app.snap_on {
                            crate::widgets::Look::On
                        } else {
                            crate::widgets::Look::Normal
                        };
                        if Btn::small(format!("🧲 {}", t("timeline.snap")))
                            .look(look)
                            .tooltip(t("timeline.snap"))
                            .show(ui)
                            .clicked()
                        {
                            app.snap_on = !app.snap_on;
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if Btn::small("+").min_width(28.0).show(ui).clicked() {
                            self.zoom(1.25);
                        }
                        if Btn::small("−").min_width(28.0).show(ui).clicked() {
                            self.zoom(0.8);
                        }
                    });
                });
            });
        let tracks = app.view.project.timeline.tracks.clone();
        let content_h = RULER_H + tracks.len() as f32 * TRACK_H + 8.0;
        let view_h = content_h.min((win_h * self.height_frac).floor());
        let width = ui.available_width();
        let (rect, resp) =
            ui.allocate_exact_size(vec2(width, view_h + 1.0), Sense::click_and_drag());
        ui.painter().line_segment(
            [rect.left_top(), rect.right_top()],
            Stroke::new(1.0, BORDER),
        );
        self.canvas = Rect::from_min_max(pos2(rect.left(), rect.top() + 1.0), rect.max);
        self.scroll_y = self.scroll_y.clamp(0.0, (content_h - view_h).max(0.0));

        self.input(ui, app, &resp, &tracks);
        // Abspielkopf beim Abspielen im Blick behalten
        let px = self.x_of((app.playhead * T) as i64);
        if app.playing && px > self.canvas.right() - 40.0 {
            self.scroll_sec = app.playhead as f32 - 2.0;
        }
        self.draw(ui, app, &tracks, content_h);
        if tracks.iter().all(|tr| tr.clips.is_empty()) {
            ui.painter().text(
                pos2(self.canvas.left() + 72.0, self.canvas.top() + 52.0),
                Align2::LEFT_TOP,
                t("timeline.empty"),
                theme::font(13.0),
                MUTED,
            );
        }
    }

    pub fn zoom(&mut self, factor: f32) {
        self.px_per_sec = (self.px_per_sec * factor).clamp(4.0, 800.0);
    }

    fn input(
        &mut self,
        ui: &mut Ui,
        app: &mut MeldoriApp,
        resp: &egui::Response,
        tracks: &[Track],
    ) {
        let ctx = ui.ctx().clone();
        // Rad: waagerecht blättern, Strg+Rad: zoomen um den Zeiger
        if let Some(hp) = resp.hover_pos() {
            let (scroll, zoom) = ctx.input(|i| (i.smooth_scroll_delta, i.zoom_delta()));
            if zoom != 1.0 {
                let anchor = self.ticks_at(hp.x) as f64 / T;
                self.px_per_sec = (self.px_per_sec * zoom).clamp(4.0, 800.0);
                self.scroll_sec = (anchor as f32
                    - (hp.x - self.canvas.left() - HEADER_W) / self.px_per_sec)
                    .max(0.0);
            } else if scroll != egui::Vec2::ZERO {
                let d = if scroll.x != 0.0 { scroll.x } else { scroll.y };
                self.scroll_sec = (self.scroll_sec - d / self.px_per_sec * 0.8).max(0.0);
            }
        }

        // Ziehen aus der Seitenleiste: Markierung
        if let Some(d) = &app.dragged {
            let pos = ctx
                .input(|i| i.pointer.latest_pos())
                .filter(|p| self.canvas.contains(*p));
            self.drop_hint = pos.and_then(|p| self.hint_for(app, tracks, d, p));
        }

        let pointer = resp.interact_pointer_pos();
        if resp.drag_started() || (resp.clicked() && self.drag.is_none()) {
            // Wo gedrückt wurde (der Ziehbeginn wird erst nach ein paar Pixeln gemeldet)
            if let Some(p) = ctx.input(|i| i.pointer.press_origin()).or(pointer) {
                self.press(app, tracks, p, ctx.input(|i| i.modifiers));
            }
        }
        if let (Some(p), Some(_)) = (pointer, &self.drag)
            && (resp.dragged() || resp.drag_started())
        {
            self.moved(app, tracks, p);
        }
        if resp.drag_stopped() || resp.clicked() {
            let mods = resp.ctx.input(|i| i.modifiers);
            self.release(app, tracks, mods);
        }
        if resp.secondary_clicked()
            && let Some(p) = pointer.or(resp.hover_pos())
        {
            let items = self.context_menu(app, tracks, p);
            app.menu = Menu::new(&ctx, p, items);
        }

        // Zeiger
        if let Some(hp) = resp.hover_pos()
            && self.drag.is_none()
            && hp.y >= self.top() + RULER_H
        {
            let icon = if self.fade_hit(tracks, hp).is_some() {
                egui::CursorIcon::ResizeColumn
            } else {
                match self.hit(tracks, hp) {
                    Some((_, _, Some(_))) => egui::CursorIcon::ResizeHorizontal,
                    Some(_) => egui::CursorIcon::Grab,
                    None => egui::CursorIcon::Default,
                }
            };
            ctx.set_cursor_icon(icon);
        } else if matches!(self.drag, Some(Drag::Move { .. })) {
            ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
        }
    }

    fn press(&mut self, app: &mut MeldoriApp, tracks: &[Track], p: Pos2, mods: egui::Modifiers) {
        if p.y < self.canvas.top() + RULER_H {
            // Klick auf einen Marker springt genau dorthin
            if let Some(m) = self.marker_at(app, p) {
                app.seek(m.time.as_seconds_f64());
                return;
            }
            self.drag = Some(Drag::Scrub);
            app.seek(self.ticks_at(p.x) as f64 / T);
            return;
        }
        if let Some((c, fade_in_side)) = self.fade_hit(tracks, p) {
            app.selection = vec![c.id.clone()];
            self.drag = Some(Drag::Fade {
                fade_in: c.fade_in.0,
                fade_out: c.fade_out.0,
                clip: c,
                fade_in_side,
            });
            return;
        }
        if app.settings.pro_mode
            && let Some(c) = self.volume_hit(tracks, p)
        {
            app.selection = vec![c.id.clone()];
            let at = self.ticks_at(p.x);
            self.drag = Some(Drag::Volume {
                value: c.prop_at(ParamName::Volume, Time(at)),
                keyframe: mods.command || !c.props.volume.keyframes.is_empty(),
                clip: c,
                at,
            });
            return;
        }
        let Some((c, ti, edge)) = self.hit(tracks, p) else {
            app.selection.clear();
            return;
        };
        if mods.shift || mods.ctrl {
            if let Some(i) = app.selection.iter().position(|s| *s == c.id) {
                app.selection.remove(i);
            } else {
                app.selection.push(c.id.clone());
            }
        } else if !app.selection.contains(&c.id) {
            app.selection = vec![c.id.clone()];
        }
        self.drag = Some(match edge {
            Some(left) => Drag::Trim {
                left,
                start: c.start.0,
                source_in: c.source_in.0,
                source_out: c.source_out.0,
                clip: c,
                ti,
            },
            None => Drag::Move {
                grab: self.ticks_at(p.x) - c.start.0,
                start: c.start.0,
                clip: c,
                ti,
                moved: false,
            },
        });
    }

    fn moved(&mut self, app: &mut MeldoriApp, tracks: &[Track], p: Pos2) {
        let at = self.ticks_at(p.x);
        let frame = app
            .view
            .project
            .settings
            .frame_rate
            .frame_duration()
            .map_or(TICKS_PER_SECOND / 30, |t| t.0);
        let Some(mut d) = self.drag.clone() else {
            return;
        };
        match &mut d {
            Drag::Scrub => app.seek(at as f64 / T),
            Drag::Volume { clip, value, .. } => {
                let ti = tracks.iter().position(|t| t.clips.iter().any(|c| c.id == clip.id)).unwrap_or(0);
                let top = self.top() + RULER_H + ti as f32 * TRACK_H + 4.0;
                let h = TRACK_H - 8.0;
                *value = (((top + h - 3.0 - p.y) / (h - 6.0)).clamp(0.0, 1.0) * 2.0) as f64;
            }
            Drag::Fade {
                clip,
                fade_in_side,
                fade_in,
                fade_out,
            } => {
                let dur = clip.duration().0;
                if *fade_in_side {
                    *fade_in = (at - clip.start.0).max(0).min(dur - *fade_out);
                } else {
                    *fade_out = (clip.end().0 - at).max(0).min(dur - *fade_in);
                }
            }
            Drag::Move {
                clip,
                ti,
                grab,
                start,
                moved,
            } => {
                let len = clip.duration().0;
                let kind = tracks[*ti].kind;
                if let Ok(nt) = usize::try_from(self.track_at(p.y))
                    && tracks.get(nt).is_some_and(|tr| tr.kind == kind)
                {
                    *ti = nt;
                }
                *start = self.snap_clip(app, at - *grab, len, Some(&clip.id));
                *moved = true;
            }
            Drag::Trim {
                left,
                clip,
                start,
                source_in,
                source_out,
                ..
            } => {
                let sp = clip.speed;
                let still = clip.generator.is_some()
                    || clip.hold
                    || app
                        .view
                        .project
                        .media(&clip.media_id)
                        .is_some_and(|m| m.info.video.as_ref().is_some_and(|v| v.still));
                let max_out = if still {
                    i64::MAX / 4
                } else {
                    app.view
                        .project
                        .media(&clip.media_id)
                        .map_or(clip.source_out.0, |m| m.info.duration.0)
                };
                let v = self.snap(app, at, Some(&clip.id));
                if *left {
                    let min_start =
                        (clip.start.0 as f64 - clip.source_in.0 as f64 / sp).max(0.0) as i64;
                    let s = v.max(min_start).min(clip.end().0 - frame);
                    *start = s;
                    *source_in = clip.source_in.0 + ((s - clip.start.0) as f64 * sp) as i64;
                } else {
                    let end = (v
                        .min(clip.start.0 + ((max_out - clip.source_in.0) as f64 / sp) as i64))
                    .max(clip.start.0 + frame);
                    *source_out = clip.source_in.0 + ((end - clip.start.0) as f64 * sp) as i64;
                }
            }
        }
        self.drag = Some(d);
    }

    /// Alt beim Loslassen: Trimmen = Ripple, Verschieben = Slip. Strg beim Trimmen = Rollen.
    fn release(&mut self, app: &mut MeldoriApp, tracks: &[Track], mods: egui::Modifiers) {
        let Some(d) = self.drag.take() else { return };
        match d {
            Drag::Scrub => {}
            Drag::Volume { clip, at, value, keyframe } => {
                // Nur angeklickt, nicht gezogen: nichts ändern (sonst wäre das Projekt „geändert“)
                if (clip.prop_at(ParamName::Volume, Time(at)) - value).abs() < 1e-6 {
                    return;
                }
                let (id, at) = (clip.id, Time(at));
                if keyframe {
                    app.edit(Edit::Batch {
                        edits: vec![
                            Edit::AddKeyframe { clip_id: id.clone(), param: ParamName::Volume, at },
                            Edit::SetParam { clip_id: id, param: ParamName::Volume, value, at },
                        ],
                    });
                } else {
                    app.edit(Edit::SetParam { clip_id: id, param: ParamName::Volume, value, at });
                }
            }
            Drag::Fade {
                clip,
                fade_in,
                fade_out,
                ..
            } => {
                if fade_in != clip.fade_in.0 || fade_out != clip.fade_out.0 {
                    app.edit(Edit::SetFades {
                        clip_id: clip.id,
                        fade_in: Time(fade_in),
                        fade_out: Time(fade_out),
                    });
                }
            }
            Drag::Move {
                clip,
                ti,
                start,
                moved,
                ..
            } => {
                let track = &tracks[ti];
                let same_track = track.clips.iter().any(|c| c.id == clip.id);
                if moved && mods.alt && mods.shift && same_track && start != clip.start.0 {
                    // Slide: zwischen den Nachbarn schieben, die passen ihre Länge an
                    app.edit(Edit::Slide { clip_id: clip.id, offset: Time(start - clip.start.0) });
                } else if moved && mods.alt && same_track && start != clip.start.0 {
                    // Slip: nach rechts ziehen zeigt früheres Material
                    let offset = -(((start - clip.start.0) as f64) * clip.speed) as i64;
                    app.edit(Edit::Slip { clip_id: clip.id, offset: Time(offset) });
                } else if moved && (start != clip.start.0 || !same_track)
                {
                    app.edit(Edit::MoveClip {
                        clip_id: clip.id,
                        track_id: track.id.clone(),
                        start: Time(start),
                    });
                }
            }
            Drag::Trim {
                clip,
                left,
                start,
                source_in,
                source_out,
                ..
            } => {
                let changed = start != clip.start.0 || source_in != clip.source_in.0 || source_out != clip.source_out.0;
                if changed && mods.alt {
                    app.edit(Edit::RippleTrim { clip_id: clip.id, source_in: Time(source_in), source_out: Time(source_out) });
                } else if changed && mods.command && !left {
                    let at = clip.timeline_time(Time(source_out)).0;
                    app.edit(Edit::RollEdit { clip_id: clip.id, at: Time(at) });
                } else if start != clip.start.0
                    || source_in != clip.source_in.0
                    || source_out != clip.source_out.0
                {
                    app.edit(Edit::TrimClip {
                        clip_id: clip.id,
                        start: Time(start),
                        source_in: Time(source_in),
                        source_out: Time(source_out),
                    });
                }
            }
        }
    }

    /// Wohin würde das Gezogene fallen?
    fn hint_for(
        &self,
        app: &MeldoriApp,
        tracks: &[Track],
        d: &Dragged,
        p: Pos2,
    ) -> Option<DropHint> {
        const GEN_LEN: i64 = 5 * TICKS_PER_SECOND;
        let is_gen = matches!(d, Dragged::Text { .. })
            || matches!(d, Dragged::Plugin { plugin } if plugin.kind == editor_plugin_api::PluginKind::Generator);
        match d {
            Dragged::Media { id, .. } => placement(app, self, id, p.y).map(|(ti, len)| DropHint {
                ti,
                start: self.snap_clip(app, self.ticks_at(p.x), len, None),
                len,
            }),
            _ if is_gen => {
                let at = usize::try_from(self.track_at(p.y))
                    .ok()
                    .filter(|&i| tracks.get(i).is_some_and(|t| t.kind == TrackKind::Video));
                let ti = at.or_else(|| tracks.iter().position(|t| t.kind == TrackKind::Video))?;
                Some(DropHint {
                    ti,
                    start: self.snap_clip(app, self.ticks_at(p.x), GEN_LEN, None),
                    len: GEN_LEN,
                })
            }
            _ => self.hit(tracks, p).map(|(c, ti, _)| DropHint {
                ti,
                start: c.start.0,
                len: c.duration().0,
            }),
        }
    }

    // -------------------------------------------------------- Rechtsklick

    fn context_menu(&self, app: &mut MeldoriApp, tracks: &[Track], p: Pos2) -> Vec<Item> {
        if p.y < self.canvas.top() + RULER_H {
            if let Some(m) = self.marker_at(app, p) {
                let (id1, id2, label) = (m.id.clone(), m.id.clone(), m.label.clone());
                return vec![
                    Item::act(t("marker.rename"), move |a| a.marker_edit = Some((id1.clone(), label.clone()))).icon("✎"),
                    Item::act(t("marker.copyChapters"), |a| a.copy_chapters()).icon("▶"),
                    Item::Sep,
                    Item::act(t("marker.remove"), move |a| _ = a.edit(Edit::RemoveMarker { id: id2.clone() })).icon("🗑").danger(),
                ];
            }
            let at = self.ticks_at(p.x);
            let has_markers = app.view.project.timeline.markers.iter().any(|m| !m.beat);
            let has_beats = app.view.project.timeline.markers.iter().any(|m| m.beat);
            let mut items = vec![
                Item::act(t("menu.playheadHere"), move |a| a.seek(at as f64 / T)).icon("▾"),
                Item::act(t("marker.addHere"), move |a| _ = a.edit(Edit::AddMarker { time: editor_core::time::Time(at), label: String::new() })).icon("⚑").key("M"),
                Item::act(t("marker.copyChapters"), |a| a.copy_chapters()).icon("▶").disabled(!has_markers),
                Item::Sep,
                Item::act(t("menu.fit"), |a| {
                    let dur = a.duration();
                    a.timeline.fit(dur);
                }),
                Item::act(t("menu.zoomIn"), |a| a.timeline.zoom(1.25)).key("+"),
                Item::act(t("menu.zoomOut"), |a| a.timeline.zoom(0.8)).key("−"),
            ];
            if has_beats {
                items.insert(3, Item::act(t("beats.clear"), |a| _ = a.edit(Edit::SetBeatMarkers { times: vec![] })).icon("♪"));
            }
            return items;
        }
        let Ok(ti) = usize::try_from(self.track_at(p.y)) else {
            return vec![];
        };
        if ti >= tracks.len() {
            return vec![
                Item::act(t("timeline.addVideo"), |a| {
                    _ = a.edit(Edit::AddTrack {
                        kind: TrackKind::Video,
                    })
                }),
                Item::act(t("timeline.addAudio"), |a| {
                    _ = a.edit(Edit::AddTrack {
                        kind: TrackKind::Audio,
                    })
                }),
            ];
        }
        if p.x >= self.canvas.left() + HEADER_W
            && let Some((c, ti, _)) = self.hit(tracks, p)
        {
            if !app.selection.contains(&c.id) {
                app.selection = vec![c.id.clone()];
            }
            return self.clip_menu(app, tracks, &c, ti);
        }
        let at = if p.x >= self.canvas.left() + HEADER_W {
            self.snap(app, self.ticks_at(p.x), None)
        } else {
            (app.playhead * T) as i64
        };
        crate::menu::clean(track_menu(app, tracks, ti, at))
    }

    fn clip_menu(&self, app: &MeldoriApp, tracks: &[Track], c: &Clip, ti: usize) -> Vec<Item> {
        let ids: Vec<String> = if app.selection.contains(&c.id) {
            app.selection.clone()
        } else {
            vec![c.id.clone()]
        };
        let many = ids.len() > 1;
        let m = app.view.project.media(&c.media_id).cloned();
        let at = (app.playhead * T) as i64;
        let all: Vec<&Clip> = tracks.iter().flat_map(|t| &t.clips).collect();
        let can_split = all
            .iter()
            .any(|x| ids.contains(&x.id) && x.start.0 < at && at < x.end().0);
        let fx = c.effects.len();
        let video = m.as_ref().and_then(|m| m.info.video.as_ref());
        let still = video.is_some_and(|v| v.still);
        let speeds = [0.25, 0.5, 0.75, 1.0, 1.5, 2.0, 4.0];
        let id = c.id.clone();
        let mut items: Vec<Option<Item>> = vec![
            Some(
                Item::act(t("edit.split"), |a| a.split())
                    .icon("✂")
                    .key("S")
                    .disabled(!can_split),
            ),
            Some(
                Item::act(t("menu.duplicate"), |a| a.duplicate())
                    .icon("⧉")
                    .key("Strg+D"),
            ),
            (!many
                && tracks[ti].kind == TrackKind::Video
                && c.generator.is_none()
                && !c.hold
                && !still
                && m.as_ref().is_some_and(|m| m.info.audio.is_some()))
            .then(|| {
                let id = id.clone();
                let silent = c.props.volume.keyframes.is_empty() && c.props.volume.value == 0.0;
                Item::act(t("menu.detachAudio"), move |a| {
                    if a.edit(Edit::DetachAudio {
                        clip_id: id.clone(),
                    }) {
                        a.toast_ok(t("toast.audioDetached"));
                    }
                })
                .icon("♪")
                .disabled(silent)
            }),
            Some(Item::Sep),
            Some(Item::act(t("menu.cut"), |a| a.cut()).key("Strg+X")),
            Some(Item::act(t("menu.copy"), |a| _ = a.copy()).key("Strg+C")),
            Some(
                Item::act(t("menu.paste"), |a| a.paste(None, None))
                    .key("Strg+V")
                    .disabled(app.clipboard.is_empty()),
            ),
            Some(Item::Sep),
        ];
        // Automatik
        {
            let p = &app.view.project;
            let sel: Vec<&Clip> = all
                .iter()
                .copied()
                .filter(|x| ids.contains(&x.id))
                .collect();
            let audio: Vec<String> = sel
                .iter()
                .filter(|x| crate::automatik::has_audio(p, x))
                .map(|x| x.id.clone())
                .collect();
            let video = sel.iter().any(|x| crate::automatik::has_video(p, x));
            let mut sub = vec![];
            if !audio.is_empty() {
                let (a1, a2) = (audio.clone(), audio.clone());
                let pro = app.settings.pro_mode;
                sub.push(Item::act(t("auto.duck"), move |a| {
                    if pro {
                        a.auto_ui.duck_ids = Some(a1)
                    } else {
                        crate::automatik::duck_music(a, a1, crate::automatik::DUCK_DEFAULTS)
                    }
                }));
                let a3 = audio.clone();
                sub.push(Item::act(t("auto.silence"), move |a| crate::automatik::remove_silence(a, a3)));
                sub.push(Item::act(t("auto.loudness"), move |a| {
                    crate::automatik::match_loudness(a, a2)
                }));
                if audio.len() == 1 {
                    let b = audio[0].clone();
                    sub.push(Item::act(t("auto.beats"), move |a| crate::automatik::beat_markers(a, b)));
                } else {
                    let s = audio.clone();
                    sub.push(Item::act(t("auto.sync"), move |a| crate::automatik::sync_audio(a, s)));
                }
            }
            if video {
                if !sub.is_empty() {
                    sub.push(Item::Sep);
                }
                let (v1, v2) = (ids.clone(), ids.clone());
                sub.push(Item::act(t("auto.fill"), move |a| {
                    crate::automatik::fill_frame(a, Some(v1))
                }));
                sub.push(Item::act(t("auto.blur"), move |a| {
                    crate::automatik::blur_background(a, Some(v2))
                }));
                let v3: Vec<String> = sel.iter().filter(|x| crate::automatik::has_video(p, x)).map(|x| x.id.clone()).collect();
                let v4 = v3.clone();
                sub.push(Item::act(t("auto.scenes"), move |a| crate::automatik::split_scenes(a, v3)));
                sub.push(Item::act(t("auto.stabilize"), move |a| crate::automatik::stabilize(a, v4)));
            }
            let empty = sub.is_empty();
            items.push(Some(
                Item::sub(t("auto.menu"), sub).icon("✨").disabled(empty),
            ));
            if !audio.is_empty() {
                items.push(Some(
                    Item::act(t("subs.createFromClips"), move |a| a.open_subtitles(audio))
                        .icon("💬"),
                ));
            }
        }
        let sp_ids = ids.clone();
        items.push(Some(
            Item::sub(
                t("inspector.speed"),
                speeds
                    .iter()
                    .map(|&sp| {
                        let ids = sp_ids.clone();
                        Item::act(format!("{sp}×"), move |a| {
                            _ = a.edit(Edit::Batch {
                                edits: ids
                                    .iter()
                                    .map(|id| Edit::SetSpeed {
                                        clip_id: id.clone(),
                                        speed: sp,
                                    })
                                    .collect(),
                            })
                        })
                        .checked(!many && c.speed == sp)
                    })
                    .collect(),
            )
            .icon("⏱"),
        ));
        let inside = at > c.start.0 && at < c.end().0;
        if !many && !c.hold && c.generator.is_none() && video.is_some() && !still && inside {
            let id = id.clone();
            items.push(Some(
                Item::act(t("menu.freeze"), move |a| {
                    _ = a.edit(Edit::InsertFreezeFrame {
                        clip_id: id,
                        at: Time(at),
                        duration: Time(2 * TICKS_PER_SECOND),
                    })
                })
                .icon("❄"),
            ));
        }
        if !many && !c.hold && c.generator.is_none() && m.is_some() && !still {
            let (id, rev) = (id.clone(), c.reversed_from.is_some());
            items.push(Some(
                Item::act(t("menu.reverse"), move |a| a.toggle_reverse(&id, rev))
                    .icon("⏪")
                    .checked(rev)
                    .disabled(app.clip_jobs.contains_key(&c.id)),
            ));
        }
        if !many && fx > 0 {
            let (id, eff): (String, Vec<String>) =
                (id.clone(), c.effects.iter().map(|e| e.id.clone()).collect());
            items.push(Some(
                Item::act(
                    t("menu.removeEffects").replace("{n}", &fx.to_string()),
                    move |a| {
                        _ = a.edit(Edit::Batch {
                            edits: eff
                                .iter()
                                .map(|e| Edit::RemoveEffect {
                                    clip_id: id.clone(),
                                    effect_id: e.clone(),
                                })
                                .collect(),
                        })
                    },
                )
                .icon("✦"),
            ));
        }
        if !many && c.transition_in.is_some() {
            let id = id.clone();
            items.push(Some(
                Item::act(t("menu.removeTransition"), move |a| {
                    _ = a.edit(Edit::RemoveTransition { clip_id: id })
                })
                .icon("⇄"),
            ));
        }
        if !many && let Some(m) = m.as_ref().filter(|m| !m.missing) {
            let path = m.path.clone();
            items.push(Some(
                Item::act(t("menu.reveal"), move |_| reveal(&path)).icon("📁"),
            ));
        }
        items.push(Some(Item::Sep));
        let n = ids.len();
        items.push(Some(
            Item::act(
                if many {
                    t("menu.deleteN").replace("{n}", &n.to_string())
                } else {
                    t("menu.delete")
                },
                |a| a.remove(false),
            )
            .icon("🗑")
            .key("Entf")
            .danger(),
        ));
        items.push(Some(
            Item::act(t("menu.rippleDelete"), |a| a.remove(true))
                .key("Umschalt+Entf")
                .danger(),
        ));
        items.push(Some(Item::Sep));
        let sub = crate::menu::clean(track_menu(app, tracks, ti, c.start.0));
        items.push(Some(Item::sub(
            t("menu.trackSubmenu").replace("{name}", &track_label(tracks, ti)),
            sub,
        )));
        crate::menu::clean(items)
    }

    /// Ganze Timeline in die Breite einpassen.
    pub fn fit(&mut self, duration: f64) {
        let dur = duration as f32;
        self.px_per_sec = if dur > 0.0 {
            ((self.canvas.width() - HEADER_W - 24.0) / dur).clamp(4.0, 800.0)
        } else {
            60.0
        };
        self.scroll_sec = 0.0;
    }

    // -------------------------------------------------------- Zeichnen

    /// Clip so, wie er gerade gezogen/getrimmt angezeigt wird.
    fn clip_view(&self, c: &Clip, ti: usize) -> (Clip, usize) {
        match &self.drag {
            Some(Drag::Move {
                clip,
                ti: nt,
                start,
                ..
            }) if clip.id == c.id => (
                Clip {
                    start: Time(*start),
                    ..c.clone()
                },
                *nt,
            ),
            Some(Drag::Volume { clip, value, keyframe: false, .. }) if clip.id == c.id => {
                let mut v = c.clone();
                v.props.volume.value = *value;
                (v, ti)
            }
            Some(Drag::Fade {
                clip,
                fade_in,
                fade_out,
                ..
            }) if clip.id == c.id => (
                Clip {
                    fade_in: Time(*fade_in),
                    fade_out: Time(*fade_out),
                    ..c.clone()
                },
                ti,
            ),
            Some(Drag::Trim {
                clip,
                start,
                source_in,
                source_out,
                ..
            }) if clip.id == c.id => (
                Clip {
                    start: Time(*start),
                    source_in: Time(*source_in),
                    source_out: Time(*source_out),
                    ..c.clone()
                },
                ti,
            ),
            _ => (c.clone(), ti),
        }
    }

    fn draw(&self, ui: &Ui, app: &MeldoriApp, tracks: &[Track], content_h: f32) {
        let full = self.canvas;
        let g = ui.painter_at(full);
        let top = self.top();
        let (left, right) = (full.left(), full.right());
        g.rect_filled(full, CornerRadius::ZERO, TIMELINE_BG);

        // Spurflächen
        for ti in 0..tracks.len() {
            let y = top + RULER_H + ti as f32 * TRACK_H;
            let fill = if ti % 2 == 1 {
                Color32::from_rgb(0x1a, 0x16, 0x28)
            } else {
                Color32::from_rgb(0x1d, 0x18, 0x30)
            };
            g.rect_filled(
                Rect::from_min_size(
                    pos2(left + HEADER_W, y),
                    vec2(right - left - HEADER_W, TRACK_H),
                ),
                CornerRadius::ZERO,
                fill,
            );
        }
        // Rasterlinien (unter den Clips, wie im Original vor den Clips gezeichnet)
        let step = [0.5f32, 1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0, 120.0, 300.0]
            .into_iter()
            .find(|s| s * self.px_per_sec >= 70.0)
            .unwrap_or(600.0);
        let mut s = (self.scroll_sec / step).floor() * step;
        let mut labels = vec![];
        loop {
            let x = self.x_of((s as f64 * T) as i64);
            if x > right {
                break;
            }
            if x >= left + HEADER_W {
                g.line_segment(
                    [
                        pos2(x.floor() + 0.5, full.top() + RULER_H - 8.0),
                        pos2(x.floor() + 0.5, full.bottom()),
                    ],
                    Stroke::new(1.0, BORDER),
                );
                labels.push((x, s));
            }
            s += step;
        }
        if let Some(h) = self.drop_hint {
            let y = top + RULER_H + h.ti as f32 * TRACK_H;
            g.rect_filled(
                Rect::from_min_size(
                    pos2(self.x_of(h.start), y + 4.0),
                    vec2((h.len as f64 / T) as f32 * self.px_per_sec, TRACK_H - 8.0),
                ),
                CornerRadius::ZERO,
                rgba(170, 139, 255, 0.25),
            );
        }

        // Clips
        let clip_area = g.with_clip_rect(Rect::from_min_max(
            pos2(left + HEADER_W, full.top() + RULER_H),
            full.max,
        ));
        for (ti0, tr) in tracks.iter().enumerate() {
            for c0 in &tr.clips {
                let (c, ti) = self.clip_view(c0, ti0);
                self.draw_clip(ui, &clip_area, app, &c, ti, tracks);
            }
        }

        // Spurköpfe
        for (ti, tr) in tracks.iter().enumerate() {
            let y = top + RULER_H + ti as f32 * TRACK_H;
            let r = Rect::from_min_size(pos2(left, y), vec2(HEADER_W, TRACK_H));
            g.rect_filled(r, CornerRadius::ZERO, theme::PANEL);
            g.text(
                pos2(left + 18.0, y + TRACK_H / 2.0),
                Align2::LEFT_CENTER,
                track_label(tracks, ti),
                theme::semibold(12.0),
                Color32::from_rgb(0xc9, 0xc3, 0xe6),
            );
            if tr.muted {
                g.text(
                    pos2(left + 16.0, y + TRACK_H / 2.0 + 16.0),
                    Align2::LEFT_CENTER,
                    if tr.kind == TrackKind::Video {
                        "🚫"
                    } else {
                        "🔇"
                    },
                    theme::font(12.0),
                    Color32::from_rgb(0xc9, 0xc3, 0xe6),
                );
            }
        }

        // Lineal (über allem, bleibt beim senkrechten Blättern oben)
        g.rect_filled(
            Rect::from_min_size(full.min, vec2(full.width(), RULER_H)),
            CornerRadius::ZERO,
            theme::PANEL,
        );
        for (x, s) in labels {
            g.line_segment(
                [
                    pos2(x.floor() + 0.5, full.top() + RULER_H - 8.0),
                    pos2(x.floor() + 0.5, full.top() + RULER_H),
                ],
                Stroke::new(1.0, BORDER),
            );
            let text = format_time(s as f64);
            let text = text.strip_suffix(".00").unwrap_or(&text).to_string();
            g.text(
                pos2(x + 4.0, full.top() + 11.0),
                Align2::LEFT_CENTER,
                text,
                theme::mono(11.0),
                MUTED,
            );
        }

        // Marker: Fähnchen im Lineal, feine Linie über die Spuren
        for m in &app.view.project.timeline.markers {
            let x = self.x_of(m.time.0);
            if x < left + HEADER_W || x > full.right() {
                continue;
            }
            let top = full.top();
            if m.beat {
                // Taktschlag: nur ein kurzer Strich im Lineal
                g.line_segment([pos2(x, top + RULER_H - 7.0), pos2(x, top + RULER_H)], Stroke::new(1.0, rgba(255, 229, 189, 0.7)));
                continue;
            }
            g.line_segment([pos2(x, top + RULER_H), pos2(x, full.bottom())], Stroke::new(1.0, rgba(255, 229, 189, 0.25)));
            g.add(Shape::convex_polygon(vec![pos2(x, top + 13.0), pos2(x + 8.0, top + 17.5), pos2(x, top + 22.0)], CREAM, Stroke::NONE));
            g.line_segment([pos2(x, top + 13.0), pos2(x, top + RULER_H)], Stroke::new(1.5, CREAM));
            if !m.label.is_empty() {
                g.text(pos2(x + 10.0, top + 18.0), Align2::LEFT_CENTER, &m.label, theme::font(10.5), CREAM);
            }
        }

        // Abspielkopf
        let px = self.x_of((app.playhead * T) as i64);
        if px >= left + HEADER_W {
            g.line_segment(
                [pos2(px, full.top()), pos2(px, full.bottom())],
                Stroke::new(2.0, BAD),
            );
            g.add(Shape::convex_polygon(
                vec![
                    pos2(px - 6.0, full.top()),
                    pos2(px + 6.0, full.top()),
                    pos2(px, full.top() + 9.0),
                ],
                BAD,
                Stroke::NONE,
            ));
        }

        // Senkrechte Bildlaufleiste, falls nicht alle Spuren passen
        if content_h > full.height() {
            let frac = full.height() / content_h;
            let h = (full.height() * frac).max(24.0);
            let y =
                full.top() + (self.scroll_y / (content_h - full.height())) * (full.height() - h);
            g.rect_filled(
                Rect::from_min_size(pos2(right - 8.0, y), vec2(6.0, h)),
                CornerRadius::same(3),
                rgba(154, 154, 168, 0.5),
            );
        }
    }

    fn draw_clip(
        &self,
        ui: &Ui,
        g: &egui::Painter,
        app: &MeldoriApp,
        c: &Clip,
        ti: usize,
        tracks: &[Track],
    ) {
        let Some(tr) = tracks.get(ti) else { return };
        let m = app.view.project.media(&c.media_id);
        let missing = m.is_some_and(|m| m.missing);
        let alpha = if tr.muted { 0.4 } else { 1.0 };
        let x = self.x_of(c.start.0);
        let w = ((c.duration().0 as f64 / T) as f32 * self.px_per_sec).max(2.0);
        let y = self.top() + RULER_H + ti as f32 * TRACK_H + 4.0;
        let h = TRACK_H - 8.0;
        let r = Rect::from_min_size(pos2(x, y), vec2(w, h));
        if !g.clip_rect().intersects(r) {
            return;
        }
        let rad = CornerRadius::same(6);
        g.rect_filled(
            r,
            rad,
            clip_color(c, tr.kind, missing).gamma_multiply(alpha),
        );
        if let Some(m) = m
            && !missing
            && w > 8.0
        {
            self.draw_overview(g, app, c, m, r, tr.kind == TrackKind::Audio, alpha);
        }

        // Blenden: abgedunkelte Schräge mit Linie
        let fi = (c.fade_in.0 as f64 / T) as f32 * self.px_per_sec;
        let fo = (c.fade_out.0 as f64 / T) as f32 * self.px_per_sec;
        let fg = g.with_clip_rect(r.intersect(g.clip_rect()));
        let shade = rgba(10, 8, 18, 0.45);
        let line = Stroke::new(1.0, rgba(255, 229, 189, 0.9));
        if fi > 0.0 {
            fg.add(Shape::convex_polygon(
                vec![pos2(x, y), pos2(x + fi, y), pos2(x, y + h)],
                shade,
                Stroke::NONE,
            ));
            fg.line_segment([pos2(x, y + h), pos2(x + fi, y)], line);
        }
        if fo > 0.0 {
            fg.add(Shape::convex_polygon(
                vec![pos2(x + w, y), pos2(x + w, y + h), pos2(x + w - fo, y)],
                shade,
                Stroke::NONE,
            ));
            fg.line_segment([pos2(x + w, y + h), pos2(x + w - fo, y)], line);
        }
        if w > 36.0 {
            for gx in [x + fi.max(5.0), x + w - fo.max(5.0)] {
                g.circle_filled(pos2(gx, y + 5.0), 3.5, CREAM);
            }
        }

        if let Some(p) = app.clip_jobs.get(&c.id) {
            g.rect_filled(r, CornerRadius::ZERO, rgba(10, 8, 18, 0.6));
            g.rect_filled(
                Rect::from_min_size(pos2(x, y + h - 4.0), vec2(w * p, 4.0)),
                CornerRadius::ZERO,
                BAD,
            );
            g.text(
                pos2(x + 8.0, y + h - 14.0),
                Align2::LEFT_CENTER,
                format!("⏪ {} %", (p * 100.0).round()),
                theme::font(11.0),
                CLIP_TEXT,
            );
        }
        // Dunkler Rand, Auswahl
        g.rect_stroke(
            r.shrink(0.5),
            rad,
            Stroke::new(1.5, rgba(10, 8, 18, 0.85)),
            StrokeKind::Middle,
        );
        if app.selection.contains(&c.id) {
            g.rect_stroke(r, rad, Stroke::new(2.0, CREAM), StrokeKind::Middle);
        }

        // Beschriftung
        let tg = g.with_clip_rect(
            Rect::from_min_max(pos2(x + 6.0, y), pos2(x + (w - 6.0).max(6.0), y + h))
                .intersect(g.clip_rect()),
        );
        let name = clip_name(app, c);
        // Text mit dunklem Hintergrund, damit er auf Tonwellen und Filmstreifen lesbar bleibt
        let label = |pos: Pos2, text: String, color: Color32| {
            let galley = tg.layout_no_wrap(text, theme::font(12.0), color);
            let r = Rect::from_min_size(pos2(pos.x, pos.y - galley.size().y / 2.0), galley.size()).expand2(vec2(3.0, 1.0));
            tg.rect_filled(r, 3.0, rgba(14, 11, 24, 0.55 * alpha));
            tg.galley(pos2(pos.x, pos.y - galley.size().y / 2.0), galley, color);
        };
        label(pos2(x + 8.0, y + 14.0), format!("{}{name}", if missing { "⚠ " } else { "" }), CLIP_TEXT.gamma_multiply(alpha));
        let speed = if !c.ramp.is_empty() {
            format!("  ↝ {}", t("ramp.badge"))
        } else if c.speed != 1.0 {
            format!("  {}×", c.speed)
        } else {
            String::new()
        };
        label(pos2(x + 8.0, y + 31.0), format!("{}{speed}", format_time(c.duration().as_seconds_f64())), rgba(244, 240, 255, 0.75 * alpha));
        if !c.effects.is_empty() {
            g.text(
                pos2(x + w - 24.0, y + 10.0),
                Align2::LEFT_CENTER,
                format!("✦{}", c.effects.len()),
                theme::font(11.0),
                CREAM,
            );
        }
        if let Some(tin) = &c.transition_in {
            let tw = (tin.duration.0 as f64 / T) as f32 * self.px_per_sec;
            g.rect_filled(
                Rect::from_min_size(pos2(x - tw / 2.0, y), vec2(tw, h)),
                CornerRadius::ZERO,
                rgba(255, 229, 189, 0.35),
            );
            g.line_segment(
                [pos2(x - tw / 2.0, y + h), pos2(x + tw / 2.0, y)],
                Stroke::new(1.0, CREAM),
            );
        }
        // Lautstärke-Linie (Profi, Tonspuren)
        if app.settings.pro_mode && tr.kind == TrackKind::Audio && w > 12.0 {
            let lg = g.with_clip_rect(r.intersect(g.clip_rect()));
            let x0 = x.max(self.canvas.left() + HEADER_W);
            let x1 = (x + w).min(self.canvas.right());
            let mut pts = vec![];
            let mut px = x0;
            while px <= x1 {
                let at = Time(self.ticks_at(px)).max(c.start).min(c.end());
                pts.push(pos2(px, Self::volume_y(y, h, c.prop_at(ParamName::Volume, at))));
                px += 3.0;
            }
            lg.add(Shape::line(pts, Stroke::new(1.5, rgba(255, 229, 189, 0.85))));
            for k in &c.props.volume.keyframes {
                let kx = self.x_of(c.timeline_time(k.time).0);
                lg.circle_filled(pos2(kx, Self::volume_y(y, h, k.value)), 3.5, CREAM);
            }
            if let Some(Drag::Volume { clip, value, at, .. }) = &self.drag
                && clip.id == c.id
            {
                let db = if *value > 0.0 { format!("{:+.1} dB", 20.0 * value.log10()) } else { "−∞ dB".into() };
                g.text(pos2(self.x_of(*at), Self::volume_y(y, h, *value) - 10.0), Align2::CENTER_BOTTOM, format!("{} % · {db}", (value * 100.0).round()), theme::font(11.0), CREAM);
            }
        }
        // Keyframe-Rauten (alle Eigenschaften)
        let mut times: Vec<i64> = ParamName::ALL
            .iter()
            .flat_map(|&n| c.props.get(n).keyframes.iter().map(|k| k.time.0))
            .collect();
        times.sort_unstable();
        times.dedup();
        for kt in times {
            let kx = self.x_of(c.timeline_time(Time(kt)).0);
            if kx < x - 1.0 || kx > x + w + 1.0 {
                continue;
            }
            g.add(Shape::convex_polygon(
                vec![
                    pos2(kx, y + h - 10.0),
                    pos2(kx + 4.0, y + h - 6.0),
                    pos2(kx, y + h - 2.0),
                    pos2(kx - 4.0, y + h - 6.0),
                ],
                CREAM,
                Stroke::NONE,
            ));
        }
        let _ = ui;
    }

    /// Vorschaubilder (Video) und Tonwelle (Ton), nur der sichtbare Teil.
    fn draw_overview(
        &self,
        g: &egui::Painter,
        app: &MeldoriApp,
        c: &Clip,
        m: &MediaAsset,
        r: Rect,
        audio_track: bool,
        alpha: f32,
    ) {
        let (x, y, w, h) = (r.left(), r.top(), r.width(), r.height());
        let x0 = x.max(self.canvas.left() + HEADER_W);
        let x1 = (x + w).min(self.canvas.right());
        if x1 <= x0 {
            return;
        }
        let src_at = |px: f32| -> f64 {
            if c.hold {
                c.source_in.0 as f64 / T
            } else {
                c.source_time(Time(c.start.0 + (((px - x) / self.px_per_sec) as f64 * T) as i64)).0 as f64 / T
            }
        };
        let gc = g.with_clip_rect(r.intersect(g.clip_rect()));
        let mut ov = app.overview.borrow_mut();
        if !audio_track
            && m.info.video.is_some()
            && let Some(strip) = ov.strip(m)
        {
            let tw = (h * strip.w as f32 / strip.h as f32).round().max(16.0);
            let still = m.info.video.as_ref().is_some_and(|v| v.still);
            let mut tx = x0 - (x0 - x) % tw;
            while tx < x1 {
                let i = if still {
                    0
                } else {
                    frame_index(&strip.times, src_at(tx))
                };
                let tile = &strip.tiles[(i / strip.per_tile).min(strip.tiles.len() - 1)];
                let local = i % strip.per_tile;
                let tex_w = tile.resolution()[0] as f32;
                let u0 = local as f32 * strip.w as f32 / tex_w;
                let u1 = (local + 1) as f32 * strip.w as f32 / tex_w;
                gc.image(
                    tile.id(),
                    Rect::from_min_size(pos2(tx, y), vec2(tw, h)),
                    Rect::from_min_max(pos2(u0, 0.0), pos2(u1, 1.0)),
                    Color32::WHITE.gamma_multiply(0.55 * alpha),
                );
                tx += tw;
            }
            // Text lesbar halten: Verlauf von oben
            let mut mesh = egui::Mesh::default();
            let (top, bottom) = (rgba(20, 16, 32, 0.55), rgba(20, 16, 32, 0.0));
            let (a, b) = (pos2(x0, y), pos2(x1, y + h * 0.7));
            mesh.colored_vertex(a, top);
            mesh.colored_vertex(pos2(b.x, a.y), top);
            mesh.colored_vertex(b, bottom);
            mesh.colored_vertex(pos2(a.x, b.y), bottom);
            mesh.add_triangle(0, 1, 2);
            mesh.add_triangle(0, 2, 3);
            gc.add(Shape::mesh(mesh));
        }
        if let Some(wave) = ov.wave(m) {
            let band = if audio_track { h - 6.0 } else { 12.0 };
            let mid = if audio_track {
                y + h / 2.0 + 4.0
            } else {
                y + h - band / 2.0 - 1.0
            };
            let color = if audio_track {
                rgba(200, 255, 230, 0.55 * alpha)
            } else {
                rgba(255, 229, 189, 0.55 * alpha)
            };
            let vol = c.props.volume.value.max(0.15) as f32;
            let mut px = x0.floor();
            while px < x1 {
                let a = (src_at(px) * PEAKS_PER_SECOND).floor().max(0.0) as usize;
                let b = ((src_at(px + 1.0) * PEAKS_PER_SECOND).floor() as usize).max(a + 1);
                let peak = wave
                    .get(a..b.min(wave.len()))
                    .and_then(|s| s.iter().max().copied())
                    .unwrap_or(0);
                let amp = peak as f32 / 255.0 * (band / 2.0) * vol;
                if amp > 0.3 {
                    gc.rect_filled(
                        Rect::from_min_max(pos2(px, mid - amp), pos2(px + 1.0, mid + amp)),
                        CornerRadius::ZERO,
                        color,
                    );
                }
                px += 1.0;
            }
        }
    }
}

/// Spurmenü (Rechtsklick auf freie Fläche oder Untermenü am Clip).
fn track_menu(app: &MeldoriApp, tracks: &[Track], ti: usize, at: i64) -> Vec<Option<Item>> {
    let tr = &tracks[ti];
    let same_kind = tracks.iter().filter(|x| x.kind == tr.kind).count();
    let id = tr.id.clone();
    let (muted, video) = (tr.muted, tr.kind == TrackKind::Video);
    let subs = tr.subtitles;
    vec![
        subs.then(|| {
            let id = id.clone();
            Item::act(t("subs.edit"), move |a| a.subs.editor_track = Some(id)).icon("💬")
        }),
        subs.then(|| {
            let id = id.clone();
            Item::act(t("subs.saveSrt"), move |a| a.save_srt(id)).icon("💾")
        }),
        subs.then_some(Item::Sep),
        Some(Item::act(t("subs.create"), |a| a.open_subtitles(vec![])).icon("💬")),
        (!app.clipboard.is_empty()).then(|| {
            let id = id.clone();
            Item::act(t("menu.pasteHere"), move |a| a.paste(Some(at), Some(id))).icon("📋")
        }),
        Some(Item::act(t("menu.selectAll"), |a| a.select_all()).key("Strg+A")),
        Some(Item::Sep),
        (app.settings.pro_mode || muted).then(|| {
            let id = id.clone();
            Item::act(
                if video {
                    t("menu.hideTrack")
                } else {
                    t("menu.muteTrack")
                },
                move |a| {
                    _ = a.edit(Edit::SetTrackMuted {
                        track_id: id,
                        muted: !muted,
                    })
                },
            )
            .checked(muted)
            .icon(if video { "👁" } else { "🔇" })
        }),
        Some({
            let id = id.clone();
            Item::act(
                t("menu.removeTrack").replace("{name}", &track_label(tracks, ti)),
                move |a| _ = a.edit(Edit::RemoveTrack { track_id: id }),
            )
            .danger()
            .disabled(!tr.clips.is_empty() || same_kind <= 1)
        }),
        Some(Item::Sep),
        Some(Item::act(t("timeline.addVideo"), |a| {
            _ = a.edit(Edit::AddTrack {
                kind: TrackKind::Video,
            })
        })),
        Some(Item::act(t("timeline.addAudio"), |a| {
            _ = a.edit(Edit::AddTrack {
                kind: TrackKind::Audio,
            })
        })),
        Some(Item::act(t("timeline.removeEmpty"), remove_empty_tracks)),
    ]
}

/// Datei im Explorer markieren.
pub fn reveal(path: &std::path::Path) {
    let _ = std::process::Command::new("explorer")
        .arg(format!("/select,{}", path.display()))
        .spawn();
}

fn clip_name(app: &MeldoriApp, c: &Clip) -> String {
    let prefix = if c.hold {
        "❄ "
    } else if c.reversed_from.is_some() {
        "⏪ "
    } else {
        ""
    };
    let name = match &c.generator {
        Some(Generator::Text(s)) => format!("“{}”", s.text.replace('\n', " ")),
        Some(Generator::Plugin { plugin_id, .. }) => plugin_id.clone(),
        None => {
            let id = c
                .reversed_from
                .as_ref()
                .map_or(&c.media_id, |r| &r.media_id);
            app.view
                .project
                .media(id)
                .map_or("?".into(), |m| m.name.clone())
        }
    };
    format!("{prefix}{name}")
}

/// Entfernt alle leeren Spuren (je Art bleibt mindestens eine).
fn remove_empty_tracks(app: &mut MeldoriApp) {
    let mut edits = vec![];
    for kind in [TrackKind::Video, TrackKind::Audio] {
        let of_kind: Vec<_> = app
            .view
            .project
            .timeline
            .tracks
            .iter()
            .filter(|t| t.kind == kind)
            .collect();
        let mut left = of_kind.len();
        for tr in of_kind {
            if tr.clips.is_empty() && left > 1 {
                edits.push(Edit::RemoveTrack {
                    track_id: tr.id.clone(),
                });
                left -= 1;
            }
        }
    }
    if !edits.is_empty() {
        app.edit(Edit::Batch { edits });
    }
}

// ------------------------------------------------------------ Ablegen

/// Passende Spur und Länge für ein Medium (Video → Videospur, reine Audiodatei → Audiospur).
fn placement(app: &MeldoriApp, tl: &Timeline, media_id: &str, y: f32) -> Option<(usize, i64)> {
    let m = app.view.project.media(media_id)?;
    let wanted = if m.info.video.is_some() {
        TrackKind::Video
    } else {
        TrackKind::Audio
    };
    let tracks = &app.view.project.timeline.tracks;
    let at = usize::try_from(tl.track_at(y)).ok();
    let ti = match at.and_then(|i| tracks.get(i).map(|t| (i, t))) {
        Some((i, t))
            if t.kind == wanted && !(wanted == TrackKind::Audio && m.info.audio.is_none()) =>
        {
            i
        }
        _ => tracks.iter().position(|t| t.kind == wanted)?,
    };
    let len = if m.info.video.as_ref().is_some_and(|v| v.still) {
        5 * TICKS_PER_SECOND
    } else {
        m.info.duration.0
    };
    Some((ti, len))
}

/// Medium genau an `start` ablegen; ist die Spur dort belegt, auf eine freie oder neue Spur.
fn place_media(app: &mut MeldoriApp, media_id: &str, ti: usize, start: i64) {
    let Some(tr) = app.view.project.timeline.tracks.get(ti) else {
        return;
    };
    let before: Vec<String> = app
        .view
        .project
        .timeline
        .tracks
        .iter()
        .flat_map(|t| t.clips.iter().map(|c| c.id.clone()))
        .collect();
    if app.edit(Edit::PlaceMedia {
        media_id: media_id.into(),
        track_id: tr.id.clone(),
        start: Time(start),
    }) {
        let added: Vec<String> = app
            .view
            .project
            .timeline
            .tracks
            .iter()
            .flat_map(|t| t.clips.iter().map(|c| c.id.clone()))
            .filter(|id| !before.contains(id))
            .collect();
        if !added.is_empty() {
            app.selection = added;
        }
    }
}

/// Doppelklick im Medienpool: ans Ende der passenden Spur.
pub fn append(app: &mut MeldoriApp, media_id: &str) {
    let Some((ti, _)) = placement(app, &app.timeline, media_id, -1e6) else {
        app.toast(t("timeline.noTrack"));
        return;
    };
    let end = app.view.project.timeline.tracks[ti]
        .clips
        .iter()
        .map(|c| c.end().0)
        .max()
        .unwrap_or(0);
    place_media(app, media_id, ti, end);
}

/// Medium am Abspielkopf einfügen (belegt → freie oder neue Spur).
pub fn insert_at_playhead(app: &mut MeldoriApp, media_id: &str) {
    let Some((ti, _)) = placement(app, &app.timeline, media_id, -1e6) else {
        app.toast(t("timeline.noTrack"));
        return;
    };
    let at = (app.playhead * T) as i64;
    place_media(app, media_id, ti, at);
}

/// Aus der Seitenleiste gezogen und über der Timeline losgelassen.
pub fn drop(app: &mut MeldoriApp, d: &Dragged, pos: Pos2) {
    if !app.timeline.contains(pos) {
        return;
    }
    let Some(h) = app.timeline.drop_hint else {
        return;
    };
    let track = app
        .view
        .project
        .timeline
        .tracks
        .get(h.ti)
        .filter(|t| t.kind == TrackKind::Video)
        .map(|t| t.id.clone());
    match d {
        Dragged::Media { id, .. } => place_media(app, id, h.ti, h.start),
        Dragged::Text { preset, .. } => {
            if let Some(p) = crate::library::presets().get(*preset) {
                crate::library::add_text_preset(app, p, Some(h.start), Some(track));
            }
        }
        Dragged::Plugin { plugin } if plugin.kind == editor_plugin_api::PluginKind::Generator => {
            crate::library::add_plugin_generator(app, &plugin.id, Some(h.start), Some(track))
        }
        Dragged::Plugin { plugin } => {
            let tracks = app.view.project.timeline.tracks.clone();
            if let Some((c, _, _)) = app.timeline.hit(&tracks, pos) {
                crate::library::apply_plugin(app, plugin, Some(c.id));
            }
        }
    }
}

/// Dateien aus dem Explorer über der Timeline: nacheinander ab der Stelle ablegen.
pub fn drop_media_list(app: &mut MeldoriApp, ids: &[String], pos: Pos2) {
    let mut start: Option<i64> = None;
    for id in ids {
        let Some((ti, len)) = placement(app, &app.timeline, id, pos.y) else {
            continue;
        };
        let s = start.unwrap_or_else(|| {
            app.timeline
                .snap_clip(app, app.timeline.ticks_at(pos.x), len, None)
        });
        place_media(app, id, ti, s);
        start = Some(s + len);
    }
}
