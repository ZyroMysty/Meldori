//! Hauptfenster: Kopfleiste, Seitenleiste (Medien …), Vorschau, Eigenschaften, Timeline.

use crate::i18n::t;
use crate::preview::Preview;
use crate::theme::{self, ACCENT, BORDER, MUTED, PANEL, TEXT};
use crate::timeline::Timeline;
use crate::widgets::{Btn, Look, ellipsize, format_time};
use editor_core::project::{Clip, Edit, MediaAsset, PasteItem, TrackKind};
use editor_core::time::{TICKS_PER_SECOND, Time};
use editor_host::settings::AppSettings;
use editor_host::{Host, ProjectView};
use egui::{Align2, Color32, CornerRadius, Frame, Margin, Rect, Sense, Stroke, Ui, pos2, vec2};
use std::cell::RefCell;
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
    Media {
        id: String,
        name: String,
        video: bool,
    },
    /// Textvorlage (Index in [`crate::library::presets`])
    Text { preset: usize, name: String },
    Plugin {
        plugin: editor_host::plugins::PluginInfo,
    },
}

pub enum Thumb {
    Loading,
    Ready(egui::TextureHandle),
    None,
}

/// Hauptfenster als Elternfenster für Dialoge (sonst ist Meldori danach nicht mehr aktiv).
#[derive(Clone, Copy)]
pub struct Parent(
    raw_window_handle::RawWindowHandle,
    raw_window_handle::RawDisplayHandle,
);

impl raw_window_handle::HasWindowHandle for Parent {
    fn window_handle(
        &self,
    ) -> Result<raw_window_handle::WindowHandle<'_>, raw_window_handle::HandleError> {
        // SAFETY: das Hauptfenster lebt so lange wie die App
        Ok(unsafe { raw_window_handle::WindowHandle::borrow_raw(self.0) })
    }
}
impl raw_window_handle::HasDisplayHandle for Parent {
    fn display_handle(
        &self,
    ) -> Result<raw_window_handle::DisplayHandle<'_>, raw_window_handle::HandleError> {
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
    Png(PathBuf),
    /// Einstellungen, in die Warteschlange statt sofort
    Export(Box<editor_export::ExportSettings>, bool),
    /// Wiederherstellen nach einem Absturz?
    Recover(bool),
    /// Ergebnis einer Hintergrundaufgabe: Bearbeitung (und Hinweis)
    Edit(Box<Edit>, Option<String>),
    Toast(String),
    /// Untertitel-Spur als SRT speichern
    Srt(String, PathBuf),
    /// Plugin-Paket wählen → Installationsdialog
    Pack(PathBuf),
    CatalogFolder(PathBuf),
    DevFolder(PathBuf),
    ImportLut(PathBuf),
    /// Update-Prüfung: (still?, Ergebnis)
    UpdateChecked(bool, Result<Option<crate::updater::Available>, String>),
    /// Update geladen und geprüft → installieren
    UpdateReady(Result<PathBuf, String>),
}

/// Der Fenster-Griff wird nur an den Dialog weitergereicht (Windows erlaubt das aus jedem Thread).
unsafe impl Send for Parent {}

pub fn file_dialog(parent: Option<Parent>) -> rfd::FileDialog {
    match &parent {
        Some(p) => rfd::FileDialog::new().set_parent(p),
        None => rfd::FileDialog::new(),
    }
}

#[derive(Default)]
pub struct LinkUi {
    pub url: String,
    pub progress: Option<f32>,
    pub error: Option<String>,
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
    /// Messbild über der Vorschau (Profi-Modus).
    pub scope: Option<editor_host::scopes::Scope>,
    /// Offener Kurveneditor: Clip und Eigenschaft
    pub curve: Option<(String, editor_core::project::ParamName)>,
    /// J/K/L-Spulen: Geschwindigkeit (negativ = rückwärts, 0 = aus) und letzter Schritt.
    shuttle: (f64, Instant),
    pub side_tab: SideTab,
    pub preview: Preview,
    pub timeline: Timeline,
    pub dragged: Option<Dragged>,
    pub menu: Option<crate::menu::Menu>,
    pub overview: RefCell<crate::overview::Overview>,
    pub clipboard: Vec<PasteItem>,
    /// Laufende Hintergrundaufgaben an Clips (Rückwärts): Fortschritt 0–1
    pub clip_jobs: HashMap<String, f32>,
    pub settings: AppSettings,
    pub plugins: Vec<editor_host::plugins::PluginInfo>,
    /// Clip im Zuschnitt-Modus (Vorschau)
    pub crop_clip: Option<String>,
    fonts: Arc<std::sync::Mutex<Option<Vec<String>>>>,
    inspector: crate::inspector::Inspector,
    plugin_search: String,
    pub exporting: crate::dialogs::Exporting,
    /// Wartende Exporte mit dem Projektstand beim Einreihen
    pub export_queue: std::collections::VecDeque<(editor_export::ExportSettings, Arc<editor_core::project::Project>)>,
    export_dialog: crate::dialogs::ExportDialog,
    pub settings_open: bool,
    pub settings_about: bool,
    pub updater: crate::updater::Updater,
    pub plugin_manager_open: bool,
    started: bool,
    pub auto_ui: crate::automatik::AutoUi,
    pub subs: crate::subtitles::Subs,
    pub plugin_ui: crate::plugins_ui::PluginUi,
    handoff_check: Instant,
    mcp_running: bool,
    /// Link-Import: Dialog offen, Adresse, Fortschritt (Some = läuft), Fehler
    pub link: Option<LinkUi>,
    /// Marker umbenennen: (ID, Text)
    pub marker_edit: Option<(String, String)>,
    /// Einrasten (im Profi-Modus abschaltbar)
    pub snap_on: bool,
    toast: Option<(String, Instant, bool)>,
    thumbs: HashMap<String, Thumb>,
    thumb_tx: Sender<(String, Option<egui::ColorImage>)>,
    thumb_rx: Receiver<(String, Option<egui::ColorImage>)>,
    logo: Option<egui::TextureHandle>,
    /// Zuletzt geöffnete Projekte für den Startbildschirm (None = neu laden)
    recent: Option<Vec<PathBuf>>,
    /// Letzte Eingabe: kurz danach häufiger neu zeichnen (Vorschau holt neue Bilder)
    last_activity: Instant,
}

impl MeldoriApp {
    pub fn new(
        cc: &eframe::CreationContext,
        host: Arc<Host>,
        events: Receiver<(String, serde_json::Value)>,
    ) -> Self {
        let view = host.project_view();
        let (thumb_tx, thumb_rx) = channel();
        let logo = image::load_from_memory(include_bytes!("../icons/128x128.png"))
            .ok()
            .map(|i| {
                let i = i
                    .resize_exact(52, 52, image::imageops::FilterType::Lanczos3)
                    .to_rgba8();
                cc.egui_ctx.load_texture(
                    "logo",
                    egui::ColorImage::from_rgba_unmultiplied([52, 52], &i),
                    egui::TextureOptions::LINEAR,
                )
            });
        host.plugins.clear_lock();
        let settings = host.settings.get();
        crate::i18n::init(settings.language.as_deref());
        let plugins = editor_host::plugins::plugins_list(&host.plugins).plugins;
        let overview = RefCell::new(crate::overview::Overview::new(
            host.clone(),
            cc.egui_ctx.clone(),
        ));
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
            scope: None,
            curve: None,
            shuttle: (0.0, Instant::now()),
            side_tab: SideTab::Media,
            preview: Preview::default(),
            timeline: Timeline::default(),
            dragged: None,
            menu: None,
            overview,
            clipboard: vec![],
            clip_jobs: HashMap::new(),
            settings,
            plugins,
            crop_clip: None,
            fonts: Arc::default(),
            inspector: crate::inspector::Inspector::default(),
            plugin_search: String::new(),
            exporting: Default::default(),
            export_queue: Default::default(),
            export_dialog: Default::default(),
            settings_open: false,
            settings_about: false,
            updater: Default::default(),
            plugin_manager_open: false,
            started: false,
            auto_ui: Default::default(),
            subs: Default::default(),
            plugin_ui: Default::default(),
            handoff_check: Instant::now(),
            mcp_running: false,
            link: None,
            marker_edit: None,
            snap_on: true,
            toast: None,
            thumbs: HashMap::new(),
            thumb_tx,
            thumb_rx,
            logo,
            recent: None,
            last_activity: Instant::now(),
        }
    }

    // ------------------------------------------------------------ Befehle

    /// Installierte Schriftfamilien (beim ersten Aufruf im Hintergrund ermittelt).
    pub fn fonts(&self) -> Vec<String> {
        let mut g = self.fonts.lock().unwrap();
        match &*g {
            Some(f) => f.clone(),
            None => {
                *g = Some(vec![]);
                let (slot, ctx) = (self.fonts.clone(), self.ctx.clone());
                std::thread::spawn(move || {
                    let f = editor_host::plugins::fonts_list();
                    *slot.lock().unwrap() = Some(f);
                    ctx.request_repaint();
                });
                vec![]
            }
        }
    }

    pub fn catalog_has(&self, id: &str) -> bool {
        self.host.catalog_get().plugins.iter().any(|e| e.id == id)
    }

    /// Fehlendes Plugin aus dem Katalog holen (im Hintergrund).
    pub fn install_from_catalog(&mut self, id: &str) {
        let (host, id) = (self.host.clone(), id.to_string());
        std::thread::spawn(move || {
            let r = host.catalog_install(&id);
            host.emit("install-done", r.err());
        });
    }

    pub fn toast(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), Instant::now(), false));
    }

    /// Bestätigung (mit grünem Häkchen), z. B. „Clip geteilt“.
    pub fn toast_ok(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), Instant::now(), true));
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
        let ids: Vec<&str> = self
            .view
            .project
            .timeline
            .tracks
            .iter()
            .flat_map(|t| t.clips.iter().map(|c| c.id.as_str()))
            .collect();
        self.selection.retain(|s| ids.contains(&s.as_str()));
        self.last_activity = Instant::now();
    }

    /// Marker am Abspielkopf (Taste M).
    pub fn add_marker(&mut self) {
        let time = Time::from_seconds_f64(self.playhead);
        if self.edit(Edit::AddMarker { time, label: String::new() }) {
            self.toast_ok(t("marker.added"));
        }
    }

    /// Kapitelliste für die YouTube-Beschreibung in die Zwischenablage.
    pub fn copy_chapters(&mut self) {
        let text = self.view.project.timeline.youtube_chapters();
        self.ctx.copy_text(text);
        self.toast_ok(t("marker.copied"));
    }

    pub fn undo(&mut self) {
        let label = self.view.history.undo;
        self.view = self.host.undo();
        self.after_change();
        if let Some(l) = label {
            self.toast_ok(format!("{}: {l}", t("toast.undone")));
        }
    }

    pub fn redo(&mut self) {
        let label = self.view.history.redo;
        self.view = self.host.redo();
        self.after_change();
        if let Some(l) = label {
            self.toast_ok(format!("{}: {l}", t("toast.redone")));
        }
    }

    pub fn seek(&mut self, seconds: f64) {
        let s = seconds.max(0.0);
        self.playhead = s;
        let _ = self.host.playback.seek(s);
        self.last_activity = Instant::now();
    }

    /// J/K/L: −1 = rückwärts, 0 = anhalten, 1 = vorwärts. Mehrmals drücken spult schneller (bis 8×).
    pub fn shuttle(&mut self, dir: i32) {
        if self.duration() <= 0.0 {
            return;
        }
        let (cur, was_playing) = (self.shuttle.0, self.playing);
        if self.playing {
            let _ = self.host.playback.pause();
            self.playing = false;
        }
        self.shuttle = (0.0, Instant::now());
        let d = dir as f64;
        if dir == 0 {
        } else if cur * d > 0.0 {
            self.shuttle.0 = (cur * 2.0).clamp(-8.0, 8.0);
        } else if dir > 0 && was_playing {
            self.shuttle.0 = 2.0;
        } else if dir > 0 {
            let _ = self.host.playback.play();
            self.playing = true;
        } else {
            self.shuttle.0 = -1.0;
        }
        self.last_activity = Instant::now();
    }

    /// Spulen fortsetzen (jedes Bild).
    fn shuttle_tick(&mut self, ctx: &egui::Context) {
        let (rate, last) = self.shuttle;
        if rate == 0.0 {
            return;
        }
        let dt = last.elapsed().as_secs_f64().min(0.1);
        self.shuttle.1 = Instant::now();
        let to = (self.playhead + rate * dt).clamp(0.0, self.duration());
        self.seek(to);
        if to <= 0.0 || to >= self.duration() {
            self.shuttle.0 = 0.0;
        }
        ctx.request_repaint();
    }

    pub fn duration(&self) -> f64 {
        self.view.project.timeline.duration().as_seconds_f64()
    }

    pub fn toggle_play(&mut self) {
        self.shuttle.0 = 0.0;
        if self.duration() <= 0.0 {
            return;
        }
        let _ = if self.playing {
            self.host.playback.pause()
        } else {
            self.host.playback.play()
        };
        self.playing = !self.playing;
    }

    fn import(&mut self, paths: Vec<PathBuf>) -> Vec<String> {
        if paths.is_empty() {
            return vec![];
        }
        let r = self.host.import_media(paths);
        self.view = r.view;
        if !r.failed.is_empty() {
            let names: Vec<String> = r
                .failed
                .iter()
                .map(|f| {
                    f.path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default()
                })
                .collect();
            self.toast(format!("{} {}", t("media.failed"), names.join(", ")));
        }
        r.imported
    }

    /// Dialog in eigenem Thread öffnen: die Oberfläche läuft weiter (ein blockierender Dialog
    /// mitten im Zeichnen lässt egui den nächsten Mausdruck verlieren). Ergebnis über [`Self::poll`].
    /// Längere Arbeit (Messen) im Hintergrund; das Ergebnis kommt wie ein Dialog zurück.
    /// Proxy-Dateien im Hintergrund erzeugen (`None` = alle Videos).
    pub fn create_proxies(&mut self, ids: Option<Vec<String>>) {
        self.toast_ok(t("proxy.started"));
        self.run_background(move |host| match host.create_proxies(ids, |_, _, _| {}) {
            Ok(0) => DialogDone::Toast(t("proxy.none")),
            Ok(n) => DialogDone::Toast(t("proxy.done").replace("{n}", &n.to_string())),
            Err(e) => DialogDone::Toast(e),
        });
    }

    pub fn run_background(&mut self, f: impl FnOnce(Arc<Host>) -> DialogDone + Send + 'static) {
        self.auto_ui.busy = true;
        let (host, tx, ctx) = (self.host.clone(), self.dialog_tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(Some(f(host)));
            ctx.request_repaint();
        });
    }

    pub fn spawn_dialog_pub(
        &mut self,
        f: impl FnOnce(Option<Parent>) -> Option<DialogDone> + Send + 'static,
    ) {
        self.spawn_dialog(f)
    }

    fn spawn_dialog(
        &mut self,
        f: impl FnOnce(Option<Parent>) -> Option<DialogDone> + Send + 'static,
    ) {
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
            let exts = [
                "mp4", "mov", "mkv", "webm", "avi", "m4v", "mp3", "wav", "m4a", "aac", "flac",
                "ogg", "opus", "png", "jpg", "jpeg", "webp", "gif", "bmp",
            ];
            file_dialog(parent)
                .add_filter(filter, &exts)
                .pick_files()
                .map(DialogDone::Import)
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
            file_dialog(parent)
                .add_filter("Meldori", &["meld"])
                .pick_file()
                .map(DialogDone::Open)
        });
    }

    /// Projekt aus einer Datei öffnen (Doppelklick); fragt bei ungespeicherten Änderungen.
    fn open_path(&mut self, path: PathBuf) {
        if self.view.history.dirty {
            self.spawn_dialog(move |parent| {
                confirm_discard(parent).then_some(DialogDone::Open(path))
            });
        } else {
            self.do_open(path);
        }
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
            self.spawn_dialog(|parent| {
                file_dialog(parent)
                    .add_filter("Meldori", &["meld"])
                    .set_file_name("Projekt.meld")
                    .save_file()
                    .map(DialogDone::Save)
            });
        } else {
            self.do_save(None);
        }
    }

    /// Aktuelles Bild als PNG speichern (Dateidialog).
    pub fn save_png(&mut self) {
        let name = self
            .view
            .file
            .as_ref()
            .and_then(|f| f.file_stem())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Meldori".into());
        self.spawn_dialog(move |parent| {
            file_dialog(parent)
                .add_filter("PNG", &["png"])
                .set_file_name(format!("{name}.png"))
                .save_file()
                .map(DialogDone::Png)
        });
    }

    /// Export starten: erst Dateiname wählen
    pub fn start_export(&mut self, tpl: editor_export::ExportSettings, ext: &'static str, queue: bool) {
        let name = self
            .view
            .file
            .as_ref()
            .and_then(|f| f.file_stem())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Meldori-Export".into());
        self.spawn_dialog(move |parent| {
            let path = file_dialog(parent)
                .add_filter(ext.to_uppercase(), &[ext])
                .set_file_name(format!("{name}.{ext}"))
                .save_file()?;
            Some(DialogDone::Export(
                Box::new(editor_export::ExportSettings { path, ..tpl }),
                queue,
            ))
        });
    }

    /// Nach Updates suchen (still: ohne Meldung, wenn keins da ist)
    pub fn check_update(&mut self, quiet: bool) {
        if self.updater.checking {
            return;
        }
        self.updater.checking = true;
        self.updater.error = None;
        let (tx, ctx) = (self.dialog_tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let r = crate::updater::check(editor_host::APP_VERSION);
            let _ = tx.send(Some(DialogDone::UpdateChecked(quiet, r)));
            ctx.request_repaint();
        });
    }

    /// Verfügbares Update laden, prüfen und installieren
    pub fn install_update(&mut self) {
        let Some(a) = self.updater.available.clone() else {
            return;
        };
        self.updater.downloading = Some(0.0);
        let (tx, ctx, host) = (self.dialog_tx.clone(), self.ctx.clone(), self.host.clone());
        std::thread::spawn(move || {
            let c2 = ctx.clone();
            let r = crate::updater::download(&a, |f| {
                host.emit("update-progress", f);
                c2.request_repaint();
            });
            let _ = tx.send(Some(DialogDone::UpdateReady(r)));
            ctx.request_repaint();
        });
    }

    /// Beim Start: Wiederherstellung anbieten, Profi-Hinweis, beim Start übergebene Dateien
    fn on_start(&mut self) {
        if self.host.recovery_available() {
            let text = t("file.recover");
            self.spawn_dialog(move |parent| {
                let d = rfd::MessageDialog::new()
                    .set_title("Meldori")
                    .set_description(text)
                    .set_buttons(rfd::MessageButtons::YesNo);
                let d = match &parent {
                    Some(p) => d.set_parent(p),
                    None => d,
                };
                Some(DialogDone::Recover(
                    d.show() == rfd::MessageDialogResult::Yes,
                ))
            });
        }
        if !self.settings.pro_hint_shown && !self.settings.pro_mode {
            self.toast(t("settings.proIntro"));
            self.save_settings(AppSettings {
                pro_hint_shown: true,
                ..self.settings.clone()
            });
        }
        self.apply_mcp();
        if self.settings.check_updates && !cfg!(debug_assertions) {
            self.check_update(true);
        }
        for f in self.host.take_pending_files() {
            if f.extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("meld"))
            {
                self.do_open(f);
            } else if f
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("meldpack"))
            {
                self.request_install(f);
            }
        }
    }

    fn plugin_ui_set_location(&mut self, loc: String) {
        self.plugin_ui = crate::plugins_ui::PluginUi::default();
        self.plugin_manager_open = true;
        let host = self.host.clone();
        std::thread::spawn(move || {
            let _ = host.catalog_set_location(Some(loc));
            host.emit("catalog-changed", ());
        });
    }

    pub fn save_settings(&mut self, s: AppSettings) {
        let mcp_before = self.settings.mcp_enabled;
        match self.host.settings_set(s) {
            Ok(()) => self.settings = self.host.settings.get(),
            Err(e) => self.toast(e),
        }
        if self.settings.mcp_enabled != mcp_before {
            self.apply_mcp();
        }
    }

    /// Live-Steuerung (MCP) nach der Einstellung an- oder ausschalten
    fn apply_mcp(&mut self) {
        if self.settings.mcp_enabled {
            if !self.mcp_running {
                match editor_host::remote::serve_live(&self.host) {
                    Ok(()) => self.mcp_running = true,
                    Err(e) => self.toast(e),
                }
            }
        } else {
            editor_host::remote::stop_live(&self.host);
            self.mcp_running = false;
        }
    }

    fn do_save(&mut self, path: Option<PathBuf>) {
        match self.host.project_save(path) {
            Ok(v) => {
                self.view = v;
                self.toast_ok(t("file.saved"));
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
                let (host, id, tx, ctx) = (
                    self.host.clone(),
                    m.id.clone(),
                    self.thumb_tx.clone(),
                    ctx.clone(),
                );
                std::thread::spawn(move || {
                    let img = host
                        .media_thumbnail(&id)
                        .ok()
                        .and_then(|jpeg| image::load_from_memory(&jpeg).ok())
                        .map(|i| {
                            let i = i.to_rgba8();
                            egui::ColorImage::from_rgba_unmultiplied(
                                [i.width() as usize, i.height() as usize],
                                &i,
                            )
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
            // Ergebnis aus einem Hintergrund-Thread: sofort neu zeichnen (Hinweis, geänderte Timeline)
            ctx.request_repaint();
            self.last_activity = Instant::now();
            if !matches!(
                done,
                Some(DialogDone::Edit(..)) | Some(DialogDone::Toast(_))
            ) {
                self.dialog_open = false;
            }
            match done {
                Some(DialogDone::Import(files)) => {
                    self.import(files);
                }
                Some(DialogDone::New) => self.do_new(),
                Some(DialogDone::Open(p)) => self.do_open(p),
                Some(DialogDone::Save(p)) => self.do_save(Some(p)),
                Some(DialogDone::Export(s, queue)) if queue || self.exporting.running => {
                    self.export_queue.push_back((*s, Arc::new(self.host.editor.project())));
                    self.toast_ok(format!("{} ({})", t("export.queued"), self.export_queue.len()));
                }
                Some(DialogDone::Export(s, _)) => {
                    self.exporting = crate::dialogs::Exporting {
                        open: true,
                        running: true,
                        ..Default::default()
                    };
                    if let Err(e) = self.host.export_start(*s) {
                        self.exporting.running = false;
                        self.exporting.error = Some(e);
                    }
                }
                Some(DialogDone::Edit(e, msg)) => {
                    self.auto_ui.busy = false;
                    if self.edit(*e)
                        && let Some(m) = msg
                    {
                        self.toast(m);
                    }
                }
                Some(DialogDone::Pack(p)) => self.request_install(p),
                Some(DialogDone::UpdateChecked(quiet, r)) => {
                    self.updater.checking = false;
                    match r {
                        Ok(Some(a)) => {
                            self.updater.available = Some(a);
                            if !quiet {
                                self.updater.dialog = true;
                            }
                        }
                        Ok(None) if !quiet => self.toast(t("update.none")),
                        Err(e) if !quiet => self.updater.error = Some(e),
                        _ => {}
                    }
                }
                Some(DialogDone::UpdateReady(r)) => {
                    self.updater.downloading = None;
                    match r.and_then(|p| crate::updater::run_installer(&p)) {
                        Ok(()) => {
                            // Sauber beenden: der Installer ersetzt die Dateien und startet neu
                            self.host.shutdown();
                            std::process::exit(0);
                        }
                        Err(e) => self.updater.error = Some(e),
                    }
                }
                Some(DialogDone::CatalogFolder(p)) => {
                    let loc = p.display().to_string();
                    self.plugin_ui_set_location(loc);
                }
                Some(DialogDone::ImportLut(p)) => match self.host.plugins.import_lut(&p) {
                    Ok(_) => {
                        self.plugins = editor_host::plugins::plugins_list(&self.host.plugins).plugins;
                        self.toast_ok(t("lut.imported"));
                    }
                    Err(e) => self.toast(e),
                },
                Some(DialogDone::DevFolder(p)) => {
                    if let Err(e) = self.host.dev_folder_set(Some(p)) {
                        self.toast(e);
                    }
                }
                Some(DialogDone::Srt(track, path)) => match self.host.subtitles_srt(&track, path) {
                    Ok(()) => self.toast(t("subs.srtSaved")),
                    Err(e) => self.toast(e),
                },
                Some(DialogDone::Toast(m)) => {
                    self.auto_ui.busy = false;
                    self.toast(m);
                }
                Some(DialogDone::Recover(yes)) => {
                    if yes {
                        match self.host.recovery_restore() {
                            Ok(v) => self.view = v,
                            Err(e) => self.toast(e),
                        }
                    } else {
                        self.host.recovery_discard();
                    }
                }
                Some(DialogDone::Png(p)) => {
                    let (host, at) = (self.host.clone(), self.playhead);
                    std::thread::spawn(move || {
                        let r = host.export_frame_png(&p, at, 1080);
                        host.emit("png-done", r.err());
                    });
                }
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
        self.overview.borrow_mut().poll(ctx);
        if self.handoff_check.elapsed() > Duration::from_millis(500) {
            self.handoff_check = Instant::now();
            for f in crate::instance::take_handoff(&self.host.paths.data) {
                match f
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|e| e.to_ascii_lowercase())
                    .as_deref()
                {
                    Some("meld") => self.open_path(f),
                    Some("meldpack") => self.request_install(f),
                    _ => {}
                }
            }
        }
        while let Ok((name, payload)) = self.events.try_recv() {
            let clip = payload
                .get("clipId")
                .and_then(|v| v.as_str())
                .map(str::to_string);
            match name.as_str() {
                "reverse-progress" => {
                    if let Some(id) = clip {
                        let (d, tot) = (
                            payload["done"].as_f64().unwrap_or(0.0),
                            payload["total"].as_f64().unwrap_or(1.0).max(1.0),
                        );
                        self.clip_jobs.insert(id, (d / tot) as f32);
                    }
                }
                "reverse-done" => {
                    if let Some(id) = clip {
                        self.clip_jobs.remove(&id);
                    }
                    if let Some(e) = payload.get("error").and_then(|e| e.as_str()) {
                        self.toast(e.to_string());
                    }
                    self.view = self.host.project_view();
                }
                "plugins-changed" | "catalog-changed" => {
                    self.view = self.host.project_view();
                    self.plugins = editor_host::plugins::plugins_list(&self.host.plugins).plugins;
                    if name == "catalog-changed" {
                        self.catalog_event(&name, &payload);
                    } else {
                        self.plugin_ui.catalog = None;
                    }
                }
                "catalog-install-done" => self.catalog_event(&name, &payload),
                "link-progress" => {
                    if let Some(l) = &mut self.link {
                        l.progress = payload.as_f64().map(|f| f as f32);
                    }
                }
                "link-done" => {
                    self.view = self.host.project_view();
                    let err = payload
                        .get("error")
                        .and_then(|e| e.as_str())
                        .map(str::to_string);
                    let n = payload
                        .get("imported")
                        .and_then(|v| v.as_array())
                        .map_or(0, |a| a.len());
                    match (&mut self.link, err) {
                        (Some(l), Some(e)) if !e.contains("abgebrochen") => {
                            l.progress = None;
                            l.error = Some(e);
                        }
                        _ => {
                            self.link = None;
                            if n > 0 {
                                self.toast(t("link.done"));
                            }
                        }
                    }
                }
                "mcp-changed" => {
                    self.view = self.host.project_view();
                    self.after_change();
                }
                "update-progress" => self.updater.downloading = payload.as_f64().map(|f| f as f32),
                "export-progress" | "export-done" | "export-error" => {
                    self.exporting.event(&name, &payload);
                    if name == "export-error" && payload.get("cancelled").and_then(|v| v.as_bool()) == Some(true) {
                        self.export_queue.clear();
                    } else if name != "export-progress"
                        && let Some((s, project)) = self.export_queue.pop_front()
                    {
                        let open = self.exporting.open;
                        self.exporting = crate::dialogs::Exporting { open, running: true, ..Default::default() };
                        if let Err(e) = self.host.export_project(project, s) {
                            self.exporting.running = false;
                            self.exporting.error = Some(e);
                        }
                    }
                }
                "subtitles-progress" | "subtitles-done" | "model-progress" | "model-done" => {
                    self.subtitles_event(&name, &payload)
                }
                "png-done" => match payload.as_str() {
                    Some(e) => self.toast(e.to_string()),
                    None => self.toast(t("export.pngSaved")),
                },
                "install-done" => {
                    if let Some(e) = payload.as_str() {
                        self.toast(e.to_string());
                    }
                }
                _ => {}
            }
        }
        if let Some((_, since, _)) = &self.toast
            && since.elapsed() > Duration::from_millis(3500)
        {
            self.toast = None;
        }
        // Dateien aus dem Explorer: importieren; über der Timeline dort ablegen
        let mut dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .collect()
        });
        if let Some(pack) = dropped
            .iter()
            .find(|p| {
                p.extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("meldpack"))
            })
            .cloned()
        {
            self.request_install(pack);
            dropped.retain(|p| {
                !p.extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("meldpack"))
            });
        }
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
        if del {
            self.remove(false);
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
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::M)) {
            self.add_marker();
        }
        for (key, dir) in [(Key::J, -1), (Key::K, 0), (Key::L, 1)] {
            if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, key)) {
                self.shuttle(dir);
            }
        }
        self.shuttle_tick(ctx);
        if new {
            self.new_project();
        }
        // Eingefügter Text, der ein Link ist → Link importieren
        let pasted = ctx.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::Paste(s) if s.trim().starts_with("http") => Some(s.trim().to_string()),
                _ => None,
            })
        });
        if let Some(url) = pasted
            && self.link.is_none()
        {
            self.link = Some(LinkUi {
                url,
                ..Default::default()
            });
            return;
        }
        let ctrl = Modifiers::CTRL;
        let k = ctx.input_mut(|i| {
            [
                i.consume_key(ctrl, Key::C),
                i.consume_key(ctrl, Key::X),
                i.consume_key(ctrl, Key::V),
                i.consume_key(ctrl, Key::D),
                i.consume_key(ctrl, Key::A),
                i.consume_key(Modifiers::NONE, Key::ArrowLeft),
                i.consume_key(Modifiers::NONE, Key::ArrowRight),
                i.consume_key(Modifiers::SHIFT, Key::ArrowLeft),
                i.consume_key(Modifiers::SHIFT, Key::ArrowRight),
                i.consume_key(Modifiers::NONE, Key::Home),
                i.consume_key(Modifiers::NONE, Key::End),
                i.consume_key(Modifiers::NONE, Key::Plus)
                    || i.consume_key(Modifiers::NONE, Key::Equals),
                i.consume_key(Modifiers::NONE, Key::Minus),
                i.consume_key(Modifiers::SHIFT, Key::Delete),
                i.consume_key(Modifiers::NONE, Key::Backspace),
            ]
        });
        if k[0] {
            self.copy();
        }
        if k[1] {
            self.cut();
        }
        if k[2] {
            self.paste(None, None);
        }
        if k[3] {
            self.duplicate();
        }
        if k[4] {
            self.select_all();
        }
        if k[5] {
            self.step(-1);
        }
        if k[6] {
            self.step(1);
        }
        if k[7] {
            self.seek(self.playhead - 1.0);
        }
        if k[8] {
            self.seek(self.playhead + 1.0);
        }
        if k[9] {
            self.seek(0.0);
        }
        if k[10] {
            self.seek(self.duration());
        }
        if k[11] {
            self.timeline.zoom(1.25);
        }
        if k[12] {
            self.timeline.zoom(0.8);
        }
        if k[13] {
            self.remove(true);
        }
        if k[14] {
            self.remove(false);
        }
    }

    // ------------------------------------------------------------ Zwischenablage

    fn selected_items(&self) -> Vec<PasteItem> {
        self.view
            .project
            .timeline
            .tracks
            .iter()
            .flat_map(|t| {
                t.clips
                    .iter()
                    .filter(|c| self.selection.contains(&c.id))
                    .map(|c| PasteItem {
                        track_id: t.id.clone(),
                        clip: c.clone(),
                    })
            })
            .collect()
    }

    fn all_clip_ids(&self) -> Vec<String> {
        self.view
            .project
            .timeline
            .tracks
            .iter()
            .flat_map(|t| t.clips.iter().map(|c| c.id.clone()))
            .collect()
    }

    /// Nach einer Bearbeitung: die neu entstandenen Clips auswählen.
    fn select_new(&mut self, before: &[String]) {
        let added: Vec<String> = self
            .all_clip_ids()
            .into_iter()
            .filter(|id| !before.contains(id))
            .collect();
        if !added.is_empty() {
            self.selection = added;
        }
    }

    pub fn copy(&mut self) -> bool {
        let items = self.selected_items();
        if items.is_empty() {
            return false;
        }
        let n = items.len();
        self.clipboard = items;
        self.toast_ok(t("timeline.copied").replace("{n}", &n.to_string()));
        true
    }

    pub fn cut(&mut self) {
        if self.copy() {
            self.remove(false);
        }
    }

    /// Einfügen bei `at` (Standard: Abspielkopf); neue Clips werden ausgewählt.
    pub fn paste(&mut self, at: Option<i64>, target_track: Option<String>) {
        if self.clipboard.is_empty() {
            self.toast(t("timeline.clipboardEmpty"));
            return;
        }
        let before = self.all_clip_ids();
        let start = Time(at.unwrap_or((self.playhead * TICKS_PER_SECOND as f64) as i64));
        if self.edit(Edit::PasteClips {
            items: self.clipboard.clone(),
            start,
            target_track,
        }) {
            self.select_new(&before);
        }
    }

    /// Auswahl direkt hinter sich selbst kopieren.
    pub fn duplicate(&mut self) {
        let items = self.selected_items();
        let Some(end) = items.iter().map(|i| i.clip.end()).max() else {
            return;
        };
        let before = self.all_clip_ids();
        if self.edit(Edit::PasteClips {
            items,
            start: end,
            target_track: None,
        }) {
            self.select_new(&before);
        }
    }

    pub fn select_all(&mut self) {
        self.selection = self.all_clip_ids();
    }

    pub fn remove(&mut self, ripple: bool) {
        if self.selection.is_empty() {
            return;
        }
        let ids = self.selection.clone();
        let n = ids.len();
        if self.edit(Edit::DeleteClips {
            clip_ids: ids,
            ripple,
        }) {
            self.selection.clear();
            self.toast_ok(t("toast.deleted").replace("{n}", &n.to_string()));
        }
    }

    /// Rückwärts an/aus; Anschalten rechnet im Hintergrund (Fortschritt am Clip).
    pub fn toggle_reverse(&mut self, clip_id: &str, reversed: bool) {
        if !reversed {
            self.clip_jobs.insert(clip_id.to_string(), 0.0);
        }
        match editor_host::reverse::clip_reverse(&self.host, clip_id.to_string()) {
            Ok(()) if reversed => self.view = self.host.project_view(),
            Ok(()) => {}
            Err(e) => {
                self.clip_jobs.remove(clip_id);
                self.toast(e);
            }
        }
    }

    /// Abspielkopf um Bilder verschieben.
    pub fn step(&mut self, frames: i64) {
        let fd = self
            .view
            .project
            .settings
            .frame_rate
            .frame_duration()
            .map_or(1.0 / 30.0, |d| d.as_seconds_f64());
        self.seek(self.playhead + frames as f64 * fd);
    }

    pub fn selected_clips(&self) -> Vec<Clip> {
        self.view
            .project
            .timeline
            .tracks
            .iter()
            .flat_map(|t| t.clips.iter())
            .filter(|c| self.selection.contains(&c.id))
            .cloned()
            .collect()
    }

    /// Clips unter dem Abspielkopf teilen (ausgewählte, sonst alle).
    pub fn split(&mut self) {
        let at = Time::from_seconds_f64(self.playhead);
        let all = self
            .view
            .project
            .timeline
            .tracks
            .iter()
            .flat_map(|t| t.clips.iter());
        let pool: Vec<_> = if self.selection.is_empty() {
            all.collect()
        } else {
            all.filter(|c| self.selection.contains(&c.id)).collect()
        };
        let edits: Vec<Edit> = pool
            .iter()
            .filter(|c| c.start < at && at < c.end())
            .map(|c| Edit::SplitClip {
                clip_id: c.id.clone(),
                at,
            })
            .collect();
        if edits.is_empty() {
            self.toast(t("timeline.nothingToSplit"));
        } else if self.edit(Edit::Batch { edits }) {
            self.toast_ok(t("toast.split"));
        }
    }

    // ------------------------------------------------------------ Bereiche

    fn header(&mut self, ui: &mut Ui) {
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            if let Some(logo) = &self.logo {
                ui.add(egui::Image::new((logo.id(), vec2(26.0, 26.0))));
            }
            ui.label(
                egui::RichText::new("Meldori")
                    .font(theme::semibold(16.0))
                    .color(TEXT),
            );
            let name = self
                .view
                .file
                .as_ref()
                .and_then(|f| f.file_name())
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| t("file.untitled"));
            let dirty = if self.view.history.dirty { "• " } else { "" };
            ui.label(
                egui::RichText::new(format!("{dirty}{name}"))
                    .font(theme::font(13.0))
                    .color(MUTED),
            );
            ui.add_space(8.0 - 10.0 + 10.0 - 4.0);
            ui.spacing_mut().item_spacing.x = 6.0;
            if Btn::new(t("file.new")).tooltip("Strg+N").show(ui).clicked() {
                self.new_project();
            }
            if Btn::new(t("file.open"))
                .tooltip("Strg+O")
                .show(ui)
                .clicked()
            {
                self.open_project();
            }
            if Btn::new(t("file.save"))
                .tooltip("Strg+S")
                .show(ui)
                .clicked()
            {
                self.save_project(false);
            }
            // Trenner
            let (r, _) = ui.allocate_exact_size(vec2(9.0, 20.0), Sense::hover());
            ui.painter().rect_filled(
                Rect::from_center_size(r.center(), vec2(1.0, 20.0)),
                CornerRadius::ZERO,
                BORDER,
            );
            let h = self.view.history.clone();
            if Btn::new("↶")
                .font(theme::font(17.0))
                .pad(12.0, 3.0)
                .enabled(h.undo.is_some())
                .tooltip(format!(
                    "{}: {} (Strg+Z)",
                    t("edit.undo"),
                    h.undo.unwrap_or("–")
                ))
                .show(ui)
                .clicked()
            {
                self.undo();
            }
            if Btn::new("↷")
                .font(theme::font(17.0))
                .pad(12.0, 3.0)
                .enabled(h.redo.is_some())
                .tooltip(format!(
                    "{}: {} (Strg+Y)",
                    t("edit.redo"),
                    h.redo.unwrap_or("–")
                ))
                .show(ui)
                .clicked()
            {
                self.redo();
            }
            if Btn::new("✂")
                .tooltip(format!("{} (S)", t("edit.split")))
                .show(ui)
                .clicked()
            {
                self.split();
            }
            // rechte Seite
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                if Btn::new("⚙")
                    .tooltip(t("settings.title"))
                    .show(ui)
                    .clicked()
                {
                    self.settings_open = true;
                }
                let export_label = if self.exporting.running && self.exporting.progress.is_some() {
                    format!("{} {} %", t("export.title"), self.exporting.percent())
                } else {
                    t("export.button")
                };
                if Btn::new(export_label)
                    .look(Look::Primary)
                    .show(ui)
                    .clicked()
                {
                    self.exporting.open = true;
                }
                if let Some(a) = &self.updater.available
                    && !self.updater.dialog
                    && Btn::new(t("update.badge").replace("{v}", &a.version))
                        .look(Look::Primary)
                        .show(ui)
                        .clicked()
                {
                    self.updater.dialog = true;
                }
                let dot = self
                    .plugin_ui
                    .catalog
                    .as_ref()
                    .is_some_and(|c| !c.updates.is_empty());
                let r = Btn::new(t("plugins.button"))
                    .tooltip(if dot {
                        t("catalog.updatesAvailable")
                    } else {
                        String::new()
                    })
                    .show(ui);
                if dot {
                    ui.painter().circle_filled(
                        pos2(r.rect.right() - 9.0, r.rect.center().y),
                        3.5,
                        theme::BAD,
                    );
                }
                if r.clicked() {
                    self.plugin_manager_open = true;
                }
                self.format_selects(ui);
            });
        });
    }

    /// Projektformat (zwei Auswahlfelder wie bisher, 12 px).
    fn format_selects(&mut self, ui: &mut Ui) {
        let s = &self.view.project.settings;
        let fps = s.frame_rate.num as f64 / s.frame_rate.den as f64;
        let fps_label = if (fps - fps.round()).abs() < 0.01 {
            format!("{} fps", fps.round())
        } else {
            format!("{fps:.2} fps")
        };
        let (w, h) = (s.width, s.height);
        let ratio = match (w * 9 == h * 16, w * 16 == h * 9, w == h, w * 5 == h * 4) {
            (true, ..) => "16:9",
            (_, true, ..) => "9:16",
            (_, _, true, _) => "1:1",
            (.., true) => "4:5",
            _ => "",
        };
        ui.spacing_mut().item_spacing.x = 4.0;
        // Schmales Fenster: kürzere Beschriftung, damit nichts die Knöpfe links überdeckt
        let compact = ui.available_width() < 80.0 + 126.0 + 4.0 + 16.0;
        let fr = s.frame_rate;
        if select_like(ui, &fps_label, if compact { 70.0 } else { 80.0 }).clicked() {
            let rates: [(&str, u32, u32); 6] = [
                ("24", 24, 1),
                ("25", 25, 1),
                ("29,97", 30000, 1001),
                ("30", 30, 1),
                ("50", 50, 1),
                ("60", 60, 1),
            ];
            let items = rates
                .iter()
                .map(|&(n, num, den)| {
                    crate::menu::Item::act(format!("{n} fps"), move |a: &mut MeldoriApp| {
                        a.set_format(w, h, num, den)
                    })
                    .checked(fr.num == num && fr.den == den)
                })
                .collect();
            self.menu_below(ui, items);
        }
        let label = match (ratio.is_empty(), compact) {
            (true, _) => format!("{w}×{h}"),
            (false, true) => ratio.to_string(),
            (false, false) => format!("{ratio} · {w}×{h}"),
        };
        let resp = select_like(ui, &label, if compact { 70.0 } else { 126.0 });
        let resp = if compact { resp.on_hover_text(format!("{w}×{h}")) } else { resp };
        if resp.clicked() {
            let formats: [(&str, u32, u32); 6] = [
                ("16:9", 1920, 1080),
                ("9:16", 1080, 1920),
                ("1:1", 1080, 1080),
                ("4:5", 1080, 1350),
                ("4:3", 1440, 1080),
                ("21:9", 2560, 1080),
            ];
            let items = formats
                .iter()
                .map(|&(n, fw, fh)| {
                    crate::menu::Item::act(
                        format!("{n} · {fw}×{fh}"),
                        move |a: &mut MeldoriApp| a.set_format(fw, fh, fr.num, fr.den),
                    )
                    .checked(fw == w && fh == h)
                })
                .collect();
            self.menu_below(ui, items);
        }
    }

    /// Menü unter dem zuletzt gezeichneten Element öffnen
    fn menu_below(&mut self, ui: &Ui, items: Vec<crate::menu::Item>) {
        let r = ui.min_rect();
        let pos = ui
            .ctx()
            .input(|i| i.pointer.interact_pos())
            .map_or(r.left_bottom(), |p| pos2(p.x - 20.0, r.bottom() + 4.0));
        self.menu = crate::menu::Menu::new(ui.ctx(), pos, items);
    }

    /// Projektformat ändern; bei anderem Seitenverhältnis Anpassen anbieten.
    pub fn set_format(&mut self, w: u32, h: u32, num: u32, den: u32) {
        let s = &self.view.project.settings;
        let before = s.width as f64 / s.height as f64;
        match self.host.project_set_format(w, h, num, den) {
            Ok(v) => self.view = v,
            Err(e) => return self.toast(e),
        }
        let p = &self.view.project;
        let video = p.timeline.tracks.iter().any(|t| {
            t.kind == TrackKind::Video && t.clips.iter().any(|c| crate::automatik::has_video(p, c))
        });
        if video && (before - w as f64 / h as f64).abs() > 0.01 {
            self.auto_ui.adapt = true;
        }
    }

    fn sidebar(&mut self, ui: &mut Ui) {
        Frame::new()
            .inner_margin(Margin {
                left: 10,
                right: 10,
                top: 10,
                bottom: 0,
            })
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    let tabs = [
                        (SideTab::Media, t("media.title")),
                        (SideTab::Text, t("text.tab")),
                        (SideTab::Effects, t("plugins.effects")),
                        (SideTab::Transitions, t("plugins.transitions")),
                        (SideTab::Audio, t("plugins.audio")),
                    ];
                    // Jeder Reiter: Textbreite plus gleicher Anteil am Rest, damit die Reihe
                    // links und rechts genau am Rand endet (lange Wörter wie „Übergänge“)
                    let text_w: Vec<f32> = tabs
                        .iter()
                        .map(|(_, l)| ui.painter().layout_no_wrap(l.clone(), theme::font(12.0), TEXT).size().x + 2.0)
                        .collect();
                    let extra = ((ui.available_width() - 4.0 * 4.0 - text_w.iter().sum::<f32>()) / 5.0).max(0.0);
                    for ((tab, label), tw) in tabs.into_iter().zip(text_w) {
                        if Btn::new(label)
                            .font(theme::font(12.0))
                            .pad(0.0, 5.0)
                            .min_width(tw + extra)
                            .look(Look::Tab {
                                active: self.side_tab == tab,
                            })
                            .show(ui)
                            .clicked()
                        {
                            self.side_tab = tab;
                        }
                    }
                });
            });
        match self.side_tab {
            SideTab::Media => self.media_pool(ui),
            SideTab::Text => {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        Frame::new()
                            .inner_margin(Margin::symmetric(16, 12))
                            .show(ui, |ui| self.text_library(ui));
                    });
            }
            tab => {
                let kind = match tab {
                    SideTab::Effects => editor_plugin_api::PluginKind::VideoEffect,
                    SideTab::Transitions => editor_plugin_api::PluginKind::Transition,
                    _ => editor_plugin_api::PluginKind::AudioEffect,
                };
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        Frame::new()
                            .inner_margin(Margin::symmetric(16, 12))
                            .show(ui, |ui| {
                                // Profi-Modus: eigene Farb-LUTs (.cube) als Effekte
                                if kind == editor_plugin_api::PluginKind::VideoEffect && self.settings.pro_mode && Btn::new(format!("🎨 {}", t("lut.import"))).tooltip(t("lut.hint")).show(ui).clicked() {
                                    self.spawn_dialog(|p| file_dialog(p).add_filter("LUT", &["cube"]).pick_file().map(DialogDone::ImportLut));
                                }
                                if kind == editor_plugin_api::PluginKind::AudioEffect && self.settings.pro_mode {
                                    crate::mixer::show(ui, self);
                                }
                                self.plugin_browser(ui, kind, true)
                            });
                    });
            }
        }
    }

    fn text_library(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing.y = 8.0;
        ui.add(
            egui::Label::new(
                egui::RichText::new(t("text.hint"))
                    .font(theme::font(12.0))
                    .color(MUTED),
            )
            .wrap(),
        );
        ui.spacing_mut().item_spacing.y = 6.0;
        for (i, p) in crate::library::presets().iter().enumerate() {
            let w = ui.available_width();
            let (r, resp) = ui.allocate_exact_size(vec2(w, 35.0), Sense::click_and_drag());
            tile(ui, r, resp.hovered(), "T", &p.label, true);
            if resp.double_clicked() {
                crate::library::add_text_preset(self, p, None, None);
            }
            if resp.drag_started() {
                self.dragged = Some(Dragged::Text {
                    preset: i,
                    name: p.label.clone(),
                });
            }
        }
        ui.add_space(8.0);
        ui.label(egui::RichText::new(t("text.shapes")).font(theme::semibold(13.0)));
        self.plugin_browser(ui, editor_plugin_api::PluginKind::Generator, false);
    }

    /// Liste der Plugins einer Art (zwei Spalten), mit Suche und Hinweis.
    fn plugin_browser(
        &mut self,
        ui: &mut Ui,
        kind: editor_plugin_api::PluginKind,
        with_search: bool,
    ) {
        use editor_plugin_api::PluginKind;
        ui.spacing_mut().item_spacing.y = 8.0;
        if with_search {
            ui.add(
                egui::TextEdit::singleline(&mut self.plugin_search)
                    .hint_text(t("plugins.search"))
                    .desired_width(f32::INFINITY)
                    .font(theme::font(14.0)),
            );
            let hint = match kind {
                PluginKind::Transition => t("plugins.hintTransition"),
                PluginKind::AudioEffect => t("plugins.hintAudio"),
                _ => t("plugins.hintEffect"),
            };
            ui.add(
                egui::Label::new(
                    egui::RichText::new(hint)
                        .font(theme::font(12.0))
                        .color(MUTED),
                )
                .wrap(),
            );
        }
        let q = if with_search {
            self.plugin_search.to_lowercase()
        } else {
            String::new()
        };
        let mut list: Vec<_> = self
            .plugins
            .iter()
            .filter(|p| p.kind == kind)
            .filter(|p| q.is_empty() || crate::library::label(&p.name).to_lowercase().contains(&q))
            .cloned()
            .collect();
        list.sort_by_key(|p| crate::library::label(&p.name));
        let col = (ui.available_width() - 6.0) / 2.0;
        for pair in list.chunks(2) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                for p in pair {
                    let (r, resp) =
                        ui.allocate_exact_size(vec2(col, 35.0), Sense::click_and_drag());
                    let name = crate::library::label(&p.name);
                    tile(
                        ui,
                        r,
                        resp.hovered(),
                        crate::library::kind_icon(p.kind),
                        &name,
                        false,
                    );
                    if !matches!(p.origin, editor_plugins::Origin::Builtin) {
                        let tag = if matches!(p.origin, editor_plugins::Origin::Dev) {
                            "dev".to_string()
                        } else {
                            t("plugins.user")
                        };
                        ui.painter().text(
                            pos2(r.right() - 6.0, r.center().y),
                            Align2::RIGHT_CENTER,
                            tag,
                            theme::font(10.0),
                            MUTED,
                        );
                    }
                    // Voller Name zuerst: in der schmalen Kachel wird er oft abgekürzt
                    let resp = resp.on_hover_text(format!("{name}\n{} {}", p.id, p.version));
                    if resp.double_clicked() {
                        crate::library::apply_plugin(self, p, None);
                    }
                    if resp.drag_started() {
                        self.dragged = Some(Dragged::Plugin { plugin: p.clone() });
                    }
                    if resp.secondary_clicked()
                        && let Some(pos) = resp.interact_pointer_pos()
                    {
                        let pc = p.clone();
                        let items = vec![
                            crate::menu::Item::act(
                                if p.kind == PluginKind::Generator {
                                    t("menu.addToTimeline")
                                } else {
                                    t("menu.applyToSelection")
                                },
                                move |a| crate::library::apply_plugin(a, &pc, None),
                            )
                            .icon(crate::library::kind_icon(p.kind)),
                            crate::menu::Item::Sep,
                            crate::menu::Item::act(format!("{} · {}", p.id, p.version), |_| {})
                                .disabled(true),
                        ];
                        self.menu = crate::menu::Menu::new(ui.ctx(), pos, items);
                    }
                }
            });
        }
        let errors = editor_host::plugins::plugins_list(&self.host.plugins).errors;
        if with_search && !errors.is_empty() {
            egui::CollapsingHeader::new(
                egui::RichText::new(t("plugins.errors").replace("{n}", &errors.len().to_string()))
                    .font(theme::font(12.0))
                    .color(theme::BAD),
            )
            .show(ui, |ui| {
                for e in errors {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(format!(
                                "{}: {}",
                                e.id.clone().unwrap_or_default(),
                                e.message
                            ))
                            .font(theme::font(12.0))
                            .color(theme::BAD),
                        )
                        .wrap(),
                    );
                }
            });
        }
    }

    fn media_pool(&mut self, ui: &mut Ui) {
        Frame::new().inner_margin(Margin::same(16)).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 12.0;
            let assets: Vec<MediaAsset> = self
                .view
                .project
                .media
                .iter()
                .filter(|m| !m.generated)
                .cloned()
                .collect();
            // Kopfzeile: Überschrift links, Hauptknopf „+ Importieren“ mit Menü (Dateien / Link) rechts
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(t("media.title"))
                        .font(theme::semibold(15.0))
                        .color(TEXT),
                );
                if assets.is_empty() {
                    return; // Leerzustand hat eigene Knöpfe
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    let more = Btn::new("▾")
                        .look(Look::Primary)
                        .pad(7.0, 6.0)
                        .tooltip(t("link.tooltip"))
                        .show(ui);
                    if more.clicked() {
                        use crate::menu::Item;
                        let items = vec![
                            Item::act(t("media.fromFiles"), |s| s.pick_files()).icon("📂"),
                            Item::act(t("media.fromLink"), |s| s.link = Some(LinkUi::default()))
                                .icon("🔗")
                                .key("Strg+V"),
                        ];
                        self.menu = crate::menu::Menu::new(
                            ui.ctx(),
                            more.rect.left_bottom() + vec2(0.0, 4.0),
                            items,
                        );
                    }
                    if Btn::new(format!("+ {}", t("media.import")))
                        .look(Look::Primary)
                        .show(ui)
                        .clicked()
                    {
                        self.pick_files();
                    }
                });
            });
            if assets.is_empty() {
                self.drop_zone(ui);
                return;
            }
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 6.0;
                    for a in assets {
                        self.media_card(ui, &a);
                    }
                });
        });
    }

    /// Leere Bibliothek: gestrichelte Ablagefläche mit „Dateien auswählen“ und „Link einfügen“.
    fn drop_zone(&mut self, ui: &mut Ui) {
        let hovering = ui.ctx().input(|i| !i.raw.hovered_files.is_empty());
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 230.0), Sense::hover());
        let p = ui.painter().clone();
        let color = if hovering { ACCENT } else { theme::BORDER };
        if hovering {
            p.rect_filled(
                rect,
                CornerRadius::same(12),
                theme::rgba(170, 139, 255, 0.08),
            );
        }
        let r = rect.shrink(1.0);
        let pts = [
            r.left_top(),
            r.right_top(),
            r.right_bottom(),
            r.left_bottom(),
            r.left_top(),
        ];
        p.extend(egui::Shape::dashed_line(
            &pts,
            egui::Stroke::new(1.5, color),
            7.0,
            5.0,
        ));
        let c = rect.center_top();
        p.text(
            c + vec2(0.0, 40.0),
            Align2::CENTER_CENTER,
            "⬇",
            theme::font(28.0),
            color,
        );
        p.text(
            c + vec2(0.0, 78.0),
            Align2::CENTER_CENTER,
            t("media.dropTitle"),
            theme::semibold(15.0),
            TEXT,
        );
        p.text(
            c + vec2(0.0, 102.0),
            Align2::CENTER_CENTER,
            t("media.dropOr"),
            theme::font(12.0),
            MUTED,
        );
        let inner = Rect::from_min_max(
            pos2(rect.left() + 16.0, rect.top() + 120.0),
            pos2(rect.right() - 16.0, rect.bottom() - 8.0),
        );
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(inner)
                .layout(egui::Layout::top_down(egui::Align::Center)),
        );
        child.spacing_mut().item_spacing.y = 8.0;
        let w = (inner.width() * 0.8).min(220.0);
        if Btn::new(t("media.fromFiles"))
            .look(Look::Primary)
            .min_width(w)
            .show(&mut child)
            .clicked()
        {
            self.pick_files();
        }
        if Btn::new(format!("🔗 {}", t("media.pasteLink")))
            .min_width(w)
            .show(&mut child)
            .clicked()
        {
            self.link = Some(LinkUi::default());
        }
        ui.add(
            egui::Label::new(
                egui::RichText::new(t("media.pasteHint"))
                    .font(theme::font(12.0))
                    .color(MUTED),
            )
            .wrap(),
        );
    }

    /// Startbildschirm in der leeren Vorschau: Begrüßung, Hauptaktionen, zuletzt geöffnete Projekte.
    fn welcome(&mut self, ui: &mut Ui, stage: Rect) {
        let recent = self.recent.get_or_insert_with(|| self.host.recent_projects()).clone();
        let w = 340.0_f32.min(stage.width() - 32.0);
        let h = 200.0 + if recent.is_empty() { 0.0 } else { 34.0 + 36.0 * recent.len().min(5) as f32 };
        let card = Rect::from_center_size(stage.center(), vec2(w, h.min(stage.height() - 24.0)));
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(card).layout(egui::Layout::top_down(egui::Align::Center)));
        ui.spacing_mut().item_spacing.y = 8.0;
        if let Some(logo) = &self.logo {
            ui.add(egui::Image::new(logo).fit_to_exact_size(vec2(44.0, 44.0)));
        }
        ui.label(egui::RichText::new(t("welcome.title")).font(theme::semibold(20.0)).color(TEXT));
        ui.label(egui::RichText::new(t("welcome.subtitle")).font(theme::font(13.0)).color(MUTED));
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let bw = (w - 8.0) / 2.0;
            if Btn::new(format!("+ {}", t("media.import"))).look(Look::Primary).min_width(bw).show(ui).clicked() {
                self.pick_files();
            }
            if Btn::new(format!("📂 {}", t("welcome.open"))).min_width(bw).show(ui).clicked() {
                self.open_project();
            }
        });
        if recent.is_empty() {
            return;
        }
        ui.add_space(10.0);
        ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.label(egui::RichText::new(t("welcome.recent")).font(theme::semibold(12.0)).color(MUTED));
            for path in recent.iter().take(5) {
                let exists = path.exists();
                let (rect, resp) = ui.allocate_exact_size(vec2(w, 34.0), Sense::click());
                let p = ui.painter();
                if resp.hovered() {
                    p.rect_filled(rect, CornerRadius::same(8), theme::CARD_HOVER);
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                let name = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                let dir = path.parent().map(|d| d.display().to_string()).unwrap_or_default();
                let alpha = if exists { 1.0 } else { 0.5 };
                p.text(rect.left_center() + vec2(10.0, -7.0), Align2::LEFT_CENTER, ellipsize(ui, &name, &theme::font(13.0), w - 20.0), theme::font(13.0), TEXT.gamma_multiply(alpha));
                let sub = if exists { dir } else { t("welcome.missing") };
                p.text(rect.left_center() + vec2(10.0, 8.0), Align2::LEFT_CENTER, ellipsize(ui, &sub, &theme::font(11.0), w - 20.0), theme::font(11.0), if exists { MUTED } else { theme::BAD });
                if resp.clicked() {
                    if exists {
                        self.open_path(path.clone());
                    } else {
                        self.host.forget_project(path);
                    }
                    self.recent = None;
                }
            }
        });
    }

    fn media_card(&mut self, ui: &mut Ui, a: &MediaAsset) {
        let w = ui.available_width();
        let (rect, resp) =
            ui.allocate_exact_size(vec2(w, 54.0 + 12.0 + 2.0), Sense::click_and_drag());
        let p = ui.painter().clone();
        if resp.hovered() && !a.missing {
            p.rect_filled(rect, CornerRadius::same(10), theme::CARD_HOVER);
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
        }
        let alpha = if a.missing { 0.6 } else { 1.0 };
        let thumb = Rect::from_min_size(rect.min + vec2(7.0, 7.0), vec2(96.0, 54.0));
        p.rect_filled(
            thumb,
            CornerRadius::same(6),
            theme::INPUT.gamma_multiply(alpha),
        );
        match self.thumb(ui.ctx(), a) {
            Some(tex) => {
                // object-fit: cover
                let [tw, th] = tex.resolution().map(|v| v as f32);
                let (sx, sy) = (
                    (96.0 / tw).max(54.0 / th) * tw,
                    (96.0 / tw).max(54.0 / th) * th,
                );
                let uv = Rect::from_center_size(pos2(0.5, 0.5), vec2(96.0 / sx, 54.0 / sy));
                p.add(
                    egui::epaint::RectShape::filled(
                        thumb,
                        CornerRadius::same(6),
                        Color32::WHITE.gamma_multiply(alpha),
                    )
                    .with_texture(tex.id(), uv),
                );
            }
            None if a.info.video.is_none() => {
                p.text(
                    thumb.center(),
                    Align2::CENTER_CENTER,
                    "♪",
                    theme::font(22.0),
                    theme::CREAM.gamma_multiply(alpha),
                );
            }
            None => {}
        }
        let x = thumb.right() + 10.0;
        let max_w = rect.right() - x - 6.0;
        let name = ellipsize(ui, &a.name, &theme::font(14.0), max_w);
        let mid = rect.center().y;
        p.text(
            pos2(x, mid - 1.0),
            Align2::LEFT_BOTTOM,
            name,
            theme::font(14.0),
            TEXT.gamma_multiply(alpha),
        );
        p.text(
            pos2(x, mid + 1.0),
            Align2::LEFT_TOP,
            describe(a),
            theme::font(12.0),
            if a.missing { theme::BAD } else { MUTED },
        );
        let resp = resp.on_hover_text(format!("{}\n{}", a.path.display(), t("media.hint")));
        if resp.secondary_clicked()
            && let Some(pos) = resp.interact_pointer_pos()
        {
            use crate::menu::Item;
            let used = self.view.project.timeline.tracks.iter().any(|t| {
                t.clips.iter().any(|c| {
                    c.media_id == a.id
                        || c.reversed_from.as_ref().is_some_and(|r| r.media_id == a.id)
                })
            });
            let (id1, id2, id3, path) = (a.id.clone(), a.id.clone(), a.id.clone(), a.path.clone());
            let items = vec![
                Item::act(t("menu.appendEnd"), move |s| {
                    crate::timeline::append(s, &id1)
                })
                .icon("⇥")
                .disabled(a.missing),
                Item::act(t("menu.insertPlayhead"), move |s| {
                    crate::timeline::insert_at_playhead(s, &id2)
                })
                .icon("▾")
                .disabled(a.missing),
                Item::Sep,
                {
                    let id4 = a.id.clone();
                    let video = a.info.video.as_ref().is_some_and(|v| !v.still);
                    Item::act(t("proxy.create"), move |s| s.create_proxies(Some(vec![id4.clone()])))
                        .icon("⚡")
                        .disabled(a.missing || !video)
                },
                Item::act(t("menu.reveal"), move |_| crate::timeline::reveal(&path))
                    .icon("📁")
                    .disabled(a.missing),
                Item::act(
                    if used {
                        t("menu.removeMediaUsed")
                    } else {
                        t("menu.removeMedia")
                    },
                    move |s| match s.host.media_remove(&id3) {
                        Ok(v) => s.view = v,
                        Err(e) => s.toast(e),
                    },
                )
                .icon("🗑")
                .danger()
                .disabled(used),
            ];
            self.menu = crate::menu::Menu::new(ui.ctx(), pos, items);
        }
        if a.missing {
            return;
        }
        if resp.double_clicked() {
            crate::timeline::append(self, &a.id);
        }
        if resp.drag_started() {
            self.dragged = Some(Dragged::Media {
                id: a.id.clone(),
                name: a.name.clone(),
                video: a.info.video.is_some(),
            });
        }
    }

    fn inspector(&mut self, ui: &mut Ui) {
        let mut insp = std::mem::take(&mut self.inspector);
        insp.show(ui, self);
        self.inspector = insp;
    }

    fn drag_ghost(&mut self, ctx: &egui::Context) {
        let Some(d) = &self.dragged else { return };
        let (icon, name) = match d {
            Dragged::Media { name, video, .. } => (if *video { "🎞" } else { "♪" }, name.clone()),
            Dragged::Text { name, .. } => ("T", name.clone()),
            Dragged::Plugin { plugin } => (
                crate::library::kind_icon(plugin.kind),
                crate::library::label(&plugin.name),
            ),
        };
        let Some(pos) = ctx.input(|i| i.pointer.latest_pos()) else {
            return;
        };
        let layer = egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("drag-ghost"));
        let p = ctx.layer_painter(layer);
        let text = format!("{icon} {name}");
        let galley = p.layout_no_wrap(text, theme::font(13.0), TEXT);
        let r = Rect::from_min_size(pos + vec2(12.0, 10.0), galley.size() + vec2(20.0, 12.0));
        p.rect(
            r,
            CornerRadius::same(8),
            theme::BUTTON.gamma_multiply(0.95),
            Stroke::new(1.0, ACCENT),
            egui::StrokeKind::Inside,
        );
        p.galley(r.min + vec2(10.0, 6.0), galley, TEXT);
        ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
    }
}

/// Kachel wie `li` in TextLibrary/PluginBrowser: #2a2445, Ecken 8, Akzent-Rand beim Überfahren.
fn tile(ui: &Ui, r: Rect, hovered: bool, icon: &str, text: &str, bold_icon: bool) {
    let p = ui.painter();
    p.rect(
        r,
        CornerRadius::same(8),
        theme::CARD_HOVER,
        Stroke::new(
            1.0,
            if hovered {
                ACCENT
            } else {
                Color32::TRANSPARENT
            },
        ),
        egui::StrokeKind::Inside,
    );
    let font = if bold_icon {
        theme::semibold(13.0)
    } else {
        theme::font(13.0)
    };
    p.text(
        pos2(r.left() + 10.0, r.center().y),
        Align2::LEFT_CENTER,
        icon,
        font,
        theme::CREAM,
    );
    let x = r.left() + 10.0 + 14.0 + 8.0;
    let label = ellipsize(ui, text, &theme::font(13.0), r.right() - x - 8.0);
    p.text(
        pos2(x, r.center().y),
        Align2::LEFT_CENTER,
        label,
        theme::font(13.0),
        TEXT,
    );
    if hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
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
fn select_like(ui: &mut Ui, text: &str, w: f32) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(vec2(w, 26.0), Sense::click());
    let p = ui.painter();
    p.rect(
        r,
        CornerRadius::same(8),
        theme::BUTTON,
        Stroke::new(1.0, if resp.hovered() { ACCENT } else { BORDER }),
        egui::StrokeKind::Inside,
    );
    p.text(
        pos2(r.left() + 7.0, r.center().y),
        Align2::LEFT_CENTER,
        text,
        theme::font(12.0),
        TEXT,
    );
    // Pfeil wie beim Auswahlfeld
    let c = pos2(r.right() - 11.0, r.center().y);
    p.add(egui::Shape::line(
        vec![
            pos2(c.x - 3.5, c.y - 1.5),
            pos2(c.x, c.y + 2.0),
            pos2(c.x + 3.5, c.y - 1.5),
        ],
        Stroke::new(1.3, TEXT),
    ));
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

fn confirm_discard(parent: Option<Parent>) -> bool {
    let d = rfd::MessageDialog::new();
    let d = match &parent {
        Some(p) => d.set_parent(p),
        None => d,
    };
    d.set_title("Meldori")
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
        if !self.started && self.parent.is_some() {
            self.started = true;
            self.on_start();
        }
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

        let header = egui::Panel::top("header")
            .show_separator_line(false)
            .frame(
                Frame::new()
                    .fill(PANEL)
                    .inner_margin(Margin::symmetric(16, 8)),
            )
            .show(ui, |ui| self.header(ui));
        let r = header.response.rect;
        border(ui, r.left_bottom(), r.right_bottom());

        let win_h = ctx.content_rect().height();
        let tl = egui::Panel::bottom("timeline")
            .show_separator_line(false)
            .frame(Frame::new().fill(PANEL))
            .show(ui, |ui| {
                let mut timeline = std::mem::take(&mut self.timeline);
                timeline.show(ui, self, win_h);
                // Während `show` geänderte Werte (Ablegen-Markierung) nicht verlieren
                self.timeline = timeline;
            });
        let r = tl.response.rect;
        border(ui, r.left_top(), r.right_top());

        let side = egui::Panel::left("side")
            .exact_size(280.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::new().fill(PANEL))
            .show(ui, |ui| self.sidebar(ui));
        let r = side.response.rect;
        border(ui, r.right_top(), r.right_bottom());
        let insp = egui::Panel::right("inspector")
            .exact_size(280.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::new().fill(PANEL))
            .show(ui, |ui| self.inspector(ui));
        let r = insp.response.rect;
        border(ui, r.left_top(), r.left_bottom());

        egui::CentralPanel::no_frame().show(ui, |ui| {
            let full = ui.max_rect();
            let mut preview = std::mem::take(&mut self.preview);
            preview.show(ui, self);
            self.preview = preview;
            let p = &self.view.project;
            if p.media.is_empty() && p.timeline.tracks.iter().all(|t| t.clips.is_empty()) {
                self.welcome(ui, Rect::from_min_max(full.min, pos2(full.max.x, full.max.y - 59.0)));
            } else {
                self.recent = None;
            }
        });

        // Ziehen aus der Seitenleiste
        if self.dragged.is_some() {
            self.drag_ghost(&ctx);
            if ctx.input(|i| i.pointer.any_released()) {
                if let (Some(d), Some(pos)) =
                    (self.dragged.take(), ctx.input(|i| i.pointer.latest_pos()))
                {
                    crate::timeline::drop(self, &d, pos);
                }
                self.timeline.drop_hint = None;
            }
        }

        // Dialoge
        if self.exporting.open {
            let mut d = std::mem::take(&mut self.export_dialog);
            d.show(&ctx, self);
            self.export_dialog = d;
        }
        if self.settings_open {
            crate::dialogs::settings_dialog(&ctx, self);
        }
        if self.curve.is_some() {
            crate::curve::window(&ctx, self);
        }
        crate::automatik::dialogs(&ctx, self);
        crate::subtitles::dialogs(&ctx, self);
        crate::plugins_ui::dialogs(&ctx, self);
        if self.link.is_some() {
            crate::dialogs::link_dialog(&ctx, self);
        }
        if self.marker_edit.is_some() {
            crate::dialogs::marker_dialog(&ctx, self);
        }
        if self.updater.dialog {
            crate::dialogs::update_dialog(&ctx, self);
        }

        if let Some(m) = &mut self.menu {
            match m.show(&ctx) {
                Err(()) => self.menu = None,
                Ok(Some(action)) => {
                    self.menu = None;
                    action(self);
                }
                Ok(None) => {}
            }
        }

        if let Some((msg, since, ok)) = &self.toast {
            // Einblenden (von unten herein) und Ausblenden
            let age = since.elapsed().as_secs_f32();
            let a_in = (age / 0.18).min(1.0);
            let a = a_in.min(((3.5 - age) / 0.35).clamp(0.0, 1.0));
            let ease = 1.0 - (1.0 - a_in).powi(3);
            let p = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("toast")));
            let galley = p.layout_no_wrap(msg.clone(), theme::font(13.0), TEXT.gamma_multiply(a));
            let icon = if *ok { 22.0 } else { 0.0 };
            let screen = ctx.content_rect();
            let size = galley.size() + vec2(32.0 + icon, 16.0);
            let r = Rect::from_min_size(pos2(screen.center().x - size.x / 2.0, screen.bottom() - 24.0 - size.y + (1.0 - ease) * 14.0), size);
            p.rect_filled(r.translate(vec2(0.0, 3.0)), CornerRadius::same(10), Color32::from_black_alpha((60.0 * a) as u8));
            p.rect(r, CornerRadius::same(10), theme::BUTTON.gamma_multiply(a), Stroke::new(1.0, if *ok { theme::OK } else { ACCENT }.gamma_multiply(a)), egui::StrokeKind::Inside);
            if *ok {
                p.text(r.left_center() + vec2(16.0, 0.0), Align2::LEFT_CENTER, "✓", theme::semibold(14.0), theme::OK.gamma_multiply(a));
            }
            p.galley(r.min + vec2(16.0 + icon, 8.0), galley, TEXT);
            ctx.request_repaint();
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
        editor_host::remote::stop_live(&self.host);
        self.host.shutdown();
    }
}
