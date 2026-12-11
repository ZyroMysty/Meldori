//! Eigenschaften des ausgewählten Clips (wie Inspector.svelte). Werte gelten am Abspielkopf;
//! ist eine Eigenschaft animiert, setzt jede Änderung dort einen Keyframe.

use crate::app::MeldoriApp;
use crate::i18n::t;
use crate::library::{label, plugin_name};
use crate::menu::{Item, Menu};
use crate::theme::{self, CREAM, MUTED, TEXT};
use crate::widgets::{Btn, Look, color, number, select, slider, toggle};
use editor_core::anim::Easing;
use editor_core::project::{
    Clip, Edit, EffectInstance, Generator, ParamName, TextAlign, TextAnimation, TextSpec,
};
use editor_core::time::{TICKS_PER_SECOND, Time};
use editor_plugin_api::{ParamKind, ParamSpec, PluginKind};
use egui::{Color32, CornerRadius, Frame, Margin, RichText, Ui};

const T: f64 = TICKS_PER_SECOND as f64;
const CROPS: [ParamName; 4] = [
    ParamName::CropLeft,
    ParamName::CropRight,
    ParamName::CropTop,
    ParamName::CropBottom,
];

struct Row {
    name: ParamName,
    label: String,
    min: f64,
    max: f64,
    unit: &'static str,
    factor: f64,
}

/// Änderung an einem Plugin-Parameter
enum Change {
    /// (Komponente, Wert, live beim Ziehen)
    Value(usize, f64, bool),
    Color([f64; 3]),
    Keyframe,
}

impl Change {
    /// Als Liste (Komponente, Wert) für die Bearbeitungen
    fn values(&self) -> Vec<(usize, f64)> {
        match self {
            Change::Value(c, v, _) => vec![(*c, *v)],
            Change::Color(rgb) => rgb.iter().copied().enumerate().collect(),
            Change::Keyframe => vec![],
        }
    }
    fn live(&self) -> bool {
        matches!(self, Change::Value(_, _, true))
    }
}

#[derive(Default)]
pub struct Inspector {
    /// Jede Reglerbewegung gehört zu einer Gruppe (ein Rückgängig-Schritt pro Ziehen)
    group: u64,
    /// Text des Textfelds (egui braucht einen eigenen Puffer)
    text_buf: (String, String),
}

fn h3(ui: &mut Ui, text: String, first: bool) {
    if !first {
        ui.add_space(2.0);
        let r = ui.available_rect_before_wrap();
        ui.painter().line_segment(
            [r.left_top(), r.right_top()],
            egui::Stroke::new(1.0, theme::BORDER),
        );
        ui.add_space(8.0);
    }
    ui.label(RichText::new(text).font(theme::semibold(13.0)));
}

/// Klappbare Gruppe: Trennlinie, Pfeil, Titel (+ Anzahl). Zustand gilt für alle Clips.
fn group(ui: &mut Ui, key: &str, title: String, badge: Option<usize>, default_open: bool) -> bool {
    ui.add_space(2.0);
    let r = ui.available_rect_before_wrap();
    ui.painter().line_segment(
        [r.left_top(), r.right_top()],
        egui::Stroke::new(1.0, theme::BORDER),
    );
    ui.add_space(4.0);
    let id = egui::Id::unique(("insp-group", key));
    let mut open = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(default_open);
    let (rect, resp) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 24.0), egui::Sense::click());
    let hover = resp.hovered();
    if hover {
        ui.painter()
            .rect_filled(rect.expand2(egui::vec2(6.0, 0.0)), 6, theme::CARD_HOVER);
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let p = ui.painter();
    let col = if hover { TEXT } else { theme::MUTED };
    p.text(
        rect.left_center(),
        egui::Align2::LEFT_CENTER,
        if open { "▾" } else { "▸" },
        theme::font(12.0),
        col,
    );
    let g = p.text(
        rect.left_center() + egui::vec2(16.0, 0.0),
        egui::Align2::LEFT_CENTER,
        title,
        theme::semibold(13.0),
        TEXT,
    );
    if let Some(n) = badge.filter(|n| *n > 0) {
        let b = egui::Rect::from_min_size(
            egui::pos2(g.right() + 6.0, rect.center().y - 8.0),
            egui::vec2(if n > 9 { 22.0 } else { 16.0 }, 16.0),
        );
        p.rect_filled(b, 8, theme::BUTTON);
        p.text(
            b.center(),
            egui::Align2::CENTER_CENTER,
            n.to_string(),
            theme::font(10.0),
            theme::ACCENT,
        );
    }
    if resp.clicked() {
        open = !open;
        ui.data_mut(|d| d.insert_temp(id, open));
    }
    open
}

fn muted(ui: &mut Ui, text: String, size: f32) {
    ui.add(egui::Label::new(RichText::new(text).font(theme::font(size)).color(MUTED)).wrap());
}

/// ◆-Knopf: aus, animiert (andere Stellen), hier
fn keyframe_button(ui: &mut Ui, here: bool, animated: bool) -> egui::Response {
    let c = if here {
        CREAM
    } else if animated {
        Color32::from_rgb(0x9a, 0x8f, 0xc4)
    } else {
        Color32::from_rgb(0x4a, 0x44, 0x66)
    };
    let (r, resp) = ui.allocate_exact_size(egui::vec2(20.0, 18.0), egui::Sense::click());
    ui.painter().text(
        r.center(),
        egui::Align2::CENTER_CENTER,
        "◆",
        theme::font(12.0),
        c,
    );
    resp.on_hover_text(if here {
        t("inspector.removeKey")
    } else {
        t("inspector.addKey")
    })
}

fn anim_badge(ui: &mut Ui) {
    let g = ui
        .painter()
        .layout_no_wrap(t("inspector.animated"), theme::font(10.0), CREAM);
    let (r, resp) = ui.allocate_exact_size(g.size() + egui::vec2(8.0, 2.0), egui::Sense::hover());
    ui.painter().rect_stroke(
        r,
        CornerRadius::same(4),
        egui::Stroke::new(1.0, CREAM),
        egui::StrokeKind::Inside,
    );
    ui.painter().galley(r.min + egui::vec2(4.0, 1.0), g, CREAM);
    resp.on_hover_text(t("inspector.animatedHint"));
}

pub(crate) fn easing_label(e: Easing) -> &'static str {
    match e {
        Easing::Linear => "linear",
        Easing::EaseIn => "easeIn",
        Easing::EaseOut => "easeOut",
        Easing::EaseInOut => "easeInOut",
        Easing::Hold => "hold",
    }
}
pub(crate) const EASINGS: [Easing; 5] = [
    Easing::Linear,
    Easing::EaseIn,
    Easing::EaseOut,
    Easing::EaseInOut,
    Easing::Hold,
];
const ANIMS: [TextAnimation; 6] = [
    TextAnimation::None,
    TextAnimation::Fade,
    TextAnimation::SlideUp,
    TextAnimation::SlideLeft,
    TextAnimation::Pop,
    TextAnimation::Typewriter,
];
fn anim_key(a: TextAnimation) -> &'static str {
    match a {
        TextAnimation::None => "none",
        TextAnimation::Fade => "fade",
        TextAnimation::SlideUp => "slideUp",
        TextAnimation::SlideLeft => "slideLeft",
        TextAnimation::Pop => "pop",
        TextAnimation::Typewriter => "typewriter",
    }
}

fn clamp_spec(spec: &ParamSpec, v: f64) -> f64 {
    match &spec.kind {
        ParamKind::Float { min, max, .. } => v.clamp(*min, *max),
        ParamKind::Int { min, max, .. } => v.round().clamp(*min as f64, *max as f64),
        ParamKind::Color { .. } => v.clamp(0.0, 1.0),
        _ => v,
    }
}

impl Inspector {
    pub fn show(&mut self, ui: &mut Ui, app: &mut MeldoriApp) {
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                Frame::new().inner_margin(Margin::same(16)).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 10.0;
                    ui.set_width(ui.available_width());
                    ui.label(
                        RichText::new(t("inspector.title"))
                            .font(theme::semibold(15.0))
                            .color(TEXT),
                    );
                    let clip = (app.selection.len() == 1)
                        .then(|| app.view.project.timeline.clip(&app.selection[0]).cloned())
                        .flatten();
                    match clip {
                        None => muted(
                            ui,
                            if app.selection.len() > 1 {
                                t("inspector.multi")
                            } else {
                                t("inspector.none")
                            },
                            13.0,
                        ),
                        Some(c) => self.clip(ui, app, &c),
                    }
                });
            });
    }

    fn clip(&mut self, ui: &mut Ui, app: &mut MeldoriApp, c: &Clip) {
        let media = app.view.project.media(&c.media_id).cloned();
        let pro = app.settings.pro_mode;
        let frame = app
            .view
            .project
            .settings
            .frame_rate
            .frame_duration()
            .map_or(T / 30.0, |d| d.0 as f64);
        let proj_width = app.view.project.settings.width as f64;
        let ph = (app.playhead * T) as i64;
        let at = ph.clamp(c.start.0, c.end().0 - 1);
        let inside = ph >= c.start.0 && ph < c.end().0;
        let st = c.source_time(Time(at));
        let has_video =
            media.as_ref().is_some_and(|m| m.info.video.is_some()) || c.generator.is_some();

        match &c.generator {
            Some(Generator::Text(spec)) => {
                h3(ui, t("text.title"), true);
                self.text_editor(ui, app, c, spec);
            }
            Some(Generator::Plugin {
                plugin_id, params, ..
            }) => {
                h3(ui, plugin_name(app, plugin_id), true);
                if let Some(p) = app.plugins.iter().find(|p| &p.id == plugin_id).cloned() {
                    for spec in &p.params {
                        let defaults = p.defaults.get(&spec.id).cloned().unwrap_or(vec![0.0]);
                        let values: Vec<f64> = defaults
                            .iter()
                            .enumerate()
                            .map(|(i, d)| {
                                params
                                    .get(&spec.id)
                                    .and_then(|v| v.get(i))
                                    .map_or(*d, |p| p.value)
                            })
                            .collect();
                        if let Some(ch) =
                            self.param_field(ui, app, spec, &values, false, false, false)
                        {
                            let edits = ch
                                .values()
                                .into_iter()
                                .map(|(component, v)| Edit::SetGeneratorParam {
                                    clip_id: c.id.clone(),
                                    name: spec.id.clone(),
                                    component,
                                    value: clamp_spec(spec, v),
                                })
                                .collect();
                            self.apply(
                                app,
                                Edit::Batch { edits },
                                ch.live(),
                                &format!("{}-gen-{}", c.id, spec.id),
                            );
                        }
                    }
                }
            }
            None => {
                let name = media.as_ref().map(|m| m.name.clone()).unwrap_or_default();
                let r = ui.label(RichText::new(name).font(theme::font(13.0)));
                if let Some(m) = &media {
                    r.on_hover_text(m.path.display().to_string());
                }
            }
        }
        if !inside {
            muted(ui, t("inspector.outside"), 12.0);
        }

        // Eigenschaften
        let w = proj_width;
        let mut rows = vec![];
        if has_video {
            rows.extend([
                Row {
                    name: ParamName::X,
                    label: t("inspector.x"),
                    min: -w,
                    max: w,
                    unit: "px",
                    factor: 1.0,
                },
                Row {
                    name: ParamName::Y,
                    label: t("inspector.y"),
                    min: -w,
                    max: w,
                    unit: "px",
                    factor: 1.0,
                },
                Row {
                    name: ParamName::Scale,
                    label: t("inspector.scale"),
                    min: 1.0,
                    max: 400.0,
                    unit: "%",
                    factor: 100.0,
                },
                Row {
                    name: ParamName::Rotation,
                    label: t("inspector.rotation"),
                    min: -180.0,
                    max: 180.0,
                    unit: "°",
                    factor: 1.0,
                },
                Row {
                    name: ParamName::Opacity,
                    label: t("inspector.opacity"),
                    min: 0.0,
                    max: 100.0,
                    unit: "%",
                    factor: 100.0,
                },
            ]);
            if pro {
                for (n, k) in CROPS.iter().zip(["cropL", "cropR", "cropT", "cropB"]) {
                    rows.push(Row {
                        name: *n,
                        label: t(&format!("inspector.{k}")),
                        min: 0.0,
                        max: 95.0,
                        unit: "%",
                        factor: 100.0,
                    });
                }
            }
        }
        let sound = media.as_ref().is_some_and(|m| m.info.audio.is_some()) && c.generator.is_none();
        if has_video && group(ui, "image", t("inspector.groupImage"), None, true) {
            for row in rows {
                self.prop_row(ui, app, c, row, st, at, frame, pro);
            }
            if pro {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(t("inspector.blend")).font(theme::font(12.0)).color(MUTED));
                    let modes = editor_core::project::BlendMode::ALL;
                    let names: Vec<String> = modes.iter().map(|m| t(&format!("blend.{}", m.key()))).collect();
                    if let Some(i) = crate::widgets::select(ui, ("blend", &c.id), c.blend.index() as usize, &names, 150.0) {
                        app.edit(Edit::SetBlend { clip_id: c.id.clone(), blend: modes[i] });
                    }
                });
            }
            ui.horizontal(|ui| {
                let active = app.crop_clip.as_deref() == Some(&c.id);
                if Btn::new(format!("✂ {}", t("menu.crop")))
                    .font(theme::font(13.0))
                    .look(if active { Look::On } else { Look::Normal })
                    .show(ui)
                    .clicked()
                {
                    app.crop_clip = if active { None } else { Some(c.id.clone()) };
                }
                let cropped = CROPS
                    .iter()
                    .any(|n| c.props.get(*n).at(st) > 0.0 || !c.props.get(*n).keyframes.is_empty());
                if cropped
                    && Btn::new(t("menu.cropReset"))
                        .font(theme::font(13.0))
                        .show(ui)
                        .clicked()
                {
                    app.edit(Edit::Batch {
                        edits: CROPS
                            .iter()
                            .map(|n| Edit::SetParam {
                                clip_id: c.id.clone(),
                                param: *n,
                                value: 0.0,
                                at: Time(at),
                            })
                            .collect(),
                    });
                }
            });
        }

        if sound && group(ui, "sound", t("inspector.groupSound"), None, true) {
            let row = Row {
                name: ParamName::Volume,
                label: t("inspector.volume"),
                min: 0.0,
                max: 200.0,
                unit: "%",
                factor: 100.0,
            };
            self.prop_row(ui, app, c, row, st, at, frame, pro);
        }

        // Tempo, Rückwärts
        if group(ui, "speed", t("inspector.speed"), None, true) {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                ui.horizontal(|ui| {
                    ui.add_space(20.0);
                    ui.label(RichText::new(t("inspector.speed")).font(theme::font(13.0)));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if pro {
                            ui.label(RichText::new("×").font(theme::font(12.0)).color(MUTED));
                            if let Some(v) = number(ui, c.speed, 0.05, 64.0).filter(|v| *v > 0.0) {
                                app.edit(Edit::SetSpeed {
                                    clip_id: c.id.clone(),
                                    speed: (v * 100.0).round() / 100.0,
                                });
                            }
                        } else {
                            ui.label(
                                RichText::new(format!("{}×", c.speed))
                                    .font(theme::font(12.0))
                                    .color(MUTED),
                            );
                        }
                    });
                });
                let still = media
                    .as_ref()
                    .is_some_and(|m| m.info.video.as_ref().is_some_and(|v| v.still));
                if c.generator.is_none() && !c.hold && media.is_some() && !still {
                    let job = app.clip_jobs.get(&c.id).copied();
                    let text = match job {
                        Some(p) => format!("⏪ {} %", (p * 100.0).round()),
                        None => format!("⏪ {}", t("menu.reverse")),
                    };
                    let w = ui.available_width();
                    if Btn::new(text)
                        .font(theme::font(12.0))
                        .pad(0.0, 2.0)
                        .min_width(w)
                        .look(if c.reversed_from.is_some() {
                            Look::On
                        } else {
                            Look::Normal
                        })
                        .enabled(job.is_none())
                        .show(ui)
                        .clicked()
                    {
                        app.toggle_reverse(&c.id, c.reversed_from.is_some());
                    }
                }
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    let speeds = [0.5, 1.0, 1.5, 2.0, 4.0];
                    let w = (ui.available_width() - 4.0 * 4.0) / 5.0;
                    for s in speeds {
                        if Btn::new(format!("{s}×"))
                            .font(theme::font(12.0))
                            .pad(0.0, 2.0)
                            .min_width(w)
                            .look(if c.speed == s { Look::On } else { Look::Normal })
                            .show(ui)
                            .clicked()
                        {
                            app.edit(Edit::SetSpeed {
                                clip_id: c.id.clone(),
                                speed: s,
                            });
                        }
                    }
                });
                if pro && c.generator.is_none() && !c.hold && media.is_some() && !still {
                    ramp_ui(ui, app, c);
                }
            });
        }

        // Effekte
        let n = c.effects.len();
        if group(ui, "effects", t("inspector.effects"), Some(n), true) {
            if c.effects.is_empty() {
                muted(ui, t("inspector.noEffects"), 12.0);
            }
            for (i, fx) in c.effects.iter().enumerate() {
                self.effect(ui, app, c, fx, i, n, at, st, frame);
            }
        }

        // Übergang
        if !group(
            ui,
            "transition",
            t("inspector.transition"),
            Some(c.transition_in.is_some() as usize),
            true,
        ) {
            return;
        }
        match &c.transition_in {
            Some(tr) => {
                Frame::new()
                    .fill(Color32::from_rgb(0x1d, 0x18, 0x30))
                    .corner_radius(8)
                    .inner_margin(Margin::same(8))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.spacing_mut().item_spacing.y = 6.0;
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(plugin_name(app, &tr.plugin_id))
                                    .font(theme::semibold(13.0)),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if toggle(ui, "✕", false)
                                        .on_hover_text(t("inspector.remove"))
                                        .clicked()
                                    {
                                        app.edit(Edit::RemoveTransition {
                                            clip_id: c.id.clone(),
                                        });
                                    }
                                },
                            );
                        });
                        ui.horizontal(|ui| {
                            ui.add_space(20.0);
                            ui.label(
                                RichText::new(t("inspector.duration")).font(theme::font(12.0)),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.label(
                                        RichText::new("s").font(theme::font(12.0)).color(MUTED),
                                    );
                                    let secs = (tr.duration.0 as f64 / T * 10.0).round() / 10.0;
                                    if let Some(v) =
                                        number(ui, secs, 0.05, 60.0).filter(|v| *v > 0.0)
                                    {
                                        let params = tr
                                            .params
                                            .iter()
                                            .map(|(k, v)| {
                                                (k.clone(), v.iter().map(|p| p.value).collect())
                                            })
                                            .collect();
                                        app.edit(Edit::SetTransition {
                                            clip_id: c.id.clone(),
                                            plugin_id: tr.plugin_id.clone(),
                                            plugin_version: tr.plugin_version.clone(),
                                            duration: Time((v * T).round() as i64),
                                            params,
                                        });
                                    }
                                },
                            );
                        });
                        if let Some(p) = app.plugins.iter().find(|p| p.id == tr.plugin_id).cloned()
                        {
                            for spec in &p.params {
                                let defaults =
                                    p.defaults.get(&spec.id).cloned().unwrap_or(vec![0.0]);
                                let values: Vec<f64> = defaults
                                    .iter()
                                    .enumerate()
                                    .map(|(i, d)| {
                                        tr.params
                                            .get(&spec.id)
                                            .and_then(|v| v.get(i))
                                            .map_or(*d, |p| p.value)
                                    })
                                    .collect();
                                if let Some(ch) =
                                    self.param_field(ui, app, spec, &values, false, false, false)
                                {
                                    let edits = ch
                                        .values()
                                        .into_iter()
                                        .map(|(component, v)| Edit::SetTransitionParam {
                                            clip_id: c.id.clone(),
                                            name: spec.id.clone(),
                                            component,
                                            value: clamp_spec(spec, v),
                                        })
                                        .collect();
                                    self.apply(
                                        app,
                                        Edit::Batch { edits },
                                        ch.live(),
                                        &format!("{}-tr-{}", c.id, spec.id),
                                    );
                                }
                            }
                        }
                    });
            }
            None => muted(
                ui,
                if crate::library::prev_of(app, &c.id).is_some() {
                    t("inspector.transitionHint")
                } else {
                    t("inspector.transitionNone")
                },
                12.0,
            ),
        }
    }

    /// Bearbeitung anwenden; beim Ziehen als Gruppe (ein Rückgängig-Schritt).
    #[allow(clippy::too_many_arguments)]
    fn prop_row(
        &mut self,
        ui: &mut Ui,
        app: &mut MeldoriApp,
        c: &Clip,
        row: Row,
        st: Time,
        at: i64,
        frame: f64,
        pro: bool,
    ) {
        let p = c.props.get(row.name);
        let v = p.at(st) * row.factor;
        let animated = !p.keyframes.is_empty();
        let kf_here = p
            .keyframes
            .iter()
            .find(|k| ((k.time.0 - st.0) as f64).abs() <= frame / 2.0)
            .cloned();
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if pro {
                    if keyframe_button(ui, kf_here.is_some(), animated).clicked() {
                        let e = if kf_here.is_some() {
                            Edit::RemoveKeyframe {
                                clip_id: c.id.clone(),
                                param: row.name,
                                at: Time(at),
                            }
                        } else {
                            Edit::AddKeyframe {
                                clip_id: c.id.clone(),
                                param: row.name,
                                at: Time(at),
                            }
                        };
                        app.edit(e);
                    }
                    if Btn::small("📈").show(ui).on_hover_text(t("curve.open")).clicked() {
                        app.curve = Some((c.id.clone(), row.name));
                    }
                } else {
                    ui.add_space(20.0);
                }
                ui.label(RichText::new(&row.label).font(theme::font(13.0)));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if pro {
                        ui.label(RichText::new(row.unit).font(theme::font(12.0)).color(MUTED));
                        if let Some(nv) = number(ui, (v * 10.0).round() / 10.0, 1.0, 64.0) {
                            app.edit(Edit::SetParam {
                                clip_id: c.id.clone(),
                                param: row.name,
                                value: nv / row.factor,
                                at: Time(at),
                            });
                        }
                    } else {
                        ui.label(
                            RichText::new(format!("{} {}", v.round(), row.unit))
                                .font(theme::font(12.0))
                                .color(MUTED),
                        );
                        if animated {
                            anim_badge(ui);
                        }
                    }
                });
            });
            let width = ui.available_width();
            let (resp, nv) = slider(ui, v, row.min, row.max, width);
            if resp.drag_started() || resp.clicked() {
                self.group += 1;
            }
            if let Some(nv) = nv {
                let e = Edit::SetParam {
                    clip_id: c.id.clone(),
                    param: row.name,
                    value: nv.round() / row.factor,
                    at: Time(at),
                };
                self.apply(app, e, true, &format!("{}-{:?}", c.id, row.name));
            }
            if pro && let Some(k) = &kf_here {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(t("inspector.easing"))
                            .font(theme::font(12.0))
                            .color(MUTED),
                    );
                    let opts: Vec<String> = EASINGS
                        .iter()
                        .map(|e| t(&format!("easing.{}", easing_label(*e))))
                        .collect();
                    let cur = EASINGS.iter().position(|e| *e == k.easing).unwrap_or(0);
                    if let Some(i) = select(ui, ("ease", &c.id, row.name as u8), cur, &opts, 110.0)
                    {
                        app.edit(Edit::SetKeyframeEasing {
                            clip_id: c.id.clone(),
                            param: row.name,
                            at: Time(at),
                            easing: EASINGS[i],
                        });
                    }
                });
            }
        });
    }

    fn apply(&self, app: &mut MeldoriApp, e: Edit, live: bool, key: &str) {
        if live {
            app.edit_grouped(e, Some(format!("{key}-{}", self.group)));
        } else {
            app.edit(e);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn effect(
        &mut self,
        ui: &mut Ui,
        app: &mut MeldoriApp,
        c: &Clip,
        fx: &EffectInstance,
        i: usize,
        n: usize,
        at: i64,
        st: Time,
        frame: f64,
    ) {
        let plugin = app.plugins.iter().find(|p| p.id == fx.plugin_id).cloned();
        let alpha = if fx.enabled { 1.0 } else { 0.55 };
        Frame::new()
            .fill(Color32::from_rgb(0x1d, 0x18, 0x30).gamma_multiply(alpha))
            .corner_radius(8)
            .inner_margin(Margin::same(8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 6.0;
                let open_id = egui::Id::unique(("fx-open", &fx.id));
                let mut open = ui.data(|d| d.get_temp::<bool>(open_id)).unwrap_or(true);
                let header = ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    if ui
                        .add(
                            egui::Label::new(
                                RichText::new(if open { "▾" } else { "▸" })
                                    .font(theme::font(12.0))
                                    .color(MUTED),
                            )
                            .sense(egui::Sense::click()),
                        )
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        open = !open;
                        ui.data_mut(|d| d.insert_temp(open_id, open));
                    }
                    let mut on = fx.enabled;
                    if ui
                        .checkbox(&mut on, "")
                        .on_hover_text(t("inspector.enabled"))
                        .changed()
                    {
                        app.edit(Edit::SetEffectEnabled {
                            clip_id: c.id.clone(),
                            effect_id: fx.id.clone(),
                            enabled: on,
                        });
                    }
                    let audio = plugin
                        .as_ref()
                        .is_some_and(|p| p.kind == PluginKind::AudioEffect);
                    ui.label(
                        RichText::new(format!(
                            "{}{}",
                            if audio { "♪ " } else { "" },
                            plugin_name(app, &fx.plugin_id)
                        ))
                        .font(theme::semibold(13.0))
                        .color(TEXT.gamma_multiply(alpha)),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if toggle(ui, "✕", false)
                            .on_hover_text(t("inspector.remove"))
                            .clicked()
                        {
                            app.edit(Edit::RemoveEffect {
                                clip_id: c.id.clone(),
                                effect_id: fx.id.clone(),
                            });
                        }
                        if Btn::new("↓")
                            .font(theme::font(12.0))
                            .pad(6.0, 1.0)
                            .enabled(i + 1 < n)
                            .show(ui)
                            .clicked()
                        {
                            app.edit(Edit::MoveEffect {
                                clip_id: c.id.clone(),
                                effect_id: fx.id.clone(),
                                index: i + 1,
                            });
                        }
                        if Btn::new("↑")
                            .font(theme::font(12.0))
                            .pad(6.0, 1.0)
                            .enabled(i > 0)
                            .show(ui)
                            .clicked()
                        {
                            app.edit(Edit::MoveEffect {
                                clip_id: c.id.clone(),
                                effect_id: fx.id.clone(),
                                index: i - 1,
                            });
                        }
                    });
                });
                let hr = header.response.interact(egui::Sense::click());
                if hr.secondary_clicked()
                    && let Some(pos) = hr.interact_pointer_pos()
                {
                    let items = fx_menu(c, fx, i, n, plugin.as_ref(), at);
                    app.menu = Menu::new(ui.ctx(), pos, items);
                }
                if hr.double_clicked() {
                    ui.data_mut(|d| d.insert_temp(open_id, !open));
                }
                if !open {
                    return;
                }
                let Some(p) = plugin else {
                    ui.label(
                        RichText::new(t("inspector.pluginMissing"))
                            .font(theme::font(12.0))
                            .color(theme::BAD),
                    );
                    if app.catalog_has(&fx.plugin_id)
                        && Btn::new(t("catalog.installMissing"))
                            .font(theme::font(12.0))
                            .show(ui)
                            .clicked()
                    {
                        app.install_from_catalog(&fx.plugin_id);
                    }
                    return;
                };
                for spec in &p.params {
                    let defaults = p.defaults.get(&spec.id).cloned().unwrap_or(vec![0.0]);
                    let stored = fx.params.get(&spec.id);
                    let values: Vec<f64> = defaults
                        .iter()
                        .enumerate()
                        .map(|(i, d)| stored.and_then(|v| v.get(i)).map_or(*d, |p| p.at(st)))
                        .collect();
                    let animated =
                        stored.is_some_and(|v| v.iter().any(|p| !p.keyframes.is_empty()));
                    let here = stored.is_some_and(|v| {
                        v.iter().any(|p| {
                            p.keyframes
                                .iter()
                                .any(|k| ((k.time.0 - st.0) as f64).abs() <= frame / 2.0)
                        })
                    });
                    let can_key = app.settings.pro_mode
                        && spec.animatable
                        && !matches!(spec.kind, ParamKind::Bool { .. } | ParamKind::Enum { .. });
                    match self.param_field(ui, app, spec, &values, can_key, here, animated) {
                        Some(Change::Keyframe) => {
                            // Keyframe umschalten; ohne gespeicherte Werte zuerst die Standardwerte festschreiben
                            let mut edits = vec![];
                            if stored.is_none() {
                                edits.extend(defaults.iter().enumerate().map(|(i, v)| {
                                    Edit::SetEffectParam {
                                        clip_id: c.id.clone(),
                                        effect_id: fx.id.clone(),
                                        name: spec.id.clone(),
                                        component: i,
                                        value: *v,
                                        at: Time(at),
                                    }
                                }));
                            }
                            edits.push(if here {
                                Edit::RemoveEffectKeyframe {
                                    clip_id: c.id.clone(),
                                    effect_id: fx.id.clone(),
                                    name: spec.id.clone(),
                                    at: Time(at),
                                }
                            } else {
                                Edit::AddEffectKeyframe {
                                    clip_id: c.id.clone(),
                                    effect_id: fx.id.clone(),
                                    name: spec.id.clone(),
                                    at: Time(at),
                                }
                            });
                            app.edit(Edit::Batch { edits });
                        }
                        Some(ch) => {
                            let edits = ch
                                .values()
                                .into_iter()
                                .map(|(component, v)| Edit::SetEffectParam {
                                    clip_id: c.id.clone(),
                                    effect_id: fx.id.clone(),
                                    name: spec.id.clone(),
                                    component,
                                    value: clamp_spec(spec, v),
                                    at: Time(at),
                                })
                                .collect();
                            self.apply(
                                app,
                                Edit::Batch { edits },
                                ch.live(),
                                &format!("{}-{}-{}", c.id, fx.id, spec.id),
                            );
                        }
                        None => {}
                    }
                }
            });
    }

    /// Regler für einen Plugin-Parameter (wie ParamField.svelte).
    #[allow(clippy::too_many_arguments)]
    fn param_field(
        &mut self,
        ui: &mut Ui,
        app: &MeldoriApp,
        spec: &ParamSpec,
        values: &[f64],
        can_key: bool,
        here: bool,
        animated: bool,
    ) -> Option<Change> {
        let pro = app.settings.pro_mode;
        let v0 = values.first().copied().unwrap_or(0.0);
        let mut out = None;
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 3.0;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if can_key {
                    if keyframe_button(ui, here, animated).clicked() {
                        out = Some(Change::Keyframe);
                    }
                } else {
                    ui.add_space(20.0);
                }
                ui.label(RichText::new(label(&spec.label)).font(theme::font(12.0)));
                ui.with_layout(
                    egui::Layout::right_to_left(egui::Align::Center),
                    |ui| match &spec.kind {
                        ParamKind::Float { step, max, min, .. } if pro => {
                            if let Some(v) = number(
                                ui,
                                (v0 * 100.0).round() / 100.0,
                                step.unwrap_or((max - min) / 200.0),
                                60.0,
                            ) {
                                out = Some(Change::Value(0, v, false));
                            }
                        }
                        ParamKind::Int { .. } | ParamKind::Angle { .. } if pro => {
                            if let Some(v) = number(ui, v0.round(), 1.0, 60.0) {
                                out = Some(Change::Value(0, v, false));
                            }
                        }
                        ParamKind::Bool { .. } => {
                            let mut b = v0 >= 0.5;
                            if ui.checkbox(&mut b, "").changed() {
                                out = Some(Change::Value(0, if b { 1.0 } else { 0.0 }, false));
                            }
                        }
                        ParamKind::Color { .. } => {
                            let rgb = [
                                values.first().copied().unwrap_or(0.0),
                                values.get(1).copied().unwrap_or(0.0),
                                values.get(2).copied().unwrap_or(0.0),
                            ];
                            if let Some(c) = color(ui, rgb) {
                                out = Some(Change::Color(c));
                            }
                        }
                        _ => {
                            if !pro && animated {
                                anim_badge(ui);
                            }
                        }
                    },
                );
            });
            let width = ui.available_width();
            match &spec.kind {
                ParamKind::Float { min, max, step, .. } => {
                    let (resp, v) = slider(ui, v0, *min, *max, width);
                    if resp.drag_started() || resp.clicked() {
                        self.group += 1;
                    }
                    if let Some(v) = v {
                        let st = step.unwrap_or((max - min) / 200.0).max(1e-6);
                        out = Some(Change::Value(0, (v / st).round() * st, true));
                    }
                }
                ParamKind::Int { min, max, .. } => {
                    let (resp, v) = slider(ui, v0, *min as f64, *max as f64, width);
                    if resp.drag_started() || resp.clicked() {
                        self.group += 1;
                    }
                    if let Some(v) = v {
                        out = Some(Change::Value(0, v.round(), true));
                    }
                }
                ParamKind::Angle { .. } => {
                    let (resp, v) = slider(ui, v0, -180.0, 180.0, width);
                    if resp.drag_started() || resp.clicked() {
                        self.group += 1;
                    }
                    if let Some(v) = v {
                        out = Some(Change::Value(0, v.round(), true));
                    }
                }
                ParamKind::Enum { options, .. } => {
                    let opts: Vec<String> = options.iter().map(|o| label(&o.label)).collect();
                    if let Some(i) = select(
                        ui,
                        ("enum", &spec.id),
                        v0.round() as usize,
                        &opts,
                        width - 8.0,
                    ) {
                        out = Some(Change::Value(0, i as f64, false));
                    }
                }
                ParamKind::Point { .. } => {
                    ui.horizontal(|ui| {
                        for (i, axis) in ["X", "Y"].iter().enumerate() {
                            ui.label(RichText::new(*axis).font(theme::font(12.0)).color(MUTED));
                            let pct = (values.get(i).copied().unwrap_or(0.0) * 100.0).round();
                            if let Some(v) = number(ui, pct, 1.0, 56.0) {
                                out = Some(Change::Value(i, v / 100.0, false));
                            }
                            ui.label(RichText::new("%").font(theme::font(12.0)).color(MUTED));
                        }
                    });
                }
                _ => {}
            }
        });
        out
    }

    fn text_editor(&mut self, ui: &mut Ui, app: &mut MeldoriApp, c: &Clip, spec: &TextSpec) {
        let update = |app: &mut MeldoriApp, s: TextSpec, live: bool, group: u64| {
            let e = Edit::SetText {
                clip_id: c.id.clone(),
                text: s,
            };
            if live {
                app.edit_grouped(e, Some(format!("{}-text-{group}", c.id)));
            } else {
                app.edit(e);
            }
        };
        ui.spacing_mut().item_spacing.y = 8.0;
        // Textfeld: eigener Puffer, solange es den Fokus hat
        if self.text_buf.0 != c.id {
            self.text_buf = (c.id.clone(), spec.text.clone());
        }
        let id = egui::Id::unique(("text", &c.id));
        let focused = ui.memory(|m| m.has_focus(id));
        if !focused && self.text_buf.1 != spec.text {
            self.text_buf.1 = spec.text.clone();
        }
        let resp = ui.add(
            egui::TextEdit::multiline(&mut self.text_buf.1)
                .id(id)
                .desired_rows(3)
                .desired_width(f32::INFINITY)
                .font(theme::font(14.0)),
        );
        if resp.gained_focus() {
            self.group += 1;
        }
        if resp.changed() {
            update(
                app,
                TextSpec {
                    text: self.text_buf.1.clone(),
                    ..spec.clone()
                },
                true,
                self.group,
            );
        }
        // Schrift, Größe
        ui.horizontal(|ui| {
            let fonts = app.fonts();
            let w = ui.available_width() - 70.0;
            let cur = fonts.iter().position(|f| *f == spec.font);
            let mut opts = fonts.clone();
            if cur.is_none() {
                opts.insert(0, spec.font.clone());
            }
            if let Some(i) = select(ui, ("font", &c.id), cur.unwrap_or(0), &opts, w) {
                update(
                    app,
                    TextSpec {
                        font: opts[i].clone(),
                        ..spec.clone()
                    },
                    false,
                    0,
                );
            }
            if let Some(v) = number(ui, spec.size, 1.0, 60.0).filter(|v| *v >= 4.0) {
                update(
                    app,
                    TextSpec {
                        size: v.min(1000.0),
                        ..spec.clone()
                    },
                    false,
                    0,
                );
            }
        });
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            if toggle(ui, "F", spec.bold)
                .on_hover_text(t("text.bold"))
                .clicked()
            {
                update(
                    app,
                    TextSpec {
                        bold: !spec.bold,
                        ..spec.clone()
                    },
                    false,
                    0,
                );
            }
            if toggle(ui, "K", spec.italic)
                .on_hover_text(t("text.italic"))
                .clicked()
            {
                update(
                    app,
                    TextSpec {
                        italic: !spec.italic,
                        ..spec.clone()
                    },
                    false,
                    0,
                );
            }
            for (a, icon) in [
                (TextAlign::Left, "⯇"),
                (TextAlign::Center, "≡"),
                (TextAlign::Right, "⯈"),
            ] {
                if toggle(ui, icon, spec.align == a).clicked() {
                    update(
                        app,
                        TextSpec {
                            align: a,
                            ..spec.clone()
                        },
                        false,
                        0,
                    );
                }
            }
            if let Some(cl) = color(ui, [spec.color[0], spec.color[1], spec.color[2]]) {
                update(
                    app,
                    TextSpec {
                        color: [cl[0], cl[1], cl[2], spec.color[3]],
                        ..spec.clone()
                    },
                    false,
                    0,
                );
            }
        });
        // Umriss, Kasten
        for (key, is_box) in [("text.outline", false), ("text.box", true)] {
            ui.horizontal(|ui| {
                ui.label(RichText::new(t(key)).font(theme::font(12.0)).color(MUTED));
                let c0 = if is_box {
                    spec.box_color
                } else {
                    spec.outline_color
                };
                if let Some(cl) = color(ui, [c0[0], c0[1], c0[2]]) {
                    let s = if is_box {
                        TextSpec {
                            box_color: [
                                cl[0],
                                cl[1],
                                cl[2],
                                if spec.box_color[3] > 0.0 {
                                    spec.box_color[3]
                                } else {
                                    0.6
                                },
                            ],
                            ..spec.clone()
                        }
                    } else {
                        TextSpec {
                            outline_color: [cl[0], cl[1], cl[2], 1.0],
                            ..spec.clone()
                        }
                    };
                    update(app, s, false, 0);
                }
                let w = ui.available_width();
                let (v, max) = if is_box {
                    (spec.box_color[3], 1.0)
                } else {
                    (spec.outline_width, 20.0)
                };
                let (resp, nv) = slider(ui, v, 0.0, max, w);
                if resp.drag_started() || resp.clicked() {
                    self.group += 1;
                }
                if let Some(nv) = nv {
                    let s = if is_box {
                        let b = spec.box_color;
                        TextSpec {
                            box_color: [b[0], b[1], b[2], (nv * 20.0).round() / 20.0],
                            ..spec.clone()
                        }
                    } else {
                        TextSpec {
                            outline_width: (nv * 2.0).round() / 2.0,
                            ..spec.clone()
                        }
                    };
                    update(app, s, true, self.group);
                }
            });
        }
        // Animationen
        let opts: Vec<String> = ANIMS
            .iter()
            .map(|a| t(&format!("text.anim.{}", anim_key(*a))))
            .collect();
        for (key, out) in [("text.animIn", false), ("text.animOut", true)] {
            ui.horizontal(|ui| {
                ui.label(RichText::new(t(key)).font(theme::font(12.0)).color(MUTED));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let cur = if out {
                        spec.animation_out
                    } else {
                        spec.animation_in
                    };
                    let i = ANIMS.iter().position(|a| *a == cur).unwrap_or(0);
                    if let Some(n) = select(ui, (key, &c.id), i, &opts, 130.0) {
                        let s = if out {
                            TextSpec {
                                animation_out: ANIMS[n],
                                ..spec.clone()
                            }
                        } else {
                            TextSpec {
                                animation_in: ANIMS[n],
                                ..spec.clone()
                            }
                        };
                        update(app, s, false, 0);
                    }
                });
            });
        }
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(t("text.animDuration"))
                    .font(theme::font(12.0))
                    .color(MUTED),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(RichText::new("s").font(theme::font(12.0)).color(MUTED));
                let secs = (spec.animation_duration.0 as f64 / T * 10.0).round() / 10.0;
                if let Some(v) = number(ui, secs, 0.05, 60.0).filter(|v| *v >= 0.1) {
                    update(
                        app,
                        TextSpec {
                            animation_duration: Time((v * T).round() as i64),
                            ..spec.clone()
                        },
                        false,
                        0,
                    );
                }
            });
        });
    }
}

fn fx_menu(
    c: &Clip,
    fx: &EffectInstance,
    i: usize,
    n: usize,
    plugin: Option<&editor_host::plugins::PluginInfo>,
    at: i64,
) -> Vec<Item> {
    let (cid, fid) = (c.id.clone(), fx.id.clone());
    let enabled = fx.enabled;
    let mut items = vec![
        Some({
            let (cid, fid) = (cid.clone(), fid.clone());
            Item::act(
                if enabled {
                    t("menu.disable")
                } else {
                    t("menu.enable")
                },
                move |a| {
                    _ = a.edit(Edit::SetEffectEnabled {
                        clip_id: cid,
                        effect_id: fid,
                        enabled: !enabled,
                    })
                },
            )
            .checked(enabled)
        }),
        Some({
            let (cid, fid) = (cid.clone(), fid.clone());
            Item::act(t("menu.moveUp"), move |a| {
                _ = a.edit(Edit::MoveEffect {
                    clip_id: cid,
                    effect_id: fid,
                    index: i.saturating_sub(1),
                })
            })
            .icon("↑")
            .disabled(i == 0)
        }),
        Some({
            let (cid, fid) = (cid.clone(), fid.clone());
            Item::act(t("menu.moveDown"), move |a| {
                _ = a.edit(Edit::MoveEffect {
                    clip_id: cid,
                    effect_id: fid,
                    index: i + 1,
                })
            })
            .icon("↓")
            .disabled(i + 1 >= n)
        }),
    ];
    if let Some(p) = plugin {
        let edits: Vec<Edit> = p
            .params
            .iter()
            .flat_map(|spec| {
                p.defaults
                    .get(&spec.id)
                    .cloned()
                    .unwrap_or_default()
                    .into_iter()
                    .enumerate()
                    .map(|(component, value)| Edit::SetEffectParam {
                        clip_id: cid.clone(),
                        effect_id: fid.clone(),
                        name: spec.id.clone(),
                        component,
                        value,
                        at: Time(at),
                    })
                    .collect::<Vec<_>>()
            })
            .collect();
        items.push(Some(
            Item::act(t("menu.resetEffect"), move |a| {
                _ = a.edit(Edit::Batch { edits })
            })
            .icon("↺"),
        ));
    }
    items.push(Some(Item::Sep));
    items.push(Some(
        Item::act(t("inspector.remove"), move |a| {
            _ = a.edit(Edit::RemoveEffect {
                clip_id: cid,
                effect_id: fid,
            })
        })
        .icon("🗑")
        .danger(),
    ));
    crate::menu::clean(items)
}

/// Geschwindigkeitsrampe (Profi): Vorlagen und Stützpunkte mit Tempo.
fn ramp_ui(ui: &mut Ui, app: &mut MeldoriApp, c: &Clip) {
    use editor_core::project::RampPoint;
    let rp = |src: f64, speed: f64| RampPoint { src, speed };
    ui.add_space(4.0);
    ui.label(RichText::new(t("ramp.title")).font(theme::font(13.0)));
    let (a, b) = (c.source_in.as_seconds_f64(), c.source_out.as_seconds_f64());
    let len = b - a;
    let presets: [(String, Vec<RampPoint>); 4] = [
        (t("ramp.speedUp"), vec![rp(a, 0.5), rp(b, 2.0)]),
        (t("ramp.slowDown"), vec![rp(a, 2.0), rp(b, 0.5)]),
        (t("ramp.slowMo"), vec![rp(a + 0.3 * len, 1.0), rp(a + 0.4 * len, 0.3), rp(a + 0.6 * len, 0.3), rp(a + 0.7 * len, 1.0)]),
        (t("ramp.off"), vec![]),
    ];
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
        for (label, pts) in presets {
            let off = pts.is_empty();
            if off && c.ramp.is_empty() {
                continue;
            }
            if Btn::new(label).font(theme::font(12.0)).pad(6.0, 2.0).show(ui).clicked() {
                app.edit(Edit::SetRamp { clip_id: c.id.clone(), points: pts });
            }
        }
    });
    let mut change: Option<Vec<RampPoint>> = None;
    for (i, p) in c.ramp.iter().enumerate() {
        ui.horizontal(|ui| {
            ui.add_space(20.0);
            let tl = c.timeline_time(editor_core::time::Time::from_seconds_f64(p.src)).as_seconds_f64();
            ui.label(RichText::new(crate::widgets::format_time(tl)).font(theme::mono(11.0)).color(MUTED));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if Btn::small("✕").show(ui).on_hover_text(t("ramp.remove")).clicked() {
                    let mut v = c.ramp.clone();
                    v.remove(i);
                    change = Some(v);
                }
                ui.label(RichText::new("×").font(theme::font(12.0)).color(MUTED));
                if let Some(v) = number(ui, p.speed, 0.05, 56.0) {
                    let mut pts = c.ramp.clone();
                    pts[i].speed = ((v * 100.0).round() / 100.0).clamp(editor_core::project::MIN_SPEED, editor_core::project::MAX_SPEED);
                    change = Some(pts);
                }
            });
        });
    }
    let here = editor_core::time::Time::from_seconds_f64(app.playhead);
    let inside = here >= c.start && here < c.end();
    if Btn::new(format!("+ {}", t("ramp.addPoint"))).font(theme::font(12.0)).pad(6.0, 2.0).enabled(inside).show(ui).on_hover_text(t("ramp.addHint")).clicked() {
        let src = c.source_time(here).as_seconds_f64();
        let mut pts = c.ramp.clone();
        if pts.is_empty() {
            pts.push(rp(a, c.speed));
        }
        pts.push(rp(src, c.speed_at_source(src)));
        change = Some(pts);
    }
    if let Some(points) = change {
        app.edit(Edit::SetRamp { clip_id: c.id.clone(), points });
    }
}
