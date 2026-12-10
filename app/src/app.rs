//! Hauptfenster: Kopfleiste, Seitenleiste (Medien …), Vorschau, Eigenschaften, Timeline.

use crate::i18n::t;
use crate::preview::Preview;
use crate::theme::{self, ACCENT, BORDER, MUTED, PANEL, TEXT};
use crate::timeline::Timeline;
use crate::widgets::{Btn, Look, ellipsize, format_time};
use editor_core::project::{Edit, MediaAsset, TrackKind};
use editor_core::time::{TICKS_PER_SECOND, Time};
use editor_host::{Host, ProjectView};
use egui::{Align2, Color32, CornerRadius, Frame, Margin, Rect, Sense, Stroke, Ui, pos2, vec2};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq)]
pub enum SideTab {
    Media,
    Text,
    Effects,
    Transitions,
    Audio,
}

/// Etwas, das gerade mit der Maus gezogen wird (Medien aus der Seitenleiste).
#[derive(Clone)]
pub enum Dragged {
    Media { id: String, name: String, video: bool },
}

pub enum Thumb {
    Loading,
    Ready(egui::TextureHandle),
    None,
}

/// Hauptfenster als Elternfenster für Dialoge (sonst ist Meldori danach nicht mehr aktiv).
#[derive(Clone, Copy)]
pub struct Parent(raw_window_handle::RawWindowHandle, raw_window_handle::RawDisplayHandle);

impl raw_window_handle::HasWindowHandle for Parent {
    fn window_handle(&self) -> Result<raw_window_handle::WindowHandle<'_>, raw_window_handle::HandleError> {
        // SAFETY: das Hauptfenster lebt so lange wie die App
        Ok(unsafe { raw_window_handle::WindowHandle::borrow_raw(self.0) })
    }
}
impl raw_window_handle::HasDisplayHandle for Parent {
    fn display_handle(&self) -> Result<raw_window_handle::DisplayHandle<'_>, raw_window_handle::HandleError> {
        // SAFETY: wie oben
        Ok(unsafe { raw_window_handle::DisplayHandle::borrow_raw(self.1) })
    }
}

/// Ergebnis eines Dialogs (kommt aus dem Dialog-Thread).
pub enum DialogDone {
    Import(Vec<PathBuf>),
    New,
    Open(PathBuf),
    Save(PathBuf),
}

/// Der Fenster-Griff wird nur an den Dialog weitergereicht (Windows erlaubt das aus jedem Thread).
unsafe impl Send for Parent {}

fn file_dialog(parent: Option<Parent>) -> rfd::FileDialog {
    match &parent {
        Some(p) => rfd::FileDialog::new().set_parent(p),
        None => rfd::FileDialog::new(),
    }
}

pub struct MeldoriApp {
    parent: Option<Parent>,
    ctx: egui::Context,
    dialog_open: bool,
    dialog_tx: Sender<Option<DialogDone>>,
    dialog_rx: Receiver<Option<DialogDone>>,
    pub host: Arc<Host>,
    events: Receiver<(String, serde_json::Value)>,
    pub view: ProjectView,
    pub selection: Vec<String>,
    /// Abspielkopf (Sekunden) und ob abgespielt wird
    pub playhead: f64,
    pub playing: bool,
    pub side_tab: SideTab,
    pub preview: Preview,
    pub timeline: Timeline,
    pub dragged: Option<Dragged>,
    toast: Option<(String, Instant)>,
    thumbs: HashMap<String, Thumb>,
    thumb_tx: Sender<(String, Option<egui::ColorImage>)>,
    thumb_rx: Receiver<(String, Option<egui::ColorImage>)>,
    logo: Option<egui::TextureHandle>,
    /// Letzte Eingabe: kurz danach häufiger neu zeichnen (Vorschau holt neue Bilder)
    last_activity: Instant,
}

impl MeldoriApp {
    pub fn new(cc: &eframe::CreationContext, host: Arc<Host>, events: Receiver<(String, serde_json::Value)>) -> Self {
        let view = host.project_view();
        let (thumb_tx, thumb_rx) = channel();
        let logo = image::load_from_memory(include_bytes!("../../src-tauri/icons/128x128.png")).ok().map(|i| {
            let i = i.resize_exact(52, 52, image::imageops::FilterType::Lanczos3).to_rgba8();
            cc.egui_ctx.load_texture("logo", egui::ColorImage::from_rgba_unmultiplied([52, 52], &i), egui::TextureOptions::LINEAR)
        });
        host.plugins.clear_lock();
        let (dialog_tx, dialog_rx) = channel();
        Self {
            parent: None,
            ctx: cc.egui_ctx.clone(),
            dialog_open: false,
            dialog_tx,
            dialog_rx,
            host,
            events,
            view,
            selection: vec![],
            playhead: 0.0,
            playing: false,
            side_tab: SideTab::Media,
            preview: Preview::default(),
            timeline: Timeline::default(),
            dragged: None,
            toast: None,
            thumbs: HashMap::new(),
            thumb_tx,
            thumb_rx,
            logo,
            last_activity: Instant::now(),
        }
    }

    // ------------------------------------------------------------ Befehle

    pub fn toast(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), Instant::now()));
    }

    /// Bearbeitung anwenden; Fehler als Hinweis.
    pub fn edit(&mut self, e: Edit) -> bool {
        self.edit_grouped(e, None)
    }

    /// Wie [`Self::edit`], aber aufeinanderfolgende Bearbeitungen derselben Gruppe sind ein Rückgängig-Schritt.
    pub fn edit_grouped(&mut self, e: Edit, group: Option<String>) -> bool {
        match self.host.edit(&e, group) {
            Ok(v) => {
                self.view = v;
                self.after_change();
                true
            }
            Err(err) => {
                self.toast(err);
                false
            }
        }
    }

    fn after_change(&mut self) {
        // Ausgewählte Clips, die es nicht mehr gibt, abwählen
        let ids: Vec<&str> = self.view.project.timeline.tracks.iter().flat_map(|t| t.clips.iter().map(|c| c.id.as_str())).collect();
        self.selection.retain(|s| ids.contains(&s.as_str()));
        self.last_activity = Instant::now();
    }

    pub fn undo(&mut self) {
        self.view = self.host.undo();
        self.after_change();
    }

    pub fn redo(&mut self) {
        self.view = self.host.redo();
        self.after_change();
    }

    pub fn seek(&mut self, seconds: f64) {
        let s = seconds.max(0.0);
        self.playhead = s;
        let _ = self.host.playback.seek(s);
        self.last_activity = Instant::now();
    }

    pub fn duration(&self) -> f64 {
        self.view.project.timeline.duration().as_seconds_f64()
    }

    pub fn toggle_play(&mut self) {
        if self.duration() <= 0.0 {
            return;
        }
        let _ = if self.playing { self.host.playback.pause() } else { self.host.playback.play() };
        self.playing = !self.playing;
    }

    fn import(&mut self, paths: Vec<PathBuf>) -> Vec<String> {
        if paths.is_empty() {
            return vec![];
        }
        let r = self.host.import_media(paths);
        self.view = r.view;
        if !r.failed.is_empty() {
            let names: Vec<String> = r.failed.iter().map(|f| f.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()).collect();
            self.toast(format!("{} {}", t("media.failed"), names.join(", ")));
        }
        r.imported
    }

    /// Dialog in eigenem Thread öffnen: die Oberfläche läuft weiter (ein blockierender Dialog
    /// mitten im Zeichnen lässt egui den nächsten Mausdruck verlieren). Ergebnis über [`Self::poll`].
    fn spawn_dialog(&mut self, f: impl FnOnce(Option<Parent>) -> Option<DialogDone> + Send + 'static) {
        if self.dialog_open {
            return;
        }
        self.dialog_open = true;
        let (parent, tx, ctx) = (self.parent, self.dialog_tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let r = f(parent);
            let _ = tx.send(r);
            ctx.request_repaint();
        });
    }

    fn pick_files(&mut self) {
        let filter = t("media.filter");
        self.spawn_dialog(move |parent| {
            let exts = ["mp4", "mov", "mkv", "webm", "avi", "m4v", "mp3", "wav", "m4a", "aac", "flac", "ogg", "opus", "png", "jpg", "jpeg", "webp", "gif", "bmp"];
            file_dialog(parent).add_filter(filter, &exts).pick_files().map(DialogDone::Import)
        });
    }

    fn new_project(&mut self) {
        if self.view.history.dirty {
            self.spawn_dialog(|parent| confirm_discard(parent).then_some(DialogDone::New));
        } else {
            self.do_new();
        }
    }

    fn do_new(&mut self) {
        self.view = self.host.project_new();
        self.selection.clear();
        self.seek(0.0);
    }

    fn open_project(&mut self) {
        let dirty = self.view.history.dirty;
        self.spawn_dialog(move |parent| {
            if dirty && !confirm_discard(parent) {
                return None;
            }
            file_dialog(parent).add_filter("Meldori", &["meld"]).pick_file().map(DialogDone::Open)
        });
    }

    fn do_open(&mut self, path: PathBuf) {
        match self.host.project_open(path) {
            Ok(v) => {
                self.view = v;
                self.selection.clear();
            }
            Err(e) => self.toast(e),
        }
    }

    fn save_project(&mut self, save_as: bool) {
        if save_as || self.view.file.is_none() {
            self.spawn_dialog(|parent| file_dialog(parent).add_filter("Meldori", &["meld"]).set_file_name("Projekt.meld").save_file().map(DialogDone::Save));
        } else {
            self.do_save(None);
        }
    }

    fn do_save(&mut self, path: Option<PathBuf>) {
        match self.host.project_save(path) {
            Ok(v) => {
                self.view = v;
                self.toast(t("file.saved"));
            }
            Err(e) => self.toast(e),
        }
    }

    // ------------------------------------------------------------ Vorschaubilder der Medien

    fn thumb_key(m: &MediaAsset) -> String {
        format!("{}|{}", m.id, m.path.display())
    }

    fn thumb(&mut self, ctx: &egui::Context, m: &MediaAsset) -> Option<egui::TextureHandle> {
        let key = Self::thumb_key(m);
        match self.thumbs.get(&key) {
            Some(Thumb::Ready(t)) => Some(t.clone()),
            Some(_) => None,
            None => {
                self.thumbs.insert(key.clone(), Thumb::Loading);
                if m.info.video.is_none() || m.missing {
                    self.thumbs.insert(key, Thumb::None);
                    return None;
                }
                let (host, id, tx, ctx) = (self.host.clone(), m.id.clone(), self.thumb_tx.clone(), ctx.clone());
                std::thread::spawn(move || {
                    let img = host.media_thumbnail(&id).ok().and_then(|jpeg| image::load_from_memory(&jpeg).ok()).map(|i| {
                        let i = i.to_rgba8();
                        egui::ColorImage::from_rgba_unmultiplied([i.width() as usize, i.height() as usize], &i)
                    });
                    let _ = tx.send((key, img));
                    ctx.request_repaint();
                });
                None
            }
        }
    }

    // ------------------------------------------------------------ Ereignisse

    fn poll(&mut self, ctx: &egui::Context) {
        while let Ok(done) = self.dialog_rx.try_recv() {
            self.dialog_open = false;
            match done {
                Some(DialogDone::Import(files)) => {
                    self.import(files);
                }
                Some(DialogDone::New) => self.do_new(),
                Some(DialogDone::Open(p)) => self.do_open(p),
                Some(DialogDone::Save(p)) => self.do_save(Some(p)),
                None => {}
            }
        }
        while let Ok((key, img)) = self.thumb_rx.try_recv() {
            let t = match img {
                Some(i) => Thumb::Ready(ctx.load_texture(&key, i, egui::TextureOptions::LINEAR)),
                None => Thumb::None,
            };
            self.thumbs.insert(key, t);
        }
        while let Ok((name, _payload)) = self.events.try_recv() {
            match name.as_str() {
                "plugins-changed" | "reverse-done" | "catalog-changed" => self.view = self.host.project_view(),
                _ => {}
            }
        }
        if let Some((_, since)) = &self.toast
            && since.elapsed() > Duration::from_millis(3500)
        {
            self.toast = None;
        }
        // Dateien aus dem Explorer: importieren; über der Timeline dort ablegen
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect());
        if !dropped.is_empty() {
            let pos = ctx.input(|i| i.pointer.latest_pos());
            let ids = self.import(dropped);
            if let Some(p) = pos
                && self.timeline.contains(p)
            {
                crate::timeline::drop_media_list(self, &ids, p);
            }
        }
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        use egui::{Key, Modifiers};
        let (space, undo, redo, redo2, del, split, save, save_as, open, new) = ctx.input_mut(|i| {
            (
                i.consume_key(Modifiers::NONE, Key::Space),
                i.consume_key(Modifiers::CTRL, Key::Z),
                i.consume_key(Modifiers::CTRL | Modifiers::SHIFT, Key::Z),
                i.consume_key(Modifiers::CTRL, Key::Y),
                i.consume_key(Modifiers::NONE, Key::Delete),
                i.consume_key(Modifiers::NONE, Key::S),
                i.consume_key(Modifiers::CTRL, Key::S),
                i.consume_key(Modifiers::CTRL | Modifiers::SHIFT, Key::S),
                i.consume_key(Modifiers::CTRL, Key::O),
                i.consume_key(Modifiers::CTRL, Key::N),
            )
        });
        if space {
            self.toggle_play();
        }
        if undo {
            self.undo();
        }
        if redo || redo2 {
            self.redo();
        }
        if del && !self.selection.is_empty() {
            let ids = std::mem::take(&mut self.selection);
            self.edit(Edit::DeleteClips { clip_ids: ids, ripple: false });
        }
        if split {
            self.split();
        }
        if save_as {
            self.save_project(true);
        } else if save {
            self.save_project(false);
        }
        if open {
            self.open_project();
        }
        if new {
            self.new_project();
        }
    }

    /// Clips unter dem Abspielkopf teilen (ausgewählte, sonst alle).
    pub fn split(&mut self) {
        let at = Time::from_seconds_f64(self.playhead);
        let all = self.view.project.timeline.tracks.iter().flat_map(|t| t.clips.iter());
        let pool: Vec<_> = if self.selection.is_empty() { all.collect() } else { all.filter(|c| self.selection.contains(&c.id)).collect() };
        let edits: Vec<Edit> = pool.iter().filter(|c| c.start < at && at < c.end()).map(|c| Edit::SplitClip { clip_id: c.id.clone(), at }).collect();
        if edits.is_empty() {
            self.toast(t("timeline.nothingToSplit"));
        } else {
            self.edit(Edit::Batch { edits });
        }
    }

    // ------------------------------------------------------------ Bereiche

    fn header(&mut self, ui: &mut Ui) {
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            if let Some(logo) = &self.logo {
                ui.add(egui::Image::new((logo.id(), vec2(26.0, 26.0))));
            }
            ui.label(egui::RichText::new("Meldori").font(theme::semibold(16.0)).color(TEXT));
            let name = self.view.file.as_ref().and_then(|f| f.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| t("file.untitled"));
            let dirty = if self.view.history.dirty { "• " } else { "" };
            ui.label(egui::RichText::new(format!("{dirty}{name}")).font(theme::font(13.0)).color(MUTED));
            ui.add_space(8.0 - 10.0 + 10.0 - 4.0);
            ui.spacing_mut().item_spacing.x = 6.0;
            if Btn::new(t("file.new")).tooltip("Strg+N").show(ui).clicked() {
                self.new_project();
            }
            if Btn::new(t("file.open")).tooltip("Strg+O").show(ui).clicked() {
                self.open_project();
            }
            if Btn::new(t("file.save")).tooltip("Strg+S").show(ui).clicked() {
                self.save_project(false);
            }
            // Trenner
            let (r, _) = ui.allocate_exact_size(vec2(9.0, 20.0), Sense::hover());
            ui.painter().rect_filled(Rect::from_center_size(r.center(), vec2(1.0, 20.0)), CornerRadius::ZERO, BORDER);
            let h = self.view.history.clone();
            if Btn::new("↶").font(theme::font(17.0)).pad(12.0, 3.0).enabled(h.undo.is_some()).tooltip(format!("{}: {} (Strg+Z)", t("edit.undo"), h.undo.unwrap_or("–"))).show(ui).clicked() {
                self.undo();
            }
            if Btn::new("↷").font(theme::font(17.0)).pad(12.0, 3.0).enabled(h.redo.is_some()).tooltip(format!("{}: {} (Strg+Y)", t("edit.redo"), h.redo.unwrap_or("–"))).show(ui).clicked() {
                self.redo();
            }
            if Btn::new("✂").tooltip(format!("{} (S)", t("edit.split"))).show(ui).clicked() {
                self.split();
            }
            // rechte Seite
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                Btn::new("⚙").tooltip(t("settings.title")).show(ui);
                Btn::new(t("export.button")).look(Look::Primary).show(ui);
                Btn::new(t("plugins.button")).show(ui);
                self.format_selects(ui);
            });
        });
    }

    /// Projektformat (zwei Auswahlfelder wie bisher, 12 px).
    fn format_selects(&mut self, ui: &mut Ui) {
        let s = &self.view.project.settings;
        let fps = s.frame_rate.num as f64 / s.frame_rate.den as f64;
        let fps_label = if (fps - fps.round()).abs() < 0.01 { format!("{} fps", fps.round()) } else { format!("{fps:.2} fps") };
        let (w, h) = (s.width, s.height);
        let ratio = match (w * 9 == h * 16, w * 16 == h * 9, w == h, w * 5 == h * 4) {
            (true, ..) => "16:9",
            (_, true, ..) => "9:16",
            (_, _, true, _) => "1:1",
            (.., true) => "4:5",
            _ => "",
        };
        ui.spacing_mut().item_spacing.x = 4.0;
        select_like(ui, &fps_label, 80.0);
        select_like(ui, &format!("{ratio} · {w}×{h}"), 126.0);
    }

    fn sidebar(&mut self, ui: &mut Ui) {
        Frame::new().inner_margin(Margin { left: 10, right: 10, top: 10, bottom: 0 }).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let tabs = [(SideTab::Media, t("media.title")), (SideTab::Text, t("text.tab")), (SideTab::Effects, t("plugins.effects")), (SideTab::Transitions, t("plugins.transitions")), (SideTab::Audio, t("plugins.audio"))];
                let w = (ui.available_width() - 4.0 * 4.0) / 5.0;
                for (tab, label) in tabs {
                    if Btn::new(label).font(theme::font(12.0)).pad(0.0, 5.0).min_width(w).look(Look::Tab { active: self.side_tab == tab }).show(ui).clicked() {
                        self.side_tab = tab;
                    }
                }
            });
        });
        match self.side_tab {
            SideTab::Media => self.media_pool(ui),
            _ => {
                Frame::new().inner_margin(Margin::symmetric(16, 12)).show(ui, |ui| {
                    ui.label(egui::RichText::new("Kommt in Phase N4").font(theme::font(13.0)).color(MUTED));
                });
            }
        }
    }

    fn media_pool(&mut self, ui: &mut Ui) {
        Frame::new().inner_margin(Margin::same(16)).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 12.0;
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                if Btn::new(t("media.import")).show(ui).clicked() {
                    self.pick_files();
                }
            });
            let assets: Vec<MediaAsset> = self.view.project.media.iter().filter(|m| !m.generated).cloned().collect();
            if assets.is_empty() {
                ui.add(egui::Label::new(egui::RichText::new(t("media.empty")).font(theme::font(13.0)).color(MUTED)).wrap());
                return;
            }
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                for a in assets {
                    self.media_card(ui, &a);
                }
            });
        });
    }

    fn media_card(&mut self, ui: &mut Ui, a: &MediaAsset) {
        let w = ui.available_width();
        let (rect, resp) = ui.allocate_exact_size(vec2(w, 54.0 + 12.0 + 2.0), Sense::click_and_drag());
        let p = ui.painter().clone();
        if resp.hovered() && !a.missing {
            p.rect_filled(rect, CornerRadius::same(10), theme::CARD_HOVER);
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
        }
        let alpha = if a.missing { 0.6 } else { 1.0 };
        let thumb = Rect::from_min_size(rect.min + vec2(7.0, 7.0), vec2(96.0, 54.0));
        p.rect_filled(thumb, CornerRadius::same(6), theme::INPUT.gamma_multiply(alpha));
        match self.thumb(ui.ctx(), a) {
            Some(tex) => {
                // object-fit: cover
                let [tw, th] = tex.resolution().map(|v| v as f32);
                let (sx, sy) = ((96.0 / tw).max(54.0 / th) * tw, (96.0 / tw).max(54.0 / th) * th);
                let uv = Rect::from_center_size(pos2(0.5, 0.5), vec2(96.0 / sx, 54.0 / sy));
                p.add(egui::epaint::RectShape::filled(thumb, CornerRadius::same(6), Color32::WHITE.gamma_multiply(alpha)).with_texture(tex.id(), uv));
            }
            None if a.info.video.is_none() => {
                p.text(thumb.center(), Align2::CENTER_CENTER, "♪", theme::font(22.0), theme::CREAM.gamma_multiply(alpha));
            }
            None => {}
        }
        let x = thumb.right() + 10.0;
        let max_w = rect.right() - x - 6.0;
        let name = ellipsize(ui, &a.name, &theme::font(14.0), max_w);
        let mid = rect.center().y;
        p.text(pos2(x, mid - 1.0), Align2::LEFT_BOTTOM, name, theme::font(14.0), TEXT.gamma_multiply(alpha));
        p.text(pos2(x, mid + 1.0), Align2::LEFT_TOP, describe(a), theme::font(12.0), if a.missing { theme::BAD } else { MUTED });
        let resp = resp.on_hover_text(format!("{}\n{}", a.path.display(), t("media.hint")));
        if a.missing {
            return;
        }
        if resp.double_clicked() {
            crate::timeline::append(self, &a.id);
        }
        if resp.drag_started() {
            self.dragged = Some(Dragged::Media { id: a.id.clone(), name: a.name.clone(), video: a.info.video.is_some() });
        }
    }

    fn inspector(&mut self, ui: &mut Ui) {
        Frame::new().inner_margin(Margin::same(16)).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 10.0;
            ui.label(egui::RichText::new(t("inspector.title")).font(theme::semibold(15.0)).color(TEXT));
            let clip = self.selection.first().and_then(|id| self.view.project.timeline.clip(id)).cloned();
            match clip {
                None => {
                    ui.add(egui::Label::new(egui::RichText::new(t("inspector.none")).font(theme::font(13.0)).color(MUTED)).wrap());
                }
                Some(c) => {
                    let name = self.view.project.media(&c.media_id).map(|m| m.name.clone()).unwrap_or_else(|| "Text".into());
                    ui.label(egui::RichText::new(name).font(theme::font(13.0)));
                    ui.add(egui::Label::new(egui::RichText::new("Eigenschaften folgen in Phase N4.").font(theme::font(13.0)).color(MUTED)).wrap());
                }
            }
        });
    }

    fn drag_ghost(&mut self, ctx: &egui::Context) {
        let Some(Dragged::Media { name, video, .. }) = &self.dragged else { return };
        let Some(pos) = ctx.input(|i| i.pointer.latest_pos()) else { return };
        let layer = egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("drag-ghost"));
        let p = ctx.layer_painter(layer);
        let text = format!("{} {}", if *video { "🎞" } else { "♪" }, name);
        let galley = p.layout_no_wrap(text, theme::font(13.0), TEXT);
        let r = Rect::from_min_size(pos + vec2(12.0, 10.0), galley.size() + vec2(20.0, 12.0));
        p.rect(r, CornerRadius::same(8), theme::BUTTON.gamma_multiply(0.95), Stroke::new(1.0, ACCENT), egui::StrokeKind::Inside);
        p.galley(r.min + vec2(10.0, 6.0), galley, TEXT);
        ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
    }
}

fn describe(a: &MediaAsset) -> String {
    if a.missing {
        return t("media.missing");
    }
    let dur = format_time(a.info.duration.as_seconds_f64());
    match &a.info.video {
        Some(v) if v.still => format!("{} · {}×{}", t("media.image"), v.width, v.height),
        Some(v) => format!("{dur} · {}×{}", v.width, v.height),
        None => format!("{dur} · {}", t("media.audio")),
    }
}

/// Sieht aus wie `<select>` (12 px, #2d2650, Ecken 8) – Auswahl folgt in Phase N5.
fn select_like(ui: &mut Ui, text: &str, w: f32) {
    let (r, resp) = ui.allocate_exact_size(vec2(w, 26.0), Sense::click());
    let p = ui.painter();
    p.rect(r, CornerRadius::same(8), theme::BUTTON, Stroke::new(1.0, if resp.hovered() { ACCENT } else { BORDER }), egui::StrokeKind::Inside);
    p.text(pos2(r.left() + 7.0, r.center().y), Align2::LEFT_CENTER, text, theme::font(12.0), TEXT);
    // Pfeil wie beim Auswahlfeld
    let c = pos2(r.right() - 11.0, r.center().y);
    p.add(egui::Shape::line(vec![pos2(c.x - 3.5, c.y - 1.5), pos2(c.x, c.y + 2.0), pos2(c.x + 3.5, c.y - 1.5)], Stroke::new(1.3, TEXT)));
}

fn confirm_discard(parent: Option<Parent>) -> bool {
    let d = rfd::MessageDialog::new();
    let d = match &parent {
        Some(p) => d.set_parent(p),
        None => d,
    };
    d
        .set_title("Meldori")
        .set_description(t("file.discard"))
        .set_buttons(rfd::MessageButtons::YesNo)
        .show()
        == rfd::MessageDialogResult::Yes
}

/// Trennlinie an einer Kante.
fn border(ui: &Ui, a: egui::Pos2, b: egui::Pos2) {
    ui.painter().line_segment([a, b], Stroke::new(1.0, BORDER));
}

impl eframe::App for MeldoriApp {
    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if self.parent.is_none() {
            use raw_window_handle::{HasDisplayHandle, HasWindowHandle};
            if let (Ok(w), Ok(d)) = (frame.window_handle(), frame.display_handle()) {
                self.parent = Some(Parent(w.as_raw(), d.as_raw()));
            }
        }
        self.poll(&ctx);
        self.shortcuts(&ctx);
        if ctx.input(|i| i.pointer.any_down() || i.pointer.delta() != egui::Vec2::ZERO) {
            self.last_activity = Instant::now();
        }

        let header = egui::Panel::top("header").show_separator_line(false).frame(Frame::new().fill(PANEL).inner_margin(Margin::symmetric(16, 8))).show(ui, |ui| self.header(ui));
        let r = header.response.rect;
        border(ui, r.left_bottom(), r.right_bottom());

        let win_h = ctx.content_rect().height();
        let tl = egui::Panel::bottom("timeline").show_separator_line(false).frame(Frame::new().fill(PANEL)).show(ui, |ui| {
            let mut timeline = std::mem::take(&mut self.timeline);
            timeline.show(ui, self, win_h);
            // Während `show` geänderte Werte (Ablegen-Markierung) nicht verlieren
            self.timeline = timeline;
        });
        let r = tl.response.rect;
        border(ui, r.left_top(), r.right_top());

        let side = egui::Panel::left("side").exact_size(280.0).resizable(false).show_separator_line(false).frame(Frame::new().fill(PANEL)).show(ui, |ui| self.sidebar(ui));
        let r = side.response.rect;
        border(ui, r.right_top(), r.right_bottom());
        let insp = egui::Panel::right("inspector").exact_size(280.0).resizable(false).show_separator_line(false).frame(Frame::new().fill(PANEL)).show(ui, |ui| self.inspector(ui));
        let r = insp.response.rect;
        border(ui, r.left_top(), r.left_bottom());

        egui::CentralPanel::no_frame().show(ui, |ui| {
            let mut preview = std::mem::take(&mut self.preview);
            preview.show(ui, self);
            self.preview = preview;
        });

        // Ziehen aus der Seitenleiste
        if self.dragged.is_some() {
            self.drag_ghost(&ctx);
            if ctx.input(|i| i.pointer.any_released()) {
                if let (Some(d), Some(pos)) = (self.dragged.take(), ctx.input(|i| i.pointer.latest_pos())) {
                    crate::timeline::drop(self, &d, pos);
                }
                self.timeline.drop_hint = None;
            }
        }

        if let Some((msg, _)) = &self.toast {
            let p = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("toast")));
            let galley = p.layout_no_wrap(msg.clone(), theme::font(13.0), TEXT);
            let screen = ctx.content_rect();
            let size = galley.size() + vec2(32.0, 16.0);
            let r = Rect::from_min_size(pos2(screen.center().x - size.x / 2.0, screen.bottom() - 24.0 - size.y), size);
            p.rect(r, CornerRadius::same(10), theme::BUTTON, Stroke::new(1.0, ACCENT), egui::StrokeKind::Inside);
            p.galley(r.min + vec2(16.0, 8.0), galley, TEXT);
        }

        // Neu zeichnen: beim Abspielen und kurz nach Eingaben laufend, sonst selten
        if self.playing || self.last_activity.elapsed() < Duration::from_millis(800) {
            ctx.request_repaint();
        } else {
            ctx.request_repaint_after(Duration::from_millis(200));
        }
        let _ = TICKS_PER_SECOND;
        let _ = TrackKind::Video;
    }

    fn on_exit(&mut self) {
        self.host.shutdown();
    }
}
