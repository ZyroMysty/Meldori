//! Automatische Untertitel (wie SubtitleDialog.svelte / SubtitleEditor.svelte): Modell wählen,
//! erstellen lassen, Ergebnis als Untertitel-Spur; Editor mit Liste, Zusammenlegen, SRT.

use crate::app::{DialogDone, MeldoriApp};
use crate::dialogs::{bar, field, frame, muted, primary};
use crate::i18n::t;
use crate::library::label;
use crate::theme::{self, ACCENT, MUTED, TEXT};
use crate::widgets::{Btn, Look, select};
use editor_core::project::{Clip, Edit, Generator, SubtitleLine, TextSpec};
use editor_core::time::{TICKS_PER_SECOND, Time};
use editor_plugin_api::PluginKind;
use egui::{Color32, CornerRadius, Frame, Margin, RichText, Stroke};
use std::collections::HashMap;

const LANGS: [&str; 13] = [
    "auto", "de", "en", "fr", "es", "it", "nl", "pl", "tr", "pt", "ru", "uk", "ar",
];

#[derive(Default)]
pub struct Subs {
    pub dialog: bool,
    pub clip_ids: Vec<String>,
    pub running: bool,
    pub progress: f32,
    pub error: Option<String>,
    pub editor_track: Option<String>,
    /// Modell-Downloads: Plugin-ID → 0–1
    pub downloads: HashMap<String, f32>,
    model: Option<String>,
    language: usize,
    group: u64,
    buffers: HashMap<String, String>,
}

fn mb(b: Option<u64>) -> String {
    format!("{} MB", (b.unwrap_or(0) as f64 / 1e6).round())
}

fn fmt(ticks: i64) -> String {
    let s = ticks as f64 / TICKS_PER_SECOND as f64;
    format!("{}:{:04.1}", (s / 60.0).floor(), s % 60.0)
}

/// Zeilenumbruch wie bei der Erkennung: höchstens ~42 Zeichen, auf zwei Zeilen verteilt.
fn wrap(text: &str) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= 42 {
        return flat;
    }
    let words: Vec<&str> = flat.split(' ').collect();
    let mut best = flat.clone();
    let mut diff = usize::MAX;
    for i in 1..words.len() {
        let (a, b) = (words[..i].join(" "), words[i..].join(" "));
        let d = a.chars().count().abs_diff(b.chars().count());
        if d < diff {
            (best, diff) = (format!("{a}\n{b}"), d);
        }
    }
    best
}

impl MeldoriApp {
    pub fn open_subtitles(&mut self, clip_ids: Vec<String>) {
        self.subs.dialog = true;
        self.subs.clip_ids = clip_ids;
        self.subs.error = None;
        self.subs.progress = 0.0;
    }

    pub fn subtitles_event(&mut self, name: &str, payload: &serde_json::Value) {
        match name {
            "subtitles-progress" => {
                self.subs.progress = payload.as_f64().unwrap_or(0.0) as f32 / 100.0
            }
            "subtitles-done" => {
                self.subs.running = false;
                if let Some(e) = payload.get("error").and_then(|e| e.as_str()) {
                    if !e.to_lowercase().contains("abgebrochen")
                        && !e.to_lowercase().contains("cancel")
                    {
                        self.subs.error = Some(e.into());
                    }
                    return;
                }
                let lines: Vec<SubtitleLine> = payload
                    .get("lines")
                    .and_then(|l| serde_json::from_value(l.clone()).ok())
                    .unwrap_or_default();
                if lines.is_empty() {
                    self.subs.error = Some(t("subs.nothing"));
                    return;
                }
                let n = lines.len();
                let lang = payload
                    .get("language")
                    .and_then(|l| l.as_str())
                    .unwrap_or("")
                    .to_string();
                let y = (self.view.project.settings.height as f64 * 0.37).round();
                if self.edit(Edit::AddSubtitles {
                    lines,
                    style: crate::library::subtitle_style(),
                    y,
                }) {
                    self.subs.dialog = false;
                    self.subs.editor_track = self
                        .view
                        .project
                        .timeline
                        .tracks
                        .iter()
                        .find(|t| t.subtitles)
                        .map(|t| t.id.clone());
                    self.toast(
                        t("subs.done")
                            .replace("{n}", &n.to_string())
                            .replace("{lang}", &lang),
                    );
                }
            }
            "model-progress" => {
                if let Some(id) = payload.get("id").and_then(|v| v.as_str()) {
                    let (d, tot) = (
                        payload["done"].as_f64().unwrap_or(0.0),
                        payload["total"].as_f64().unwrap_or(1.0).max(1.0),
                    );
                    self.subs.downloads.insert(id.into(), (d / tot) as f32);
                }
            }
            "model-done" => {
                if let Some(id) = payload.get("id").and_then(|v| v.as_str()) {
                    self.subs.downloads.remove(id);
                }
                match payload.get("error").and_then(|e| e.as_str()) {
                    Some(e) => self.toast(format!("{}: {e}", t("subs.downloadFailed"))),
                    None => self.toast(t("subs.downloaded")),
                }
            }
            _ => {}
        }
    }

    pub fn download_model(&mut self, id: &str) {
        self.subs.downloads.insert(id.into(), 0.0);
        if let Err(e) = self.host.model_download(id) {
            self.subs.downloads.remove(id);
            self.toast(e);
        }
    }

    pub fn save_srt(&mut self, track_id: String) {
        self.spawn_dialog_pub(move |parent| {
            crate::app::file_dialog(parent)
                .add_filter("SRT", &["srt"])
                .set_file_name("Untertitel.srt")
                .save_file()
                .map(|p| DialogDone::Srt(track_id, p))
        });
    }
}

pub fn dialogs(ctx: &egui::Context, app: &mut MeldoriApp) {
    if app.subs.dialog {
        create_dialog(ctx, app);
    }
    if app.subs.editor_track.is_some() {
        editor_dialog(ctx, app);
    }
}

fn create_dialog(ctx: &egui::Context, app: &mut MeldoriApp) {
    let models: Vec<_> = app
        .plugins
        .iter()
        .filter(|p| p.kind == PluginKind::Model)
        .cloned()
        .collect();
    if !app
        .subs
        .model
        .as_ref()
        .is_some_and(|m| models.iter().any(|x| &x.id == m))
    {
        let ready: Vec<_> = models.iter().filter(|m| m.model_ready).collect();
        app.subs.model = ready
            .iter()
            .find(|m| m.id.ends_with("genau") && !m.id.ends_with("sehr-genau"))
            .or(ready.first())
            .map(|m| m.id.clone())
            .or(models.first().map(|m| m.id.clone()));
    }
    let running = app.subs.running;
    let close = frame(ctx, "subs", &t("subs.title"), 460.0, !running, |ui| {
        let scope = if app.subs.clip_ids.is_empty() {
            t("subs.scopeAll")
        } else {
            t("subs.scopeClips").replace("{n}", &app.subs.clip_ids.len().to_string())
        };
        muted(ui, format!("{scope} {}", t("subs.local")), 12.0);
        if models.is_empty() {
            ui.add(
                egui::Label::new(
                    RichText::new(t("subs.noModel"))
                        .font(theme::font(13.0))
                        .color(theme::CREAM),
                )
                .wrap(),
            );
            if primary(ui, t("subs.findModel"), true).clicked() {
                app.subs.dialog = false;
                app.plugin_manager_open = true;
            }
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if Btn::new(t("common.close")).show(ui).clicked() {
                        app.subs.dialog = false;
                    }
                });
            });
            return;
        }
        let cur = models
            .iter()
            .position(|m| Some(&m.id) == app.subs.model.as_ref())
            .unwrap_or(0);
        let chosen = models[cur].clone();
        field(ui, &t("subs.model"), |ui| {
            let opts: Vec<String> = models
                .iter()
                .map(|m| {
                    format!(
                        "{} · {}{}",
                        label(&m.name),
                        mb(m.model_size),
                        if m.model_ready {
                            String::new()
                        } else {
                            format!(" · {}", t("subs.notLoaded"))
                        }
                    )
                })
                .collect();
            if let Some(i) = ui
                .add_enabled_ui(!running, |ui| {
                    select(ui, "model", cur, &opts, ui.available_width() - 8.0)
                })
                .inner
            {
                app.subs.model = Some(models[i].id.clone());
            }
        });
        if !chosen.model_ready {
            match app.subs.downloads.get(&chosen.id).copied() {
                Some(f) => {
                    bar(ui, f, 8.0);
                    muted(
                        ui,
                        format!(
                            "{} {} % · {}",
                            t("subs.downloading"),
                            (f * 100.0).round(),
                            mb(chosen.model_size)
                        ),
                        12.0,
                    );
                }
                None => {
                    muted(
                        ui,
                        t("subs.needDownload").replace("{size}", &mb(chosen.model_size)),
                        12.0,
                    );
                    if Btn::new(t("subs.download")).show(ui).clicked() {
                        app.download_model(&chosen.id);
                    }
                }
            }
        }
        field(ui, &t("subs.language"), |ui| {
            let opts: Vec<String> = LANGS.iter().map(|l| t(&format!("lang.{l}"))).collect();
            if let Some(i) = ui
                .add_enabled_ui(!running, |ui| {
                    select(
                        ui,
                        "lang",
                        app.subs.language,
                        &opts,
                        ui.available_width() - 8.0,
                    )
                })
                .inner
            {
                app.subs.language = i;
            }
        });
        if running {
            bar(ui, app.subs.progress, 8.0);
            muted(
                ui,
                format!(
                    "{} {} %",
                    t("subs.working"),
                    (app.subs.progress * 100.0).round()
                ),
                12.0,
            );
        }
        if let Some(e) = &app.subs.error {
            ui.add(
                egui::Label::new(RichText::new(e).font(theme::font(13.0)).color(theme::BAD)).wrap(),
            );
        }
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if running {
                    if Btn::new(t("common.cancel")).show(ui).clicked() {
                        app.host.subtitles_cancel();
                    }
                } else {
                    if primary(ui, t("subs.start"), chosen.model_ready).clicked() {
                        app.subs.running = true;
                        app.subs.progress = 0.0;
                        app.subs.error = None;
                        let lang = LANGS[app.subs.language];
                        let r = app.host.subtitles_start(
                            &chosen.id,
                            (lang != "auto").then(|| lang.to_string()),
                            app.subs.clip_ids.clone(),
                        );
                        if let Err(e) = r {
                            app.subs.running = false;
                            app.subs.error = Some(e);
                        }
                    }
                    if Btn::new(t("common.close")).show(ui).clicked() {
                        app.subs.dialog = false;
                    }
                }
            });
        });
    });
    if close {
        app.subs.dialog = false;
    }
}

fn editor_dialog(ctx: &egui::Context, app: &mut MeldoriApp) {
    let Some(track_id) = app.subs.editor_track.clone() else {
        return;
    };
    let Some(track) = app
        .view
        .project
        .timeline
        .tracks
        .iter()
        .find(|t| t.id == track_id)
        .cloned()
    else {
        app.subs.editor_track = None;
        return;
    };
    let lines: Vec<(Clip, TextSpec)> = track
        .clips
        .iter()
        .filter_map(|c| match &c.generator {
            Some(Generator::Text(s)) => Some((c.clone(), s.clone())),
            _ => None,
        })
        .collect();
    let ph = (app.playhead * TICKS_PER_SECOND as f64) as i64;
    let mut action: Option<Box<dyn FnOnce(&mut MeldoriApp)>> = None;
    let mut done = false;
    let close = frame(
        ctx,
        "subs-editor",
        &t("subs.editorTitle").replace("{n}", &lines.len().to_string()),
        620.0,
        true,
        |ui| {
            ui.horizontal(|ui| {
                muted(ui, t("subs.editorHint"), 12.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if Btn::new(t("subs.saveSrt")).show(ui).clicked() {
                        let id = track_id.clone();
                        action = Some(Box::new(move |a| a.save_srt(id)));
                    }
                });
            });
            egui::ScrollArea::vertical()
                .max_height(ctx.content_rect().height() * 0.55)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    for (i, (c, spec)) in lines.iter().enumerate() {
                        let active = app.selection.contains(&c.id);
                        let now = ph >= c.start.0 && ph < c.end().0;
                        Frame::new()
                            .fill(if now {
                                Color32::from_rgb(0x2f, 0x27, 0x52)
                            } else {
                                Color32::from_rgb(0x24, 0x1f, 0x3a)
                            })
                            .stroke(Stroke::new(
                                1.0,
                                if active { ACCENT } else { Color32::TRANSPARENT },
                            ))
                            .corner_radius(8)
                            .inner_margin(Margin::same(4))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    // Zeit: Klick springt hin
                                    let tr =
                                        Btn::new(format!("{}\n{}", fmt(c.start.0), fmt(c.end().0)))
                                            .font(theme::mono(11.0))
                                            .pad(6.0, 4.0)
                                            .min_width(62.0)
                                            .show(ui)
                                            .on_hover_text(t("subs.jump"));
                                    if tr.clicked() {
                                        let (id, s) = (c.id.clone(), c.start.as_seconds_f64());
                                        action = Some(Box::new(move |a| {
                                            a.seek(s);
                                            a.selection = vec![id];
                                        }));
                                    }
                                    let buf = app
                                        .subs
                                        .buffers
                                        .entry(c.id.clone())
                                        .or_insert_with(|| spec.text.clone());
                                    let id = egui::Id::unique(("sub-line", &c.id));
                                    if !ui.memory(|m| m.has_focus(id)) && *buf != spec.text {
                                        *buf = spec.text.clone();
                                    }
                                    let w = ui.available_width() - 40.0;
                                    let r = ui.add(
                                        egui::TextEdit::multiline(buf)
                                            .id(id)
                                            .desired_rows(2)
                                            .desired_width(w)
                                            .font(theme::font(13.0)),
                                    );
                                    if r.gained_focus() {
                                        app.subs.group += 1;
                                        let cid = c.id.clone();
                                        action = Some(Box::new(move |a| a.selection = vec![cid]));
                                    }
                                    if r.changed() {
                                        let (cid, text, group) =
                                            (c.id.clone(), buf.clone(), app.subs.group);
                                        let s = TextSpec {
                                            text,
                                            ..spec.clone()
                                        };
                                        action = Some(Box::new(move |a| {
                                            _ = a.edit_grouped(
                                                Edit::SetText {
                                                    clip_id: cid.clone(),
                                                    text: s,
                                                },
                                                Some(format!("subs-{cid}-{group}")),
                                            )
                                        }));
                                    }
                                    ui.vertical(|ui| {
                                        ui.spacing_mut().item_spacing.y = 4.0;
                                        let next = lines.get(i + 1).cloned();
                                        if Btn::new("⤓")
                                            .font(theme::font(12.0))
                                            .pad(8.0, 2.0)
                                            .enabled(next.is_some())
                                            .show(ui)
                                            .on_hover_text(t("subs.merge"))
                                            .clicked()
                                            && let Some((b, bspec)) = next
                                        {
                                            let (a_clip, a_spec) = (c.clone(), spec.clone());
                                            action = Some(Box::new(move |app| {
                                                let edits = vec![
                                                    Edit::DeleteClips {
                                                        clip_ids: vec![b.id.clone()],
                                                        ripple: false,
                                                    },
                                                    Edit::TrimClip {
                                                        clip_id: a_clip.id.clone(),
                                                        start: a_clip.start,
                                                        source_in: a_clip.source_in,
                                                        source_out: Time(
                                                            a_clip.source_in.0
                                                                + (b.end().0 - a_clip.start.0),
                                                        ),
                                                    },
                                                    Edit::SetText {
                                                        clip_id: a_clip.id.clone(),
                                                        text: TextSpec {
                                                            text: wrap(&format!(
                                                                "{} {}",
                                                                a_spec.text, bspec.text
                                                            )),
                                                            ..a_spec
                                                        },
                                                    },
                                                ];
                                                app.edit(Edit::Batch { edits });
                                            }));
                                        }
                                        if Btn::new("✕")
                                            .font(theme::font(12.0))
                                            .pad(8.0, 2.0)
                                            .show(ui)
                                            .on_hover_text(t("subs.delete"))
                                            .clicked()
                                        {
                                            let id = c.id.clone();
                                            action = Some(Box::new(move |a| {
                                                _ = a.edit(Edit::DeleteClips {
                                                    clip_ids: vec![id],
                                                    ripple: false,
                                                })
                                            }));
                                        }
                                    });
                                });
                            });
                    }
                });
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if primary(ui, t("subs.close"), true).clicked() {
                        done = true;
                    }
                    let current = lines
                        .iter()
                        .find(|(c, _)| app.selection.contains(&c.id))
                        .or(lines.first())
                        .cloned();
                    if let Some((_, style)) = current
                        && Btn::new(t("subs.applyStyle"))
                            .look(Look::Normal)
                            .show(ui)
                            .clicked()
                    {
                        let all: Vec<(String, String)> = lines
                            .iter()
                            .map(|(c, s)| (c.id.clone(), s.text.clone()))
                            .collect();
                        action = Some(Box::new(move |a| {
                            let edits = all
                                .into_iter()
                                .map(|(id, text)| Edit::SetText {
                                    clip_id: id,
                                    text: TextSpec {
                                        text,
                                        ..style.clone()
                                    },
                                })
                                .collect();
                            a.edit(Edit::Batch { edits });
                        }));
                    }
                });
            });
            let _ = (MUTED, TEXT, CornerRadius::ZERO);
        },
    );
    // Rückgängig/Wiederholen auch hier (außerhalb der Textfelder)
    if !ctx.egui_wants_keyboard_input() {
        let (z, zs, y) = ctx.input_mut(|i| {
            (
                i.consume_key(egui::Modifiers::CTRL, egui::Key::Z),
                i.consume_key(egui::Modifiers::CTRL | egui::Modifiers::SHIFT, egui::Key::Z),
                i.consume_key(egui::Modifiers::CTRL, egui::Key::Y),
            )
        });
        if z {
            app.undo();
        }
        if zs || y {
            app.redo();
        }
    }
    if let Some(a) = action {
        a(app);
    }
    if close || done {
        app.subs.editor_track = None;
    }
}
