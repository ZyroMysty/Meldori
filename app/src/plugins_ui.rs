//! Plugins verwalten (wie PluginManager.svelte und InstallDialog.svelte): Katalog durchsuchen
//! und installieren, Installiertes ansehen/entfernen, Entwickler-Ordner, Pakete aus Dateien.

use crate::app::{DialogDone, MeldoriApp, file_dialog};
use crate::dialogs::{bar, frame, muted, primary};
use crate::i18n::t;
use crate::library::{kind_icon, label};
use crate::theme::{self, ACCENT, BAD, CREAM, MUTED, OK, TEXT};
use crate::widgets::{Btn, Look, select};
use editor_catalog::Entry;
use editor_host::catalog::CatalogView;
use editor_host::plugins::{InstallPreview, PluginInfo};
use editor_plugin_api::PluginKind;
use editor_plugins::Origin;
use editor_plugins::pack::Trust;
use egui::{Color32, CornerRadius, Frame, Margin, RichText, Sense, Stroke};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

const KINDS: [PluginKind; 5] = [
    PluginKind::VideoEffect,
    PluginKind::Transition,
    PluginKind::Generator,
    PluginKind::AudioEffect,
    PluginKind::Model,
];

fn kind_key(k: PluginKind) -> &'static str {
    match k {
        PluginKind::VideoEffect => "video-effect",
        PluginKind::Transition => "transition",
        PluginKind::Generator => "generator",
        PluginKind::AudioEffect => "audio-effect",
        PluginKind::Model => "model",
    }
}

#[derive(Default)]
pub struct PluginUi {
    discover: Option<bool>,
    search: String,
    kind: usize,
    location: Option<String>,
    pub catalog: Option<CatalogView>,
    /// Katalog-Plugin, das gerade installiert wird
    pub busy: Option<String>,
    pub loading: bool,
    /// .meldpack-Datei, die installiert werden soll
    pub install: Option<(PathBuf, Result<InstallPreview, String>, bool)>,
    images: Arc<Mutex<HashMap<String, Option<egui::ColorImage>>>>,
    textures: HashMap<String, egui::TextureHandle>,
}

fn trust_text(tr: &Trust) -> (String, bool) {
    match tr {
        Trust::Catalog { .. } => (format!("✔ {}", t("catalog.reviewed")), true),
        Trust::Developer { .. } => (format!("✔ {}", t("plugins.signedShort")), true),
        Trust::Unsigned => (format!("⚠ {}", t("plugins.unsignedShort")), false),
        _ => (String::new(), true),
    }
}

impl MeldoriApp {
    pub fn catalog_view(&mut self) -> CatalogView {
        if self.plugin_ui.catalog.is_none() {
            self.plugin_ui.catalog = Some(self.host.catalog_get());
        }
        self.plugin_ui.catalog.clone().unwrap()
    }

    /// Paket prüfen und den Installationsdialog öffnen.
    pub fn request_install(&mut self, path: PathBuf) {
        let r = self.host.plugin_inspect(&path);
        self.plugin_ui.install = Some((path, r, false));
    }

    pub fn install_catalog_plugin(&mut self, id: &str) {
        self.plugin_ui.busy = Some(id.into());
        let (host, id) = (self.host.clone(), id.to_string());
        std::thread::spawn(move || {
            let r = host.catalog_install(&id);
            host.emit("catalog-install-done", serde_json::json!({ "id": id, "error": r.as_ref().err(), "name": r.ok().map(|i| label(&i.manifest.name)) }));
        });
    }

    pub fn catalog_event(&mut self, name: &str, payload: &serde_json::Value) {
        match name {
            "catalog-changed" => {
                self.plugin_ui.catalog = Some(self.host.catalog_get());
                self.plugin_ui.loading = false;
            }
            "catalog-install-done" => {
                self.plugin_ui.busy = None;
                self.plugin_ui.catalog = Some(self.host.catalog_get());
                match payload.get("error").and_then(|e| e.as_str()) {
                    Some(e) => self.toast(e.to_string()),
                    None => self.toast(t("plugins.installed").replace(
                        "{name}",
                        payload.get("name").and_then(|n| n.as_str()).unwrap_or(""),
                    )),
                }
            }
            _ => {}
        }
    }

    fn set_catalog_location(&mut self, loc: Option<String>) {
        self.plugin_ui.loading = true;
        let host = self.host.clone();
        std::thread::spawn(move || {
            let _ = host.catalog_set_location(loc);
            host.emit("catalog-changed", ());
        });
    }

    fn refresh_catalog(&mut self) {
        self.plugin_ui.loading = true;
        let host = self.host.clone();
        std::thread::spawn(move || {
            let _ = host.catalog_refresh();
            host.emit("catalog-changed", ());
        });
    }

    /// Symbol eines Katalog-Eintrags (im Hintergrund geladen)
    fn catalog_image(&mut self, ctx: &egui::Context, url: &str) -> Option<egui::TextureHandle> {
        if let Some(t) = self.plugin_ui.textures.get(url) {
            return Some(t.clone());
        }
        let mut imgs = self.plugin_ui.images.lock().unwrap();
        match imgs.get(url) {
            Some(Some(img)) => {
                let tex = ctx.load_texture(url, img.clone(), egui::TextureOptions::LINEAR);
                drop(imgs);
                self.plugin_ui.textures.insert(url.into(), tex.clone());
                Some(tex)
            }
            Some(None) => None,
            None => {
                imgs.insert(url.into(), None);
                let (host, url, slot, ctx) = (
                    self.host.clone(),
                    url.to_string(),
                    self.plugin_ui.images.clone(),
                    ctx.clone(),
                );
                std::thread::spawn(move || {
                    let img = host
                        .catalog_asset(&url)
                        .ok()
                        .and_then(|b| image::load_from_memory(&b).ok())
                        .map(|i| {
                            let i = i.to_rgba8();
                            egui::ColorImage::from_rgba_unmultiplied(
                                [i.width() as usize, i.height() as usize],
                                &i,
                            )
                        });
                    if img.is_some() {
                        slot.lock().unwrap().insert(url, img);
                        ctx.request_repaint();
                    }
                });
                None
            }
        }
    }
}

pub fn dialogs(ctx: &egui::Context, app: &mut MeldoriApp) {
    if app.plugin_manager_open {
        manager(ctx, app);
    }
    if app.plugin_ui.install.is_some() {
        install_dialog(ctx, app);
    }
}

fn manager(ctx: &egui::Context, app: &mut MeldoriApp) {
    let cat = app.catalog_view();
    let discover = *app.plugin_ui.discover.get_or_insert(cat.location.is_some());
    let mut pick_pack = false;
    let close = frame(ctx, "plugins", &t("plugins.manage"), 620.0, true, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            if Btn::new(t("catalog.discover"))
                .look(Look::Tab { active: discover })
                .show(ui)
                .clicked()
            {
                app.plugin_ui.discover = Some(true);
            }
            let n = cat.updates.len();
            let inst = if n > 0 {
                format!("{} ({n})", t("catalog.installedTab"))
            } else {
                t("catalog.installedTab")
            };
            if Btn::new(inst)
                .look(Look::Tab { active: !discover })
                .show(ui)
                .clicked()
            {
                app.plugin_ui.discover = Some(false);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if Btn::new(t("plugins.installFile")).show(ui).clicked() {
                    pick_pack = true;
                }
            });
        });
        if editor_host::plugins::plugins_list(&app.host.plugins).safe_mode {
            ui.label(
                RichText::new(t("plugins.safeMode"))
                    .font(theme::font(12.0))
                    .color(CREAM),
            );
        }
        if discover {
            discover_tab(ui, app, &cat);
        } else {
            installed_tab(ui, app, &cat);
        }
    });
    if pick_pack {
        let filter = t("plugins.packFilter");
        app.spawn_dialog_pub(move |p| {
            file_dialog(p)
                .add_filter(filter, &["meldpack"])
                .pick_file()
                .map(DialogDone::Pack)
        });
    }
    if close {
        app.plugin_manager_open = false;
    }
}

fn card_frame() -> Frame {
    Frame::new()
        .fill(Color32::from_rgb(0x2a, 0x24, 0x45))
        .corner_radius(8)
        .inner_margin(Margin::symmetric(10, 8))
}

fn discover_tab(ui: &mut egui::Ui, app: &mut MeldoriApp, cat: &CatalogView) {
    if cat.location.is_none() {
        muted(ui, t("catalog.none"), 12.0);
    } else {
        ui.horizontal(|ui| {
            let w = ui.available_width() - 200.0;
            ui.add(
                egui::TextEdit::singleline(&mut app.plugin_ui.search)
                    .hint_text(t("plugins.search"))
                    .desired_width(w)
                    .font(theme::font(13.0)),
            );
            let opts: Vec<String> = std::iter::once(t("catalog.allKinds"))
                .chain(
                    KINDS
                        .iter()
                        .map(|k| t(&format!("plugins.kind.{}", kind_key(*k)))),
                )
                .collect();
            if let Some(i) = select(ui, "kind", app.plugin_ui.kind, &opts, 140.0) {
                app.plugin_ui.kind = i;
            }
            if Btn::new("↻")
                .enabled(!app.plugin_ui.loading)
                .show(ui)
                .on_hover_text(t("catalog.refresh"))
                .clicked()
            {
                app.refresh_catalog();
            }
        });
        if let Some(e) = &cat.error {
            ui.label(RichText::new(e).font(theme::font(12.0)).color(BAD));
        }
        let q = app.plugin_ui.search.trim().to_lowercase();
        let kind = app.plugin_ui.kind.checked_sub(1).map(|i| KINDS[i]);
        let mut found: Vec<&Entry> = cat
            .plugins
            .iter()
            .filter(|e| kind.is_none_or(|k| e.kind == k))
            .filter(|e| {
                q.is_empty()
                    || [
                        label(&e.name),
                        e.author.clone(),
                        e.id.clone(),
                        e.tags.join(" "),
                        e.description.as_ref().map(label).unwrap_or_default(),
                    ]
                    .iter()
                    .any(|s| s.to_lowercase().contains(&q))
            })
            .collect();
        found.sort_by_key(|e| label(&e.name));
        if found.is_empty() && !app.plugin_ui.loading {
            muted(ui, t("catalog.empty"), 12.0);
        }
        egui::ScrollArea::vertical()
            .max_height(ui.ctx().content_rect().height() * 0.45)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                for e in found {
                    card_frame().show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            let (r, _) =
                                ui.allocate_exact_size(egui::vec2(44.0, 44.0), Sense::hover());
                            ui.painter()
                                .rect_filled(r, CornerRadius::same(8), theme::BG);
                            match e.icon.as_ref().and_then(|u| app.catalog_image(ui.ctx(), u)) {
                                Some(tex) => {
                                    ui.painter().add(
                                        egui::epaint::RectShape::filled(
                                            r,
                                            CornerRadius::same(8),
                                            Color32::WHITE,
                                        )
                                        .with_texture(
                                            tex.id(),
                                            egui::Rect::from_min_max(
                                                egui::pos2(0.0, 0.0),
                                                egui::pos2(1.0, 1.0),
                                            ),
                                        ),
                                    );
                                }
                                None => {
                                    ui.painter().text(
                                        r.center(),
                                        egui::Align2::CENTER_CENTER,
                                        kind_icon(e.kind),
                                        theme::font(20.0),
                                        CREAM,
                                    );
                                }
                            }
                            let installed = app.plugins.iter().find(|p| p.id == e.id).cloned();
                            let update = cat.updates.contains(&e.id);
                            let w = ui.available_width() - 120.0;
                            ui.vertical(|ui| {
                                ui.set_width(w);
                                ui.spacing_mut().item_spacing.y = 1.0;
                                ui.label(RichText::new(label(&e.name)).font(theme::semibold(14.0)));
                                let size = e
                                    .download_size
                                    .map(|s| {
                                        format!(
                                            " · {} {} MB",
                                            t("plugins.download"),
                                            (s as f64 / 1e6).round()
                                        )
                                    })
                                    .unwrap_or_default();
                                muted(
                                    ui,
                                    format!(
                                        "{} · {} · {}{}{size}",
                                        t(&format!("plugins.kind.{}", kind_key(e.kind))),
                                        e.latest,
                                        e.author,
                                        if e.verified_author { " ✔" } else { "" }
                                    ),
                                    12.0,
                                );
                                if let Some(d) = &e.description {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(label(d))
                                                .font(theme::font(12.0))
                                                .color(TEXT.gamma_multiply(0.8)),
                                        )
                                        .wrap(),
                                    );
                                }
                            });
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| match &installed {
                                    Some(p) if !update => {
                                        let txt = if p.origin == Origin::Builtin {
                                            t("plugins.origin.builtin")
                                        } else {
                                            t("catalog.isInstalled")
                                        };
                                        ui.label(
                                            RichText::new(format!("✔ {txt}"))
                                                .font(theme::font(11.0))
                                                .color(OK),
                                        );
                                    }
                                    _ => {
                                        let busy =
                                            app.plugin_ui.busy.as_deref() == Some(e.id.as_str());
                                        let label = if busy {
                                            t("plugins.installing")
                                        } else if update {
                                            t("catalog.update")
                                        } else {
                                            t("plugins.install")
                                        };
                                        if primary(ui, label, app.plugin_ui.busy.is_none())
                                            .clicked()
                                        {
                                            app.install_catalog_plugin(&e.id);
                                        }
                                    }
                                },
                            );
                        });
                    });
                }
            });
    }
    // Ort des Katalogs
    Frame::new()
        .fill(theme::INPUT)
        .corner_radius(10)
        .inner_margin(Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 6.0;
            ui.horizontal(|ui| {
                ui.label(RichText::new(t("catalog.location")).font(theme::semibold(13.0)));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if Btn::new(t("catalog.folder")).show(ui).clicked() {
                        app.spawn_dialog_pub(|p| {
                            file_dialog(p).pick_folder().map(DialogDone::CatalogFolder)
                        });
                    }
                });
            });
            let loc = app
                .plugin_ui
                .location
                .get_or_insert_with(|| cat.location.clone().unwrap_or_default());
            let r = ui.add(
                egui::TextEdit::singleline(loc)
                    .hint_text("https://… / C:\\…")
                    .desired_width(f32::INFINITY)
                    .font(theme::font(13.0)),
            );
            if r.lost_focus() {
                let v = loc.trim().to_string();
                if Some(&v) != cat.location.as_ref() {
                    app.set_catalog_location((!v.is_empty()).then_some(v));
                }
            }
            let mut auto = cat.auto_update;
            if ui
                .checkbox(
                    &mut auto,
                    RichText::new(t("catalog.autoUpdate"))
                        .font(theme::font(12.0))
                        .color(MUTED),
                )
                .changed()
            {
                app.host.catalog_set_auto_update(auto);
                app.plugin_ui.catalog = Some(app.host.catalog_get());
            }
            if let Some(g) = &cat.generated {
                muted(ui, t("catalog.generated").replace("{d}", g), 12.0);
            }
        });
}

fn installed_tab(ui: &mut egui::Ui, app: &mut MeldoriApp, cat: &CatalogView) {
    let list = editor_host::plugins::plugins_list(&app.host.plugins);
    if app.settings.pro_mode || list.dev_folder.is_some() {
        Frame::new()
            .fill(theme::INPUT)
            .corner_radius(10)
            .inner_margin(Margin::symmetric(12, 10))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(RichText::new(t("plugins.devFolder")).font(theme::semibold(13.0)));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if list.dev_folder.is_some()
                            && Btn::new(t("plugins.devOff")).show(ui).clicked()
                            && let Err(e) = app.host.dev_folder_set(None)
                        {
                            app.toast(e);
                        }
                        if Btn::new(if list.dev_folder.is_some() {
                            t("plugins.devChange")
                        } else {
                            t("plugins.devChoose")
                        })
                        .show(ui)
                        .clicked()
                        {
                            app.spawn_dialog_pub(|p| {
                                file_dialog(p).pick_folder().map(DialogDone::DevFolder)
                            });
                        }
                    });
                });
                match &list.dev_folder {
                    Some(d) => {
                        ui.label(
                            RichText::new(d.display().to_string())
                                .font(theme::mono(11.0))
                                .color(CREAM),
                        );
                        muted(ui, t("plugins.devActive"), 12.0);
                    }
                    None => muted(ui, t("plugins.devHint"), 12.0),
                }
            });
    }
    // After-Effects-Plugins (experimentell): Ordner zum Hineinlegen, neu einlesen
    Frame::new().fill(theme::INPUT).corner_radius(10).inner_margin(Margin::symmetric(12, 10)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(RichText::new(t("plugins.aeTitle")).font(theme::semibold(13.0)));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if Btn::new(t("plugins.aeReload")).show(ui).clicked() {
                    app.host.plugins.reload();
                    app.plugins = editor_host::plugins::plugins_list(&app.host.plugins).plugins;
                    app.toast_ok(t("plugins.aeReloaded"));
                }
                if Btn::new(format!("📁 {}", t("plugins.aeFolder"))).show(ui).clicked() {
                    let dir = app.host.paths.data.join("ae-plugins");
                    let _ = std::fs::create_dir_all(&dir);
                    let _ = std::process::Command::new("explorer").arg(&dir).spawn();
                }
            });
        });
        muted(ui, t("plugins.aeHint"), 12.0);
    });
    egui::ScrollArea::vertical()
        .max_height(ui.ctx().content_rect().height() * 0.5)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            for origin in [Origin::Dev, Origin::User, Origin::Builtin] {
                let mut group: Vec<&PluginInfo> =
                    list.plugins.iter().filter(|p| p.origin == origin).collect();
                if group.is_empty() {
                    continue;
                }
                group.sort_by_key(|p| label(&p.name));
                let key = match origin {
                    Origin::Dev => "dev",
                    Origin::User => "user",
                    Origin::Builtin => "builtin",
                };
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(t(&format!("plugins.origin.{key}")))
                            .font(theme::semibold(13.0)),
                    );
                    ui.label(
                        RichText::new(format!("({})", group.len()))
                            .font(theme::font(12.0))
                            .color(MUTED),
                    );
                });
                for p in group {
                    card_frame()
                        .inner_margin(Margin::symmetric(10, 6))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = 0.0;
                                    ui.label(RichText::new(label(&p.name)).font(theme::font(13.0)));
                                    muted(
                                        ui,
                                        format!(
                                            "{} · {} · {}",
                                            t(&format!("plugins.kind.{}", kind_key(p.kind))),
                                            p.version,
                                            p.author
                                        ),
                                        12.0,
                                    );
                                });
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if p.origin == Origin::User
                                            && Btn::new(t("plugins.remove"))
                                                .font(theme::font(12.0))
                                                .pad(8.0, 2.0)
                                                .show(ui)
                                                .on_hover_text(&p.id)
                                                .clicked()
                                        {
                                            match app.host.plugin_uninstall(&p.id) {
                                                Ok(()) => app.toast(
                                                    t("plugins.removed")
                                                        .replace("{name}", &label(&p.name)),
                                                ),
                                                Err(e) => app.toast(e),
                                            }
                                        }
                                        if cat.updates.contains(&p.id)
                                            && primary(
                                                ui,
                                                t("catalog.update"),
                                                app.plugin_ui.busy.is_none(),
                                            )
                                            .clicked()
                                        {
                                            app.install_catalog_plugin(&p.id);
                                        }
                                        let (txt, ok) = trust_text(&p.trust);
                                        ui.label(
                                            RichText::new(txt)
                                                .font(theme::font(11.0))
                                                .color(if ok { OK } else { CREAM }),
                                        );
                                        if p.kind == PluginKind::Model && !p.model_ready {
                                            match app.subs.downloads.get(&p.id).copied() {
                                                Some(f) => {
                                                    ui.label(
                                                        RichText::new(format!(
                                                            "{} {} %",
                                                            t("subs.downloading"),
                                                            (f * 100.0).round()
                                                        ))
                                                        .font(theme::font(12.0))
                                                        .color(MUTED),
                                                    );
                                                }
                                                None => {
                                                    let size = format!(
                                                        "{} ({} MB)",
                                                        t("subs.download"),
                                                        (p.model_size.unwrap_or(0) as f64 / 1e6)
                                                            .round()
                                                    );
                                                    if Btn::new(size)
                                                        .font(theme::font(12.0))
                                                        .pad(8.0, 2.0)
                                                        .show(ui)
                                                        .clicked()
                                                    {
                                                        app.download_model(&p.id);
                                                    }
                                                }
                                            }
                                        }
                                    },
                                );
                            });
                        });
                }
            }
            if !list.errors.is_empty() {
                ui.label(
                    RichText::new(
                        t("plugins.errors").replace("{n}", &list.errors.len().to_string()),
                    )
                    .font(theme::semibold(13.0))
                    .color(BAD),
                );
                for e in &list.errors {
                    let name = e.id.clone().unwrap_or_else(|| {
                        e.dir
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_default()
                    });
                    ui.add(
                        egui::Label::new(
                            RichText::new(format!("{name}: {}", e.message))
                                .font(theme::font(12.0))
                                .color(BAD),
                        )
                        .wrap(),
                    );
                }
            }
        });
}

fn install_dialog(ctx: &egui::Context, app: &mut MeldoriApp) {
    let Some((path, preview, busy)) = app.plugin_ui.install.clone() else {
        return;
    };
    let file = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut confirm = false;
    let mut cancel = false;
    let close = frame(
        ctx,
        "install",
        &t("plugins.installTitle"),
        440.0,
        !busy,
        |ui| match &preview {
            Err(e) => {
                ui.label(RichText::new(e).font(theme::font(13.0)).color(BAD));
                muted(ui, file.clone(), 12.0);
            }
            Ok(p) => {
                let m = &p.info.manifest;
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.label(RichText::new(label(&m.name)).font(theme::semibold(15.0)));
                    muted(
                        ui,
                        format!(
                            "{} · {} {} · {}",
                            t(&format!("plugins.kind.{}", kind_key(m.kind))),
                            t("plugins.version"),
                            m.version,
                            m.author.name
                        ),
                        12.0,
                    );
                    ui.label(RichText::new(&m.id).font(theme::mono(11.0)).color(CREAM));
                });
                match &p.info.trust {
                    Trust::Catalog { fingerprint } => {
                        ui.label(
                            RichText::new(format!("✔ {} {fingerprint}", t("catalog.trustCatalog")))
                                .font(theme::font(12.0))
                                .color(OK),
                        );
                    }
                    Trust::Developer { fingerprint } => {
                        ui.label(
                            RichText::new(format!(
                                "✔ {} {fingerprint}",
                                t("plugins.trustDeveloper")
                            ))
                            .font(theme::font(12.0))
                            .color(OK),
                        );
                        muted(ui, t("plugins.notReviewed"), 12.0);
                    }
                    _ => {
                        ui.label(
                            RichText::new(format!("⚠ {}", t("plugins.trustUnsigned")))
                                .font(theme::font(12.0))
                                .color(CREAM),
                        );
                        muted(ui, t("plugins.notReviewed"), 12.0);
                    }
                }
                muted(ui, t("plugins.sandbox"), 12.0);
                if let Some(v) = &p.installed {
                    let key = if p.installed_origin == Some(Origin::Builtin) {
                        "plugins.replacesBuiltin"
                    } else {
                        "plugins.replaces"
                    };
                    muted(ui, t(key).replace("{v}", v), 12.0);
                }
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if primary(
                            ui,
                            if busy {
                                t("plugins.installing")
                            } else {
                                t("plugins.install")
                            },
                            !busy,
                        )
                        .clicked()
                        {
                            confirm = true;
                        }
                        if Btn::new(t("common.cancel"))
                            .enabled(!busy)
                            .show(ui)
                            .clicked()
                        {
                            cancel = true;
                        }
                    });
                });
                if busy {
                    bar(ui, 0.5, 4.0);
                }
            }
        },
    );
    if confirm {
        let host = app.host.clone();
        match host.plugin_install(&path) {
            Ok(info) => {
                app.plugin_ui.install = None;
                app.toast(t("plugins.installed").replace("{name}", &label(&info.manifest.name)));
            }
            Err(e) => {
                if let Some(i) = &mut app.plugin_ui.install {
                    i.1 = Err(e);
                }
            }
        }
    }
    if cancel || close {
        app.plugin_ui.install = None;
    }
    let _ = (ACCENT, Stroke::NONE);
}
