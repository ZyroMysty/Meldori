//! Timeline: wie die bisherige Canvas-Timeline gezeichnet (gleiche Maße und Farben).
//! Ziehen und Trimmen wird nur angezeigt; erst beim Loslassen geht eine Bearbeitung an den Kern.

use crate::app::{Dragged, MeldoriApp};
use crate::i18n::t;
use crate::theme::{self, BAD, BORDER, CLIP_TEXT, CREAM, MUTED, TIMELINE_BG, rgba};
use crate::widgets::{Btn, format_time};
use editor_core::project::{Clip, Edit, Generator, Track, TrackKind};
use editor_core::time::{TICKS_PER_SECOND, Time};
use egui::{Align2, Color32, CornerRadius, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, Ui, pos2, vec2};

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
    Move { clip: Clip, ti: usize, grab: i64, start: i64, moved: bool },
    Trim { left: bool, clip: Clip, ti: usize, start: i64, source_in: i64, source_out: i64 },
    Fade { clip: Clip, fade_in_side: bool, fade_in: i64, fade_out: i64 },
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
}

impl Default for Timeline {
    fn default() -> Self {
        Self { px_per_sec: 60.0, scroll_sec: 0.0, scroll_y: 0.0, drag: None, drop_hint: None, canvas: Rect::NOTHING }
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

fn track_label(tracks: &[Track], ti: usize) -> String {
    let tr = &tracks[ti];
    let n = match tr.kind {
        TrackKind::Video => tracks[ti..].iter().filter(|x| x.kind == TrackKind::Video).count(),
        TrackKind::Audio => tracks[..=ti].iter().filter(|x| x.kind == TrackKind::Audio).count(),
    };
    format!("{}{n}", if tr.kind == TrackKind::Video { "V" } else { "A" })
}

impl Timeline {
    pub fn contains(&self, p: Pos2) -> bool {
        self.canvas.contains(p)
    }

    // -------------------------------------------------------- Umrechnung

    fn x_of(&self, ticks: i64) -> f32 {
        self.canvas.left() + HEADER_W + ((ticks as f64 / T) as f32 - self.scroll_sec) * self.px_per_sec
    }
    fn ticks_at(&self, x: f32) -> i64 {
        ((((x - self.canvas.left() - HEADER_W) / self.px_per_sec + self.scroll_sec) as f64) * T).round().max(0.0) as i64
    }
    fn top(&self) -> f32 {
        self.canvas.top() - self.scroll_y
    }
    fn track_at(&self, y: f32) -> i64 {
        ((y - self.top() - RULER_H) / TRACK_H).floor() as i64
    }

    // -------------------------------------------------------- Einrasten

    fn snap(&self, app: &MeldoriApp, value: i64, exclude: Option<&str>) -> i64 {
        let tol = (SNAP_PX / self.px_per_sec) as f64 * T;
        let mut pts = vec![0, (app.playhead * T) as i64];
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
        (if (a - start).abs() <= (b - start).abs() { a } else { b }).max(0)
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
    fn hit(&self, tracks: &[Track], p: Pos2) -> Option<(Clip, usize, Option<bool>)> {
        let ti = usize::try_from(self.track_at(p.y)).ok()?;
        let tr = tracks.get(ti)?;
        if p.x < self.canvas.left() + HEADER_W {
            return None;
        }
        for c in &tr.clips {
            let (x0, x1) = (self.x_of(c.start.0), self.x_of(c.end().0));
            if p.x >= x0 - 2.0 && p.x <= x1 + 2.0 {
                let edge = if p.x - x0 < EDGE { Some(true) } else if x1 - p.x < EDGE { Some(false) } else { None };
                return Some((c.clone(), ti, edge));
            }
        }
        None
    }

    // -------------------------------------------------------- Anzeige

    pub fn show(&mut self, ui: &mut Ui, app: &mut MeldoriApp, win_h: f32) {
        // Leiste
        egui::Frame::new().inner_margin(egui::Margin::symmetric(10, 6)).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if Btn::small(t("timeline.addVideo")).show(ui).clicked() {
                    app.edit(Edit::AddTrack { kind: TrackKind::Video });
                }
                if Btn::small(t("timeline.addAudio")).show(ui).clicked() {
                    app.edit(Edit::AddTrack { kind: TrackKind::Audio });
                }
                if Btn::small(t("timeline.removeEmpty")).show(ui).clicked() {
                    remove_empty_tracks(app);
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
        let view_h = content_h.min((win_h * 0.4).floor());
        let width = ui.available_width();
        let (rect, resp) = ui.allocate_exact_size(vec2(width, view_h + 1.0), Sense::click_and_drag());
        ui.painter().line_segment([rect.left_top(), rect.right_top()], Stroke::new(1.0, BORDER));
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
            ui.painter().text(pos2(self.canvas.left() + 72.0, self.canvas.top() + 52.0), Align2::LEFT_TOP, t("timeline.empty"), theme::font(13.0), MUTED);
        }
    }

    pub fn zoom(&mut self, factor: f32) {
        self.px_per_sec = (self.px_per_sec * factor).clamp(4.0, 800.0);
    }

    fn input(&mut self, ui: &mut Ui, app: &mut MeldoriApp, resp: &egui::Response, tracks: &[Track]) {
        let ctx = ui.ctx().clone();
        // Rad: waagerecht blättern, Strg+Rad: zoomen um den Zeiger
        if let Some(hp) = resp.hover_pos() {
            let (scroll, zoom) = ctx.input(|i| (i.smooth_scroll_delta, i.zoom_delta()));
            if zoom != 1.0 {
                let anchor = self.ticks_at(hp.x) as f64 / T;
                self.px_per_sec = (self.px_per_sec * zoom).clamp(4.0, 800.0);
                self.scroll_sec = (anchor as f32 - (hp.x - self.canvas.left() - HEADER_W) / self.px_per_sec).max(0.0);
            } else if scroll != egui::Vec2::ZERO {
                let d = if scroll.x != 0.0 { scroll.x } else { scroll.y };
                self.scroll_sec = (self.scroll_sec - d / self.px_per_sec * 0.8).max(0.0);
            }
        }

        // Ziehen aus der Seitenleiste: Markierung
        if let Some(Dragged::Media { id, .. }) = &app.dragged {
            self.drop_hint = match ctx.input(|i| i.pointer.latest_pos()) {
                Some(p) if self.canvas.contains(p) => placement(app, self, id, p.y).map(|(ti, len)| DropHint { ti, start: self.snap_clip(app, self.ticks_at(p.x), len, None), len }),
                _ => None,
            };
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
            self.release(app, tracks);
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
            self.drag = Some(Drag::Scrub);
            app.seek(self.ticks_at(p.x) as f64 / T);
            return;
        }
        if let Some((c, fade_in_side)) = self.fade_hit(tracks, p) {
            app.selection = vec![c.id.clone()];
            self.drag = Some(Drag::Fade { fade_in: c.fade_in.0, fade_out: c.fade_out.0, clip: c, fade_in_side });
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
            Some(left) => Drag::Trim { left, start: c.start.0, source_in: c.source_in.0, source_out: c.source_out.0, clip: c, ti },
            None => Drag::Move { grab: self.ticks_at(p.x) - c.start.0, start: c.start.0, clip: c, ti, moved: false },
        });
    }

    fn moved(&mut self, app: &mut MeldoriApp, tracks: &[Track], p: Pos2) {
        let at = self.ticks_at(p.x);
        let frame = app.view.project.settings.frame_rate.frame_duration().map_or(TICKS_PER_SECOND / 30, |t| t.0);
        let Some(mut d) = self.drag.clone() else { return };
        match &mut d {
            Drag::Scrub => app.seek(at as f64 / T),
            Drag::Fade { clip, fade_in_side, fade_in, fade_out } => {
                let dur = clip.duration().0;
                if *fade_in_side {
                    *fade_in = (at - clip.start.0).max(0).min(dur - *fade_out);
                } else {
                    *fade_out = (clip.end().0 - at).max(0).min(dur - *fade_in);
                }
            }
            Drag::Move { clip, ti, grab, start, moved } => {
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
            Drag::Trim { left, clip, start, source_in, source_out, .. } => {
                let sp = clip.speed;
                let still = clip.generator.is_some() || clip.hold || app.view.project.media(&clip.media_id).is_some_and(|m| m.info.video.as_ref().is_some_and(|v| v.still));
                let max_out = if still { i64::MAX / 4 } else { app.view.project.media(&clip.media_id).map_or(clip.source_out.0, |m| m.info.duration.0) };
                let v = self.snap(app, at, Some(&clip.id));
                if *left {
                    let min_start = (clip.start.0 as f64 - clip.source_in.0 as f64 / sp).max(0.0) as i64;
                    let s = v.max(min_start).min(clip.end().0 - frame);
                    *start = s;
                    *source_in = clip.source_in.0 + ((s - clip.start.0) as f64 * sp) as i64;
                } else {
                    let end = (v.min(clip.start.0 + ((max_out - clip.source_in.0) as f64 / sp) as i64)).max(clip.start.0 + frame);
                    *source_out = clip.source_in.0 + ((end - clip.start.0) as f64 * sp) as i64;
                }
            }
        }
        self.drag = Some(d);
    }

    fn release(&mut self, app: &mut MeldoriApp, tracks: &[Track]) {
        let Some(d) = self.drag.take() else { return };
        match d {
            Drag::Scrub => {}
            Drag::Fade { clip, fade_in, fade_out, .. } => {
                if fade_in != clip.fade_in.0 || fade_out != clip.fade_out.0 {
                    app.edit(Edit::SetFades { clip_id: clip.id, fade_in: Time(fade_in), fade_out: Time(fade_out) });
                }
            }
            Drag::Move { clip, ti, start, moved, .. } => {
                let track = &tracks[ti];
                if moved && (start != clip.start.0 || !track.clips.iter().any(|c| c.id == clip.id)) {
                    app.edit(Edit::MoveClip { clip_id: clip.id, track_id: track.id.clone(), start: Time(start) });
                }
            }
            Drag::Trim { clip, start, source_in, source_out, .. } => {
                if start != clip.start.0 || source_in != clip.source_in.0 || source_out != clip.source_out.0 {
                    app.edit(Edit::TrimClip { clip_id: clip.id, start: Time(start), source_in: Time(source_in), source_out: Time(source_out) });
                }
            }
        }
    }

    // -------------------------------------------------------- Zeichnen

    /// Clip so, wie er gerade gezogen/getrimmt angezeigt wird.
    fn clip_view(&self, c: &Clip, ti: usize) -> (Clip, usize) {
        match &self.drag {
            Some(Drag::Move { clip, ti: nt, start, .. }) if clip.id == c.id => (Clip { start: Time(*start), ..c.clone() }, *nt),
            Some(Drag::Fade { clip, fade_in, fade_out, .. }) if clip.id == c.id => (Clip { fade_in: Time(*fade_in), fade_out: Time(*fade_out), ..c.clone() }, ti),
            Some(Drag::Trim { clip, start, source_in, source_out, .. }) if clip.id == c.id => (Clip { start: Time(*start), source_in: Time(*source_in), source_out: Time(*source_out), ..c.clone() }, ti),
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
            let fill = if ti % 2 == 1 { Color32::from_rgb(0x1a, 0x16, 0x28) } else { Color32::from_rgb(0x1d, 0x18, 0x30) };
            g.rect_filled(Rect::from_min_size(pos2(left + HEADER_W, y), vec2(right - left - HEADER_W, TRACK_H)), CornerRadius::ZERO, fill);
        }
        // Rasterlinien (unter den Clips, wie im Original vor den Clips gezeichnet)
        let step = [0.5f32, 1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0, 120.0, 300.0].into_iter().find(|s| s * self.px_per_sec >= 70.0).unwrap_or(600.0);
        let mut s = (self.scroll_sec / step).floor() * step;
        let mut labels = vec![];
        loop {
            let x = self.x_of((s as f64 * T) as i64);
            if x > right {
                break;
            }
            if x >= left + HEADER_W {
                g.line_segment([pos2(x.floor() + 0.5, full.top() + RULER_H - 8.0), pos2(x.floor() + 0.5, full.bottom())], Stroke::new(1.0, BORDER));
                labels.push((x, s));
            }
            s += step;
        }
        if let Some(h) = self.drop_hint {
            let y = top + RULER_H + h.ti as f32 * TRACK_H;
            g.rect_filled(Rect::from_min_size(pos2(self.x_of(h.start), y + 4.0), vec2((h.len as f64 / T) as f32 * self.px_per_sec, TRACK_H - 8.0)), CornerRadius::ZERO, rgba(170, 139, 255, 0.25));
        }

        // Clips
        let clip_area = g.with_clip_rect(Rect::from_min_max(pos2(left + HEADER_W, full.top() + RULER_H), full.max));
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
            g.text(pos2(left + 18.0, y + TRACK_H / 2.0), Align2::LEFT_CENTER, track_label(tracks, ti), theme::semibold(12.0), Color32::from_rgb(0xc9, 0xc3, 0xe6));
            if tr.muted {
                g.text(pos2(left + 16.0, y + TRACK_H / 2.0 + 16.0), Align2::LEFT_CENTER, if tr.kind == TrackKind::Video { "🚫" } else { "🔇" }, theme::font(12.0), Color32::from_rgb(0xc9, 0xc3, 0xe6));
            }
        }

        // Lineal (über allem, bleibt beim senkrechten Blättern oben)
        g.rect_filled(Rect::from_min_size(full.min, vec2(full.width(), RULER_H)), CornerRadius::ZERO, theme::PANEL);
        for (x, s) in labels {
            g.line_segment([pos2(x.floor() + 0.5, full.top() + RULER_H - 8.0), pos2(x.floor() + 0.5, full.top() + RULER_H)], Stroke::new(1.0, BORDER));
            let text = format_time(s as f64);
            let text = text.strip_suffix(".00").unwrap_or(&text).to_string();
            g.text(pos2(x + 4.0, full.top() + 11.0), Align2::LEFT_CENTER, text, theme::mono(11.0), MUTED);
        }

        // Abspielkopf
        let px = self.x_of((app.playhead * T) as i64);
        if px >= left + HEADER_W {
            g.line_segment([pos2(px, full.top()), pos2(px, full.bottom())], Stroke::new(2.0, BAD));
            g.add(Shape::convex_polygon(vec![pos2(px - 6.0, full.top()), pos2(px + 6.0, full.top()), pos2(px, full.top() + 9.0)], BAD, Stroke::NONE));
        }

        // Senkrechte Bildlaufleiste, falls nicht alle Spuren passen
        if content_h > full.height() {
            let frac = full.height() / content_h;
            let h = (full.height() * frac).max(24.0);
            let y = full.top() + (self.scroll_y / (content_h - full.height())) * (full.height() - h);
            g.rect_filled(Rect::from_min_size(pos2(right - 8.0, y), vec2(6.0, h)), CornerRadius::same(3), rgba(154, 154, 168, 0.5));
        }
    }

    fn draw_clip(&self, ui: &Ui, g: &egui::Painter, app: &MeldoriApp, c: &Clip, ti: usize, tracks: &[Track]) {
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
        g.rect_filled(r, rad, clip_color(c, tr.kind, missing).gamma_multiply(alpha));

        // Blenden: abgedunkelte Schräge mit Linie
        let fi = (c.fade_in.0 as f64 / T) as f32 * self.px_per_sec;
        let fo = (c.fade_out.0 as f64 / T) as f32 * self.px_per_sec;
        let fg = g.with_clip_rect(r.intersect(g.clip_rect()));
        let shade = rgba(10, 8, 18, 0.45);
        let line = Stroke::new(1.0, rgba(255, 229, 189, 0.9));
        if fi > 0.0 {
            fg.add(Shape::convex_polygon(vec![pos2(x, y), pos2(x + fi, y), pos2(x, y + h)], shade, Stroke::NONE));
            fg.line_segment([pos2(x, y + h), pos2(x + fi, y)], line);
        }
        if fo > 0.0 {
            fg.add(Shape::convex_polygon(vec![pos2(x + w, y), pos2(x + w, y + h), pos2(x + w - fo, y)], shade, Stroke::NONE));
            fg.line_segment([pos2(x + w, y + h), pos2(x + w - fo, y)], line);
        }
        if w > 36.0 {
            for gx in [x + fi.max(5.0), x + w - fo.max(5.0)] {
                g.circle_filled(pos2(gx, y + 5.0), 3.5, CREAM);
            }
        }

        // Dunkler Rand, Auswahl
        g.rect_stroke(r.shrink(0.5), rad, Stroke::new(1.5, rgba(10, 8, 18, 0.85)), StrokeKind::Middle);
        if app.selection.contains(&c.id) {
            g.rect_stroke(r, rad, Stroke::new(2.0, CREAM), StrokeKind::Middle);
        }

        // Beschriftung
        let tg = g.with_clip_rect(Rect::from_min_max(pos2(x + 6.0, y), pos2(x + (w - 6.0).max(6.0), y + h)).intersect(g.clip_rect()));
        let name = clip_name(app, c);
        tg.text(pos2(x + 8.0, y + 14.0), Align2::LEFT_CENTER, format!("{}{name}", if missing { "⚠ " } else { "" }), theme::font(12.0), CLIP_TEXT.gamma_multiply(alpha));
        let speed = if c.speed != 1.0 { format!("  {}×", c.speed) } else { String::new() };
        tg.text(pos2(x + 8.0, y + 31.0), Align2::LEFT_CENTER, format!("{}{speed}", format_time(c.duration().as_seconds_f64())), theme::font(12.0), rgba(244, 240, 255, 0.6 * alpha));
        if !c.effects.is_empty() {
            g.text(pos2(x + w - 24.0, y + 10.0), Align2::LEFT_CENTER, format!("✦{}", c.effects.len()), theme::font(11.0), CREAM);
        }
        if let Some(tin) = &c.transition_in {
            let tw = (tin.duration.0 as f64 / T) as f32 * self.px_per_sec;
            g.rect_filled(Rect::from_min_size(pos2(x - tw / 2.0, y), vec2(tw, h)), CornerRadius::ZERO, rgba(255, 229, 189, 0.35));
            g.line_segment([pos2(x - tw / 2.0, y + h), pos2(x + tw / 2.0, y)], Stroke::new(1.0, CREAM));
        }
        let _ = ui;
    }
}

fn clip_name(app: &MeldoriApp, c: &Clip) -> String {
    let prefix = if c.hold { "❄ " } else if c.reversed_from.is_some() { "⏪ " } else { "" };
    let name = match &c.generator {
        Some(Generator::Text(s)) => format!("“{}”", s.text.replace('\n', " ")),
        Some(Generator::Plugin { plugin_id, .. }) => plugin_id.clone(),
        None => {
            let id = c.reversed_from.as_ref().map_or(&c.media_id, |r| &r.media_id);
            app.view.project.media(id).map_or("?".into(), |m| m.name.clone())
        }
    };
    format!("{prefix}{name}")
}

/// Entfernt alle leeren Spuren (je Art bleibt mindestens eine).
fn remove_empty_tracks(app: &mut MeldoriApp) {
    let mut edits = vec![];
    for kind in [TrackKind::Video, TrackKind::Audio] {
        let of_kind: Vec<_> = app.view.project.timeline.tracks.iter().filter(|t| t.kind == kind).collect();
        let mut left = of_kind.len();
        for tr in of_kind {
            if tr.clips.is_empty() && left > 1 {
                edits.push(Edit::RemoveTrack { track_id: tr.id.clone() });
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
    let wanted = if m.info.video.is_some() { TrackKind::Video } else { TrackKind::Audio };
    let tracks = &app.view.project.timeline.tracks;
    let at = usize::try_from(tl.track_at(y)).ok();
    let ti = match at.and_then(|i| tracks.get(i).map(|t| (i, t))) {
        Some((i, t)) if t.kind == wanted && !(wanted == TrackKind::Audio && m.info.audio.is_none()) => i,
        _ => tracks.iter().position(|t| t.kind == wanted)?,
    };
    let len = if m.info.video.as_ref().is_some_and(|v| v.still) { 5 * TICKS_PER_SECOND } else { m.info.duration.0 };
    Some((ti, len))
}

/// Medium genau an `start` ablegen; ist die Spur dort belegt, auf eine freie oder neue Spur.
fn place_media(app: &mut MeldoriApp, media_id: &str, ti: usize, start: i64) {
    let Some(tr) = app.view.project.timeline.tracks.get(ti) else { return };
    let before: Vec<String> = app.view.project.timeline.tracks.iter().flat_map(|t| t.clips.iter().map(|c| c.id.clone())).collect();
    if app.edit(Edit::PlaceMedia { media_id: media_id.into(), track_id: tr.id.clone(), start: Time(start) }) {
        let added: Vec<String> = app.view.project.timeline.tracks.iter().flat_map(|t| t.clips.iter().map(|c| c.id.clone())).filter(|id| !before.contains(id)).collect();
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
    let end = app.view.project.timeline.tracks[ti].clips.iter().map(|c| c.end().0).max().unwrap_or(0);
    place_media(app, media_id, ti, end);
}

/// Aus der Seitenleiste gezogen und über der Timeline losgelassen.
pub fn drop(app: &mut MeldoriApp, d: &Dragged, pos: Pos2) {
    if !app.timeline.contains(pos) {
        return;
    }
    let Dragged::Media { id, .. } = d;
    if let Some(h) = app.timeline.drop_hint {
        place_media(app, id, h.ti, h.start);
    }
}

/// Dateien aus dem Explorer über der Timeline: nacheinander ab der Stelle ablegen.
pub fn drop_media_list(app: &mut MeldoriApp, ids: &[String], pos: Pos2) {
    let mut start: Option<i64> = None;
    for id in ids {
        let Some((ti, len)) = placement(app, &app.timeline, id, pos.y) else { continue };
        let s = start.unwrap_or_else(|| app.timeline.snap_clip(app, app.timeline.ticks_at(pos.x), len, None));
        place_media(app, id, ti, s);
        start = Some(s + len);
    }
}
