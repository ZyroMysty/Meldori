//! Dialoge im Meldori-Look (wie Dialog.svelte): abgedunkelter Hintergrund, Rahmen mit Ecken 14,
//! Titelzeile mit ✕, Esc und Klick daneben schließen. Dazu Export, Einstellungen, Format,
//! Wiederherstellung und der Profi-Hinweis.

use crate::app::MeldoriApp;
use crate::i18n::t;
use crate::theme::{self, ACCENT, BORDER, MUTED, OK, PANEL, TEXT};
use crate::widgets::{Btn, Look, number, select};
use editor_core::time::Time;
use editor_export::{Container, ExportSettings, Quality, VideoCodec, size_for};
use editor_host::settings::PreviewQuality;
use egui::{Color32, CornerRadius, Frame, Margin, RichText, Stroke, Ui};

/// Rahmen eines Dialogs. Gibt `true` zurück, wenn er geschlossen werden soll (✕, Esc, daneben).
pub fn frame(
    ctx: &egui::Context,
    id: &str,
    title: &str,
    width: f32,
    closable: bool,
    content: impl FnOnce(&mut Ui),
) -> bool {
    let mut close = false;
    let modal = egui::Modal::new(egui::Id::unique(id))
        .backdrop_color(Color32::from_rgba_unmultiplied(8, 6, 16, 153))
        .frame(
            Frame::new()
                .fill(PANEL)
                .stroke(Stroke::new(1.0, BORDER))
                .corner_radius(14)
                .inner_margin(Margin::symmetric(20, 18)),
        )
        .show(ctx, |ui| {
            ui.set_width(width - 40.0);
            ui.set_max_height(ctx.content_rect().height() * 0.88 - 36.0);
            ui.spacing_mut().item_spacing.y = 12.0;
            ui.horizontal(|ui| {
                ui.label(RichText::new(title).font(theme::semibold(17.0)).color(TEXT));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if closable
                        && Btn::new("✕")
                            .look(Look::Tab { active: false })
                            .show(ui)
                            .on_hover_text(t("common.close"))
                            .clicked()
                    {
                        close = true;
                    }
                });
            });
            egui::ScrollArea::vertical()
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 12.0;
                    content(ui)
                });
        });
    close || (closable && modal.should_close())
}

/// Grauer Hinweistext
pub fn muted(ui: &mut Ui, text: impl Into<String>, size: f32) {
    ui.add(
        egui::Label::new(
            RichText::new(text.into())
                .font(theme::font(size))
                .color(MUTED),
        )
        .wrap(),
    );
}

/// Fortschrittsbalken (10 px, Akzentfarbe)
pub fn bar(ui: &mut Ui, frac: f32, h: f32) {
    let w = ui.available_width();
    let (r, _) = ui.allocate_exact_size(egui::vec2(w, h), egui::Sense::hover());
    ui.painter()
        .rect_filled(r, CornerRadius::same((h / 2.0) as u8), theme::INPUT);
    let mut f = r;
    f.set_width(w * frac.clamp(0.0, 1.0));
    ui.painter()
        .rect_filled(f, CornerRadius::same((h / 2.0) as u8), ACCENT);
}

/// Hauptknopf (Akzent, Polster 7×18)
pub fn primary(ui: &mut Ui, text: impl Into<String>, enabled: bool) -> egui::Response {
    Btn::new(text)
        .look(Look::Primary)
        .pad(18.0, 7.0)
        .enabled(enabled)
        .show(ui)
}

/// Beschriftetes Feld (12 px grau darüber)
pub fn field<R>(ui: &mut Ui, label: &str, f: impl FnOnce(&mut Ui) -> R) -> R {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        ui.label(RichText::new(label).font(theme::font(12.0)).color(MUTED));
        f(ui)
    })
    .inner
}

// ------------------------------------------------------------ Export

struct Preset {
    id: &'static str,
    container: Container,
    codec: VideoCodec,
    short: u32,
    quality: Quality,
    aspect: Option<(u32, u32)>,
}

const PRESETS: [Preset; 10] = [
    Preset {
        id: "youtube",
        container: Container::Mp4,
        codec: VideoCodec::H264,
        short: 1080,
        quality: Quality::High,
        aspect: Some((16, 9)),
    },
    Preset {
        id: "youtube4k",
        container: Container::Mp4,
        codec: VideoCodec::H264,
        short: 2160,
        quality: Quality::High,
        aspect: Some((16, 9)),
    },
    Preset {
        id: "vertical",
        container: Container::Mp4,
        codec: VideoCodec::H264,
        short: 1080,
        quality: Quality::Medium,
        aspect: Some((9, 16)),
    },
    Preset {
        id: "instagram",
        container: Container::Mp4,
        codec: VideoCodec::H264,
        short: 1080,
        quality: Quality::Medium,
        aspect: Some((4, 5)),
    },
    Preset {
        id: "hq",
        container: Container::Mp4,
        codec: VideoCodec::Hevc,
        short: 2160,
        quality: Quality::High,
        aspect: None,
    },
    Preset {
        id: "small",
        container: Container::Mp4,
        codec: VideoCodec::H264,
        short: 720,
        quality: Quality::Low,
        aspect: None,
    },
    Preset {
        id: "webm",
        container: Container::Webm,
        codec: VideoCodec::Vp9,
        short: 1080,
        quality: Quality::Medium,
        aspect: None,
    },
    Preset {
        id: "av1",
        container: Container::Mp4,
        codec: VideoCodec::Av1,
        short: 1080,
        quality: Quality::Medium,
        aspect: None,
    },
    Preset {
        id: "mp3",
        container: Container::Mp3,
        codec: VideoCodec::H264,
        short: 1080,
        quality: Quality::Medium,
        aspect: None,
    },
    Preset {
        id: "wav",
        container: Container::Wav,
        codec: VideoCodec::H264,
        short: 1080,
        quality: Quality::Medium,
        aspect: None,
    },
];
const CONTAINERS: [Container; 5] = [
    Container::Mp4,
    Container::Mov,
    Container::Webm,
    Container::Mp3,
    Container::Wav,
];
const QUALITIES: [Quality; 3] = [Quality::Low, Quality::Medium, Quality::High];
const SHORTS: [u32; 5] = [480, 720, 1080, 1440, 2160];
const TARGETS: [f64; 3] = [-14.0, -16.0, -23.0];

fn ext(c: Container) -> &'static str {
    match c {
        Container::Mp4 => "mp4",
        Container::Mov => "mov",
        Container::Webm => "webm",
        Container::Mp3 => "mp3",
        Container::Wav => "wav",
    }
}

fn codec_name(c: VideoCodec, long: bool) -> &'static str {
    match c {
        VideoCodec::H264 => "H.264",
        VideoCodec::Hevc if long => "H.265 (HEVC)",
        VideoCodec::Hevc => "H.265",
        VideoCodec::Av1 => "AV1",
        VideoCodec::Vp9 => "VP9",
        VideoCodec::ProRes => "ProRes",
    }
}

fn codecs_for(c: Container) -> Vec<VideoCodec> {
    match c {
        Container::Webm => vec![VideoCodec::Vp9, VideoCodec::Av1],
        Container::Mov => vec![VideoCodec::H264, VideoCodec::Hevc, VideoCodec::ProRes],
        _ => vec![VideoCodec::H264, VideoCodec::Hevc, VideoCodec::Av1],
    }
}

pub struct ExportDialog {
    preset: usize,
    normalize: bool,
    target: f64,
    container: Container,
    codec: VideoCodec,
    short: u32,
    quality: Quality,
    hardware: bool,
    /// Durchsichtiger Hintergrund (WebM/VP9, MOV/ProRes)
    alpha: bool,
    /// Während eines Exports die Einstellungen für einen weiteren zeigen
    adding: bool,
    whole: bool,
    from: f64,
    to: f64,
}

impl Default for ExportDialog {
    fn default() -> Self {
        Self {
            preset: 0,
            normalize: true,
            target: -14.0,
            container: Container::Mp4,
            codec: VideoCodec::H264,
            short: 1080,
            quality: Quality::High,
            hardware: true,
            alpha: false,
            adding: false,
            whole: true,
            from: 0.0,
            to: 0.0,
        }
    }
}

/// Zustand eines laufenden/fertigen Exports (aus den Ereignissen)
#[derive(Default)]
pub struct Exporting {
    pub open: bool,
    pub running: bool,
    pub progress: Option<editor_export::Progress>,
    pub report: Option<(String, f64, String)>,
    pub error: Option<String>,
}

impl Exporting {
    pub fn percent(&self) -> u32 {
        self.progress.as_ref().map_or(0, |p| {
            (p.done as f64 / p.total.max(1) as f64 * 100.0) as u32
        })
    }

    pub fn event(&mut self, name: &str, payload: &serde_json::Value) {
        match name {
            "export-progress" => {
                let g = |k: &str| payload.get(k).and_then(|v| v.as_f64()).unwrap_or(0.0);
                self.progress = Some(editor_export::Progress {
                    done: g("done") as u64,
                    total: g("total") as u64,
                    elapsed_secs: g("elapsedSecs"),
                    eta_secs: g("etaSecs"),
                    encoder: payload
                        .get("encoder")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .into(),
                });
            }
            "export-done" => {
                self.running = false;
                let path = payload
                    .get("path")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let enc = payload
                    .get("videoEncoder")
                    .and_then(|v| v.as_str())
                    .or(payload.get("audioEncoder").and_then(|v| v.as_str()))
                    .unwrap_or("")
                    .to_string();
                self.report = Some((
                    path,
                    payload
                        .get("elapsedSecs")
                        .and_then(|v| v.as_f64())
                        .unwrap_or(0.0),
                    enc,
                ));
            }
            "export-error" => {
                self.running = false;
                if !payload
                    .get("cancelled")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false)
                {
                    self.error = payload
                        .get("message")
                        .and_then(|v| v.as_str())
                        .map(str::to_string);
                }
            }
            _ => {}
        }
    }
}

impl ExportDialog {
    fn apply_preset(&mut self, i: usize) {
        self.preset = i;
        let p = &PRESETS[i];
        (self.container, self.codec, self.short, self.quality) =
            (p.container, p.codec, p.short, p.quality);
    }

    pub fn show(&mut self, ctx: &egui::Context, app: &mut MeldoriApp) {
        let duration = app.duration();
        if self.to == 0.0 && duration > 0.0 {
            self.to = (duration * 100.0).round() / 100.0;
        }
        if !codecs_for(self.container).contains(&self.codec) {
            self.codec = codecs_for(self.container)[0];
        }
        let has_video = matches!(
            self.container,
            Container::Mp4 | Container::Mov | Container::Webm
        );
        let (w, h) = size_for(&app.view.project, self.short);
        let pro = app.settings.pro_mode;
        let close = frame(ctx, "export", &t("export.title"), 460.0, true, |ui| {
            let ex = &app.exporting;
            if !ex.running {
                self.adding = false;
            }
            if ex.running && !self.adding {
                bar(ui, ex.percent() as f32 / 100.0, 10.0);
                let p = ex.progress.as_ref();
                let eta = p.map_or(0.0, |p| p.eta_secs);
                muted(
                    ui,
                    format!(
                        "{} % · {} {}:{:02} · {}",
                        ex.percent(),
                        t("export.remaining"),
                        (eta / 60.0) as u32,
                        (eta % 60.0).round() as u32,
                        p.map_or("…".into(), |p| p.encoder.clone())
                    ),
                    13.0,
                );
                if !app.export_queue.is_empty() {
                    muted(ui, format!("{}: {}", t("export.queueWaiting"), app.export_queue.len()), 12.0);
                }
                ui.horizontal(|ui| {
                    if Btn::new(t("export.cancel")).show(ui).clicked() {
                        app.host.export_cancel();
                    }
                    if pro && Btn::new(format!("+ {}", t("export.queueMore"))).show(ui).clicked() {
                        self.adding = true;
                    }
                });
                return;
            }
            if !app.exporting.running && !app.export_queue.is_empty() {
                ui.horizontal(|ui| {
                    muted(ui, format!("{}: {}", t("export.queueWaiting"), app.export_queue.len()), 12.0);
                    if Btn::new(t("export.queueStart")).show(ui).clicked()
                        && let Some((s, project)) = app.export_queue.pop_front()
                    {
                        app.exporting = Exporting { open: true, running: true, ..Default::default() };
                        if let Err(e) = app.host.export_project(project, s) {
                            app.exporting.running = false;
                            app.exporting.error = Some(e);
                        }
                    }
                    if Btn::new(t("export.queueClear")).show(ui).clicked() {
                        app.export_queue.clear();
                    }
                });
            }
            let ex = &app.exporting;
            if let Some((path, secs, enc)) = ex.report.clone() {
                ui.label(
                    RichText::new(format!(
                        "✓ {} ({} s, {enc})",
                        t("export.done"),
                        secs.round()
                    ))
                    .font(theme::font(13.0))
                    .color(OK),
                );
                muted(ui, path.clone(), 12.0);
                if Btn::new(t("export.reveal")).show(ui).clicked() {
                    crate::timeline::reveal(std::path::Path::new(&path));
                }
            }
            if let Some(e) = ex.error.clone() {
                ui.label(RichText::new(e).font(theme::font(13.0)).color(theme::BAD));
            }
            field(ui, &t("export.preset"), |ui| {
                let opts: Vec<String> = PRESETS
                    .iter()
                    .map(|p| t(&format!("export.p.{}", p.id)))
                    .collect();
                if let Some(i) =
                    select(ui, "preset", self.preset, &opts, ui.available_width())
                {
                    self.apply_preset(i);
                }
            });
            let s = app.view.project.settings.clone();
            if let Some((a, b)) = PRESETS[self.preset].aspect
                && has_video
                && ((s.width as f64 / s.height as f64) - a as f64 / b as f64).abs() > 0.01
            {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(t("export.aspectHint"))
                            .font(theme::font(12.0))
                            .color(theme::CREAM),
                    );
                    if Btn::new(t("export.aspectFix"))
                        .font(theme::font(12.0))
                        .pad(8.0, 2.0)
                        .show(ui)
                        .clicked()
                    {
                        let (fw, fh) = if a >= b {
                            (1080 * a / b, 1080)
                        } else {
                            (1080, 1080 * b / a)
                        };
                        let fr = s.frame_rate;
                        match app.host.project_set_format(fw, fh, fr.num, fr.den) {
                            Ok(v) => app.view = v,
                            Err(e) => app.toast(e),
                        }
                    }
                });
            }
            if !pro {
                let v = if has_video {
                    format!(" · {} · {w} × {h}", codec_name(self.codec, false))
                } else {
                    String::new()
                };
                muted(
                    ui,
                    format!(
                        "{}{v} · {}",
                        ext(self.container).to_uppercase(),
                        crate::widgets::format_time(duration)
                    ),
                    12.0,
                );
            } else {
                // Zwei Spalten mit 10 px Abstand, rechts bündig mit den breiten Feldern
                let half = (ui.available_width() - 10.0) / 2.0 + 8.0;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    field(ui, &t("export.container"), |ui| {
                        let opts: Vec<String> =
                            CONTAINERS.iter().map(|c| ext(*c).to_uppercase()).collect();
                        let cur = CONTAINERS
                            .iter()
                            .position(|c| *c == self.container)
                            .unwrap_or(0);
                        if let Some(i) = select(ui, "container", cur, &opts, half - 8.0) {
                            self.container = CONTAINERS[i];
                        }
                    });
                    if has_video {
                        field(ui, &t("export.codec"), |ui| {
                            let list = codecs_for(self.container);
                            let opts: Vec<String> = list
                                .iter()
                                .map(|c| codec_name(*c, true).to_string())
                                .collect();
                            let cur = list.iter().position(|c| *c == self.codec).unwrap_or(0);
                            if let Some(i) = select(ui, "codec", cur, &opts, half - 8.0) {
                                self.codec = list[i];
                            }
                        });
                    }
                });
                if has_video {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 10.0;
                        field(ui, &t("export.resolution"), |ui| {
                            let opts: Vec<String> =
                                SHORTS.iter().map(|r| format!("{r}p")).collect();
                            let cur = SHORTS.iter().position(|r| *r == self.short).unwrap_or(2);
                            if let Some(i) = select(ui, "short", cur, &opts, half - 8.0) {
                                self.short = SHORTS[i];
                            }
                        });
                        field(ui, &t("export.quality"), |ui| {
                            let opts: Vec<String> = ["low", "medium", "high"]
                                .iter()
                                .map(|q| t(&format!("export.q.{q}")))
                                .collect();
                            let cur = QUALITIES
                                .iter()
                                .position(|q| *q == self.quality)
                                .unwrap_or(2);
                            if let Some(i) = select(ui, "quality", cur, &opts, half - 8.0) {
                                self.quality = QUALITIES[i];
                            }
                        });
                    });
                    let fr = s.frame_rate;
                    muted(
                        ui,
                        format!(
                            "{w} × {h} · {} fps",
                            (fr.num as f64 / fr.den as f64 * 100.0).round() / 100.0
                        ),
                        12.0,
                    );
                    ui.checkbox(
                        &mut self.hardware,
                        RichText::new(t("export.hardware")).font(theme::font(13.0)),
                    );
                    if matches!(self.container, Container::Webm | Container::Mov)
                        && ui
                            .checkbox(&mut self.alpha, RichText::new(t("export.alpha")).font(theme::font(13.0)))
                            .on_hover_text(t("export.alphaHint"))
                            .changed()
                        && self.alpha
                    {
                        self.codec = if self.container == Container::Mov { VideoCodec::ProRes } else { VideoCodec::Vp9 };
                    }
                }
                ui.horizontal(|ui| {
                    ui.radio_value(
                        &mut self.whole,
                        true,
                        RichText::new(format!(
                            "{} ({})",
                            t("export.whole"),
                            crate::widgets::format_time(duration)
                        ))
                        .font(theme::font(13.0)),
                    );
                    ui.radio_value(
                        &mut self.whole,
                        false,
                        RichText::new(t("export.part")).font(theme::font(13.0)),
                    );
                    if !self.whole {
                        if let Some(v) = number(ui, self.from, 0.1, 70.0) {
                            self.from = v.max(0.0);
                        }
                        ui.label("–");
                        if let Some(v) = number(ui, self.to, 0.1, 70.0) {
                            self.to = v.max(0.0);
                        }
                        ui.label(RichText::new("s").font(theme::font(13.0)));
                    }
                });
            }
            ui.checkbox(
                &mut self.normalize,
                RichText::new(t("export.normalize")).font(theme::font(13.0)),
            );
            // Zielwert in eigener Zeile: neben dem langen Text ragte er über den Rand
            ui.horizontal(|ui| {
                if pro && self.normalize {
                    ui.add_space(24.0);
                    let opts: Vec<String> = TARGETS
                        .iter()
                        .map(|v| {
                            format!(
                                "{v} LUFS{}",
                                if *v == -14.0 {
                                    " (YouTube/TikTok)"
                                } else if *v == -23.0 {
                                    " (TV)"
                                } else {
                                    ""
                                }
                            )
                        })
                        .collect();
                    let cur = TARGETS.iter().position(|v| *v == self.target).unwrap_or(0);
                    if let Some(i) = select(ui, "lufs", cur, &opts, ui.available_width()) {
                        self.target = TARGETS[i];
                    }
                }
            });
            ui.horizontal(|ui| {
                if has_video && Btn::new(t("export.png")).show(ui).clicked() {
                    app.save_png();
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let start = !self.adding && primary(ui, t("export.start"), duration > 0.0).clicked();
                    let queue = pro
                        && duration > 0.0
                        && Btn::new(t("export.queue")).show(ui).on_hover_text(t("export.queueHint")).clicked();
                    if start || queue {
                        let tpl = ExportSettings {
                            path: Default::default(),
                            container: self.container,
                            video_codec: self.codec,
                            width: w,
                            height: h,
                            quality: self.quality,
                            hardware: self.hardware,
                            range: (!self.whole).then(|| {
                                (
                                    Time::from_seconds_f64(self.from),
                                    Time::from_seconds_f64(self.to),
                                )
                            }),
                            encoder_override: None,
                            loudness_target: self.normalize.then_some(self.target),
                            alpha: pro
                                && self.alpha
                                && matches!((self.container, self.codec), (Container::Webm, VideoCodec::Vp9) | (Container::Mov, VideoCodec::ProRes)),
                        };
                        app.start_export(tpl, ext(self.container), queue);
                        self.adding = false;
                    }
                });
            });
        });
        if close {
            app.exporting.open = false;
        }
    }
}

// ------------------------------------------------------------ Einstellungen

const FFMPEG_SOURCE: &str =
    "https://github.com/BtbN/FFmpeg-Builds/releases/tag/autobuild-2026-12-08-12-40";

/// Adresse im Standardbrowser öffnen
pub fn open_url(url: &str) {
    let _ = std::process::Command::new("explorer").arg(url).spawn();
}

fn h3(ui: &mut Ui, text: String) {
    ui.label(RichText::new(text).font(theme::semibold(13.0)));
}

pub fn settings_dialog(ctx: &egui::Context, app: &mut MeldoriApp) {
    let mut s = app.settings.clone();
    let mut lang = crate::i18n::english();
    let close = frame(ctx, "settings", &t("settings.title"), 480.0, true, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            for (tab, key) in [(false, "settings.general"), (true, "settings.about")] {
                if Btn::new(t(key))
                    .look(Look::Tab {
                        active: app.settings_about == tab,
                    })
                    .show(ui)
                    .clicked()
                {
                    app.settings_about = tab;
                }
            }
        });
        if !app.settings_about {
            ui.horizontal(|ui| {
                ui.checkbox(&mut s.pro_mode, "");
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.label(RichText::new(t("settings.proMode")).font(theme::semibold(13.0)));
                    muted(ui, t("settings.proModeHint"), 12.0);
                });
            });
            field(ui, &t("settings.language"), |ui| {
                let opts = vec!["Deutsch".to_string(), "English".to_string()];
                if let Some(i) =
                    select(ui, "lang", lang as usize, &opts, ui.available_width())
                {
                    lang = i == 1;
                }
            });
            field(ui, &t("settings.preview"), |ui| {
                let qs = [
                    PreviewQuality::Full,
                    PreviewQuality::Half,
                    PreviewQuality::Quarter,
                ];
                let opts: Vec<String> = ["full", "half", "quarter"]
                    .iter()
                    .map(|k| t(&format!("settings.preview.{k}")))
                    .collect();
                let cur = qs.iter().position(|q| *q == s.preview_quality).unwrap_or(1);
                if let Some(i) = select(ui, "pq", cur, &opts, ui.available_width()) {
                    s.preview_quality = qs[i];
                }
                muted(ui, t("settings.previewHint"), 12.0);
            });
            if s.pro_mode {
                ui.horizontal(|ui| {
                    ui.checkbox(&mut s.use_proxies, "");
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.label(RichText::new(t("settings.proxies")).font(theme::font(13.0)));
                        muted(ui, t("settings.proxiesHint"), 12.0);
                    });
                });
            }
            field(ui, &t("settings.autosave"), |ui| {
                let vals = [0u64, 15, 30, 60, 120, 300];
                let opts: Vec<String> = vals
                    .iter()
                    .map(|v| {
                        if *v == 0 {
                            t("settings.off")
                        } else if *v < 60 {
                            format!("{v} s")
                        } else {
                            format!("{} min", v / 60)
                        }
                    })
                    .collect();
                let cur = vals
                    .iter()
                    .position(|v| *v == s.autosave_seconds)
                    .unwrap_or(2);
                if let Some(i) = select(ui, "as", cur, &opts, ui.available_width()) {
                    s.autosave_seconds = vals[i];
                }
            });
            ui.checkbox(
                &mut s.check_updates,
                RichText::new(t("settings.checkUpdates")).font(theme::font(13.0)),
            );
            ui.horizontal(|ui| {
                ui.checkbox(&mut s.mcp_enabled, "");
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.label(RichText::new(t("settings.mcp")).font(theme::font(13.0)));
                    muted(ui, t("settings.mcpHint"), 12.0);
                });
            });
            ui.horizontal(|ui| {
                let checking = app.updater.checking;
                if Btn::new(if checking {
                    t("update.checking")
                } else {
                    t("update.checkNow")
                })
                .enabled(!checking)
                .show(ui)
                .clicked()
                {
                    app.check_update(false);
                }
                if let Some(e) = &app.updater.error {
                    ui.label(RichText::new(e).font(theme::font(12.0)).color(theme::BAD));
                }
            });
        } else {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Meldori").font(theme::semibold(14.0)));
                ui.label(RichText::new(editor_host::APP_VERSION).font(theme::font(14.0)));
            });
            muted(ui, t("settings.aboutText"), 12.0);
            h3(ui, t("settings.thirdParty"));
            let ff = editor_host::ffmpeg_info().ok();
            muted(
                ui,
                format!(
                    "FFmpeg {} ({}) – {}",
                    ff.as_ref()
                        .map_or(String::new(), |f| f.avcodec_version.clone()),
                    ff.as_ref().map_or("LGPL".into(), |f| f.license.clone()),
                    t("settings.ffmpegNote")
                ),
                12.0,
            );
            ui.horizontal(|ui| {
                if Btn::new(t("settings.ffmpegSource")).show(ui).clicked() {
                    open_url(FFMPEG_SOURCE);
                }
                if Btn::new(t("settings.ffmpegLegal")).show(ui).clicked() {
                    open_url("https://www.ffmpeg.org/legal.html");
                }
            });
            muted(ui, t("settings.otherLibs"), 12.0);
            let log = app.host.crash_log();
            if log.exists() {
                h3(ui, t("settings.crashLog"));
                muted(ui, t("settings.crashLogHint"), 12.0);
                if Btn::new(t("settings.crashLogShow")).show(ui).clicked() {
                    crate::timeline::reveal(&log);
                }
            }
        }
    });
    if lang != crate::i18n::english() {
        crate::i18n::set_english(lang);
        s.language = Some(if lang { "en".into() } else { "de".into() });
    }
    if s != app.settings {
        app.save_settings(s);
    }
    if close {
        app.settings_open = false;
    }
}

// ------------------------------------------------------------ Update

pub fn update_dialog(ctx: &egui::Context, app: &mut MeldoriApp) {
    let Some(a) = app.updater.available.clone() else {
        app.updater.dialog = false;
        return;
    };
    let busy = app.updater.downloading.is_some();
    let mut later = false;
    let close = frame(
        ctx,
        "update",
        &t("update.title").replace("{v}", &a.version),
        460.0,
        !busy,
        |ui| {
            muted(ui, t("update.hint"), 13.0);
            if !a.notes.is_empty() {
                egui::ScrollArea::vertical()
                    .max_height(220.0)
                    .show(ui, |ui| {
                        ui.add(
                            egui::Label::new(
                                RichText::new(&a.notes).font(theme::font(12.0)).color(TEXT),
                            )
                            .wrap(),
                        );
                    });
            }
            if let Some(f) = app.updater.downloading {
                bar(ui, f, 8.0);
                muted(
                    ui,
                    format!("{} {} %", t("update.downloading"), (f * 100.0).round()),
                    12.0,
                );
            }
            if let Some(e) = &app.updater.error {
                ui.label(RichText::new(e).font(theme::font(12.0)).color(theme::BAD));
            }
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if primary(ui, t("update.install"), !busy).clicked() {
                        app.install_update();
                    }
                    if Btn::new(t("update.later"))
                        .enabled(!busy)
                        .show(ui)
                        .clicked()
                    {
                        later = true;
                    }
                });
            });
        },
    );
    if close || later {
        app.updater.dialog = false;
    }
}

// ------------------------------------------------------------ Video-Link

/// Marker umbenennen (Rechtsklick auf einen Marker → Umbenennen).
pub fn marker_dialog(ctx: &egui::Context, app: &mut MeldoriApp) {
    let Some((id, label)) = &mut app.marker_edit else { return };
    let mut ok = false;
    let close = frame(ctx, "marker", &t("marker.rename"), 360.0, true, |ui| {
        let r = ui.add(egui::TextEdit::singleline(label).hint_text(t("marker.placeholder")).desired_width(f32::INFINITY).font(theme::font(14.0)));
        // Fokus nur beim Öffnen setzen, sonst geht Enter verloren
        if ui.memory(|m| m.focused().is_none()) {
            r.request_focus();
        }
        if (r.lost_focus() || r.has_focus()) && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            ok = true;
        }
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if primary(ui, t("common.ok"), true).clicked() {
                    ok = true;
                }
            });
        });
    });
    if ok {
        let (id, label) = (id.clone(), label.trim().to_string());
        if let Some(m) = app.view.project.timeline.markers.iter().find(|m| m.id == id) {
            let time = m.time;
            app.edit(editor_core::project::Edit::SetMarker { id, time, label });
        }
        app.marker_edit = None;
    } else if close {
        app.marker_edit = None;
    }
}

pub fn link_dialog(ctx: &egui::Context, app: &mut MeldoriApp) {
    let Some(l) = &mut app.link else { return };
    let running = l.progress.is_some();
    let mut start = false;
    let mut cancel = false;
    let close = frame(ctx, "link", &t("link.title"), 480.0, !running, |ui| {
        muted(ui, t("link.hint"), 12.0);
        let r = ui.add_enabled(
            !running,
            egui::TextEdit::singleline(&mut l.url)
                .hint_text("https://www.youtube.com/watch?v=…")
                .desired_width(f32::INFINITY)
                .font(theme::font(14.0)),
        );
        if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            start = true;
        }
        muted(ui, t("link.legal"), 11.0);
        if let Some(p) = l.progress {
            bar(ui, p, 8.0);
            muted(
                ui,
                format!("{} {} %", t("link.loading"), (p * 100.0).round()),
                12.0,
            );
        }
        if let Some(e) = &l.error {
            ui.add(
                egui::Label::new(RichText::new(e).font(theme::font(13.0)).color(theme::BAD)).wrap(),
            );
        }
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if running {
                    if Btn::new(t("common.cancel")).show(ui).clicked() {
                        cancel = true;
                    }
                } else if primary(ui, t("link.start"), l.url.trim().starts_with("http")).clicked() {
                    start = true;
                }
            });
        });
    });
    if start && !running && l.url.trim().starts_with("http") {
        l.progress = Some(0.0);
        l.error = None;
        let url = l.url.clone();
        app.host.link_start(url);
    }
    if cancel {
        app.host.link_cancel();
    }
    if close {
        app.link = None;
    }
}
