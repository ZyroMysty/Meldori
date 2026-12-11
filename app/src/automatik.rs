//! Automatik (wie automatik.svelte.ts): Format anpassen, Lautstärke angleichen, Musik bei Sprache
//! leiser. Alles erzeugt normale, bearbeitbare Clips/Keyframes und ist ein Rückgängig-Schritt.
//! Messen (Lautheit, Tonwellen) läuft im Hintergrund.

use crate::app::{DialogDone, MeldoriApp};
use crate::dialogs::{field, frame, muted, primary};
use crate::i18n::t;
use crate::preview::fill_scale;
use crate::theme;
use crate::widgets::{Btn, select, slider};
use editor_core::anim::{Easing, Keyframe, Param};
use editor_core::project::{Clip, Edit, ParamName, PasteItem, Project, TrackKind};
use editor_core::time::{TICKS_PER_SECOND, Time};
use egui::RichText;

const T: f64 = TICKS_PER_SECOND as f64;

#[derive(Clone, Copy)]
pub struct DuckOptions {
    /// wie viel leiser (dB)
    pub amount: f64,
    /// Schwelle 0–255 im Wellenform-Maßstab – kleiner = empfindlicher
    pub threshold: u8,
    pub attack: f64,
    pub release: f64,
}
pub const DUCK_DEFAULTS: DuckOptions = DuckOptions {
    amount: 12.0,
    threshold: 60,
    attack: 0.25,
    release: 0.6,
};

#[derive(Default)]
pub struct AutoUi {
    pub adapt: bool,
    pub duck_ids: Option<Vec<String>>,
    duck: Option<DuckOptions>,
    pub busy: bool,
}

pub fn has_audio(p: &Project, c: &Clip) -> bool {
    c.generator.is_none() && !c.hold && p.media(&c.media_id).is_some_and(|m| m.info.audio.is_some())
}

pub fn has_video(p: &Project, c: &Clip) -> bool {
    c.generator.is_none() && p.media(&c.media_id).is_some_and(|m| m.info.video.is_some())
}

/// Videoclips (Medien mit Bild), wahlweise nur die angegebenen; mit Spur-ID.
fn visual_clips(p: &Project, ids: Option<&[String]>) -> Vec<(String, Clip)> {
    p.timeline
        .tracks
        .iter()
        .filter(|t| t.kind == TrackKind::Video)
        .flat_map(|t| t.clips.iter().map(move |c| (t.id.clone(), c.clone())))
        .filter(|(_, c)| has_video(p, c) && ids.is_none_or(|ids| ids.contains(&c.id)))
        .collect()
}

fn set_const(id: &str, param: ParamName, value: f64) -> Edit {
    Edit::SetKeyframes {
        clip_id: id.into(),
        param,
        value,
        keyframes: vec![],
    }
}

/// „Füllen“: Bild vergrößern und mittig beschneiden, bis die Leinwand bedeckt ist.
pub fn fill_frame(app: &mut MeldoriApp, ids: Option<Vec<String>>) {
    let edits: Vec<Edit> = visual_clips(&app.view.project, ids.as_deref())
        .iter()
        .map(|(_, c)| Edit::Batch {
            edits: vec![
                set_const(&c.id, ParamName::X, 0.0),
                set_const(&c.id, ParamName::Y, 0.0),
                set_const(&c.id, ParamName::Scale, fill_scale(app, c)),
            ],
        })
        .collect();
    if !edits.is_empty() {
        app.edit(Edit::Batch { edits });
    }
}

/// „Einpassen mit unscharfem Hintergrund“: Bild ganz sichtbar, dahinter dieselbe Aufnahme groß und weich.
pub fn blur_background(app: &mut MeldoriApp, ids: Option<Vec<String>>) {
    let clips = visual_clips(&app.view.project, ids.as_deref());
    if clips.is_empty() {
        return;
    }
    let Some(blur) = app
        .plugins
        .iter()
        .find(|p| p.id == "meldori.gaussian-blur")
        .cloned()
    else {
        app.toast(t("auto.noBlur"));
        return;
    };
    // Vordergrund: Kopien auf neuen Spuren darüber, eingepasst
    let items: Vec<PasteItem> = clips
        .iter()
        .map(|(tid, c)| {
            let mut copy = c.clone();
            copy.props.x = Param::constant(0.0);
            copy.props.y = Param::constant(0.0);
            copy.props.scale = Param::constant(1.0);
            PasteItem {
                track_id: tid.clone(),
                clip: copy,
            }
        })
        .collect();
    let start = clips
        .iter()
        .map(|(_, c)| c.start)
        .min()
        .unwrap_or(Time::ZERO);
    let mut edits = vec![];
    // Hintergrund: Originale füllen die Leinwand, weichgezeichnet und stumm
    for (_, c) in &clips {
        let mut params = blur.defaults.clone();
        params.insert("radius".into(), vec![40.0]);
        edits.extend([
            set_const(&c.id, ParamName::X, 0.0),
            set_const(&c.id, ParamName::Y, 0.0),
            set_const(&c.id, ParamName::Scale, fill_scale(app, c) * 1.05),
            set_const(&c.id, ParamName::Volume, 0.0),
            Edit::AddEffect {
                clip_id: c.id.clone(),
                plugin_id: blur.id.clone(),
                plugin_version: blur.version.clone(),
                params,
                index: None,
            },
        ]);
    }
    // Kopien zuletzt einfügen: so heißt der Rückgängig-Schritt „Automatik“
    edits.push(Edit::PasteClips {
        items,
        start,
        target_track: None,
    });
    app.edit(Edit::Batch { edits });
}

/// Clips gleich laut machen (auf den mittleren Wert); ein einzelner Clip auf −16 LUFS.
pub fn match_loudness(app: &mut MeldoriApp, ids: Vec<String>) {
    let project = app.view.project.clone();
    app.run_background(move |host| {
        let measured: Vec<(String, f64)> = editor_host::audiotools::clips_loudness(&host, ids)
            .into_iter()
            .filter_map(|m| m.lufs.map(|l| (m.clip_id, l)))
            .collect();
        if measured.is_empty() {
            return DialogDone::Toast(t("auto.noSound"));
        }
        let mut sorted: Vec<f64> = measured.iter().map(|m| m.1).collect();
        sorted.sort_by(f64::total_cmp);
        let target = if measured.len() == 1 {
            -16.0
        } else {
            sorted[sorted.len() / 2]
        };
        let mut edits = vec![];
        for (id, lufs) in &measured {
            let Some(c) = project.timeline.clip(id) else {
                continue;
            };
            let want = 10f64.powf((target - lufs) / 20.0).clamp(0.0, 2.0);
            let vol = &c.props.volume;
            let factor = want / if vol.value == 0.0 { 1.0 } else { vol.value }.max(1e-6);
            let keyframes = vol
                .keyframes
                .iter()
                .map(|k| Keyframe {
                    value: (k.value * factor).min(2.0),
                    ..k.clone()
                })
                .collect();
            edits.push(Edit::SetKeyframes {
                clip_id: id.clone(),
                param: ParamName::Volume,
                value: want,
                keyframes,
            });
        }
        let n = edits.len();
        DialogDone::Edit(
            Box::new(Edit::Batch { edits }),
            Some(t("auto.matched").replace("{n}", &n.to_string())),
        )
    });
}

/// Pausen aus Sprach-Clips herausschneiden (Rechtsklick → Automatik → Stille entfernen).
pub fn remove_silence(app: &mut MeldoriApp, ids: Vec<String>) {
    app.run_background(move |host| match editor_host::audiotools::silence_edit(&host, &ids, Default::default()) {
        (Some(e), secs) => DialogDone::Edit(Box::new(e), Some(t("auto.silenceRemoved").replace("{s}", &format!("{secs:.1}")))),
        (None, _) => DialogDone::Toast(t("auto.noSilence")),
    });
}

/// Videoclips an Szenenwechseln teilen.
pub fn split_scenes(app: &mut MeldoriApp, ids: Vec<String>) {
    app.run_background(move |host| match editor_host::analysis::scene_split_edit(&host.editor.project(), &ids, 0.5) {
        Ok((Some(e), n)) => DialogDone::Edit(Box::new(e), Some(t("auto.scenesSplit").replace("{n}", &n.to_string()))),
        Ok((None, _)) => DialogDone::Toast(t("auto.noScenes")),
        Err(e) => DialogDone::Toast(e),
    });
}

/// Wackelnde Aufnahmen beruhigen (Effekt „Stabilisieren“ mit Keyframes).
pub fn stabilize(app: &mut MeldoriApp, ids: Vec<String>) {
    app.toast_ok(t("auto.stabilizing"));
    app.run_background(move |host| {
        let mut edits = vec![];
        for id in &ids {
            match editor_host::analysis::stabilize(&host, id, 0.5) {
                Ok(e) => edits.push(e),
                Err(e) => return DialogDone::Toast(e),
            }
        }
        let n = edits.len();
        DialogDone::Edit(Box::new(Edit::Batch { edits }), Some(t("auto.stabilized").replace("{n}", &n.to_string())))
    });
}

/// Taktschläge eines Musik-Clips als Marker (zum Einrasten beim Schneiden).
pub fn beat_markers(app: &mut MeldoriApp, id: String) {
    app.run_background(move |host| match editor_host::analysis::beats(&host.editor.project(), &id) {
        Ok(b) => {
            let msg = t("auto.beatsSet").replace("{bpm}", &format!("{:.0}", b.bpm)).replace("{n}", &b.times.len().to_string());
            DialogDone::Edit(Box::new(Edit::SetBeatMarkers { times: b.times }), Some(msg))
        }
        Err(e) => DialogDone::Toast(e),
    });
}

/// Clips am Ton ausrichten: der längste Clip bleibt liegen, die anderen werden verschoben.
pub fn sync_audio(app: &mut MeldoriApp, ids: Vec<String>) {
    let p = &app.view.project;
    let Some(reference) = ids.iter().max_by_key(|id| p.timeline.clip(id).map_or(Time::ZERO, |c| c.duration())).cloned() else { return };
    app.run_background(move |host| match editor_host::analysis::sync_edit(&host.editor.project(), &reference, &ids) {
        Ok((e, moved)) => DialogDone::Edit(Box::new(e), Some(t("auto.synced").replace("{n}", &moved.len().to_string()))),
        Err(e) => DialogDone::Toast(e),
    });
}

/// Lautstärke-Keyframes auf den Musik-Clips: leiser, wo in anderen Clips gesprochen wird.
pub fn duck_music(app: &mut MeldoriApp, music_ids: Vec<String>, o: DuckOptions) {
    let p = app.view.project.clone();
    app.run_background(move |host| {
        let all: Vec<(bool, Clip)> = p
            .timeline
            .tracks
            .iter()
            .flat_map(|t| t.clips.iter().map(move |c| (t.muted, c.clone())))
            .collect();
        let music: Vec<&Clip> = all
            .iter()
            .filter(|(_, c)| music_ids.contains(&c.id))
            .map(|x| &x.1)
            .collect();
        let voices: Vec<&Clip> = all
            .iter()
            .filter(|(muted, c)| {
                !music_ids.contains(&c.id)
                    && !muted
                    && !c.hold
                    && has_audio(&p, c)
                    && c.props.volume.value > 0.0
            })
            .map(|x| &x.1)
            .collect();
        let mut waves = std::collections::HashMap::new();
        for v in &voices {
            waves
                .entry(v.media_id.clone())
                .or_insert_with(|| editor_host::overview::media_waveform(&host, &v.media_id).ok());
        }
        const STEP: f64 = 0.05;
        let pps = crate::overview::PEAKS_PER_SECOND;
        let mut edits = vec![];
        let mut regions_total = 0;
        for mc in music {
            let (s0, s1) = (mc.start.0 as f64 / T, mc.end().0 as f64 / T);
            // Sprache je Zeitschritt
            let mut active = vec![];
            let mut tt = s0;
            while tt < s1 {
                let loud = voices.iter().any(|c| {
                    let t = (tt * T) as i64;
                    if t < c.start.0 || t >= c.end().0 {
                        return false;
                    }
                    let Some(Some(w)) = waves.get(&c.media_id) else {
                        return false;
                    };
                    let src = c.source_time(Time((tt * T) as i64)).0 as f64 / T;
                    let i = (src * pps).floor() as usize;
                    let end = (i + (STEP * pps) as usize).min(w.len());
                    w.get(i..end)
                        .is_some_and(|s| s.iter().any(|v| *v > o.threshold))
                });
                active.push(loud);
                tt += STEP;
            }
            // Bereiche: kurze Pausen (< 0,4 s) überbrücken, kurze Ausreißer (< 0,15 s) ignorieren
            let gap = (0.4 / STEP).round() as usize;
            let mut regions = vec![];
            let mut i = 0;
            while i < active.len() {
                if !active[i] {
                    i += 1;
                    continue;
                }
                let mut j = i;
                while j < active.len()
                    && (active[j] || active[j..(j + gap).min(active.len())].iter().any(|x| *x))
                {
                    j += 1;
                }
                if (j - i) as f64 * STEP >= 0.15 {
                    regions.push((s0 + i as f64 * STEP, s0 + j as f64 * STEP));
                }
                i = j + 1;
            }
            regions_total += regions.len();
            let base = mc.props.volume.value;
            let low = base * 10f64.powf(-o.amount / 20.0);
            let to_src = |sec: f64| {
                mc.source_time(Time((sec * T).round() as i64))
            };
            let mut kfs: Vec<Keyframe> = vec![];
            let mut add = |sec: f64, value: f64| {
                kfs.push(Keyframe {
                    time: to_src(sec.clamp(s0, s1)),
                    value,
                    easing: Easing::EaseInOut,
                })
            };
            for (a, b) in &regions {
                add(a - o.attack, base);
                add(*a, low);
                add(*b, low);
                add(b + o.release, base);
            }
            kfs.sort_by_key(|k| k.time);
            let mut clean: Vec<Keyframe> = vec![];
            for k in kfs {
                match clean.last_mut() {
                    Some(last) if ((k.time.0 - last.time.0) as f64) < 0.05 * T => {
                        last.value = last.value.min(k.value)
                    }
                    _ => clean.push(k),
                }
            }
            edits.push(Edit::SetKeyframes {
                clip_id: mc.id.clone(),
                param: ParamName::Volume,
                value: base,
                keyframes: clean,
            });
        }
        let msg = if regions_total > 0 {
            t("auto.ducked").replace("{n}", &regions_total.to_string())
        } else {
            t("auto.noSpeech")
        };
        if edits.is_empty() {
            DialogDone::Toast(msg)
        } else {
            DialogDone::Edit(Box::new(Edit::Batch { edits }), Some(msg))
        }
    });
}

/// Dialoge der Automatik
pub fn dialogs(ctx: &egui::Context, app: &mut MeldoriApp) {
    if app.auto_ui.adapt {
        let busy = app.auto_ui.busy;
        let mut pick = None;
        let close = frame(ctx, "adapt", &t("auto.adaptTitle"), 440.0, !busy, |ui| {
            muted(ui, t("auto.adaptHint"), 12.0);
            for (k, title, hint) in [
                (0, "auto.blur", "auto.blurHint"),
                (1, "auto.fill", "auto.fillHint"),
                (2, "auto.keep", "auto.keepHint"),
            ] {
                let w = ui.available_width();
                let (r, resp) = ui.allocate_exact_size(egui::vec2(w, 52.0), egui::Sense::click());
                let p = ui.painter();
                p.rect(
                    r,
                    egui::CornerRadius::same(10),
                    theme::BUTTON,
                    egui::Stroke::new(
                        1.0,
                        if resp.hovered() {
                            theme::ACCENT
                        } else {
                            theme::BORDER
                        },
                    ),
                    egui::StrokeKind::Inside,
                );
                p.text(
                    r.left_top() + egui::vec2(12.0, 10.0),
                    egui::Align2::LEFT_TOP,
                    t(title),
                    theme::semibold(14.0),
                    theme::TEXT,
                );
                p.text(
                    r.left_top() + egui::vec2(12.0, 30.0),
                    egui::Align2::LEFT_TOP,
                    t(hint),
                    theme::font(12.0),
                    theme::MUTED,
                );
                if resp.clicked() && !busy {
                    pick = Some(k);
                }
            }
        });
        match pick {
            Some(0) => {
                blur_background(app, None);
                app.auto_ui.adapt = false;
            }
            Some(1) => {
                fill_frame(app, None);
                app.auto_ui.adapt = false;
            }
            Some(_) => app.auto_ui.adapt = false,
            None if close => app.auto_ui.adapt = false,
            None => {}
        }
    }
    if let Some(ids) = app.auto_ui.duck_ids.clone() {
        let mut o = app.auto_ui.duck.unwrap_or(DUCK_DEFAULTS);
        let mut apply = false;
        let mut cancel = false;
        let close = frame(ctx, "duck", &t("auto.duckTitle"), 420.0, true, |ui| {
            let w = ui.available_width();
            field(
                ui,
                &format!("{}  {} dB", t("auto.duckAmount"), o.amount),
                |ui| {
                    if let (_, Some(v)) = slider(ui, o.amount, 3.0, 30.0, w) {
                        o.amount = v.round();
                    }
                },
            );
            field(ui, &t("auto.duckSens"), |ui| {
                let vals = [90u8, 60, 35];
                let opts: Vec<String> = ["auto.sensLow", "auto.sensMid", "auto.sensHigh"]
                    .iter()
                    .map(|k| t(k))
                    .collect();
                let cur = vals.iter().position(|v| *v == o.threshold).unwrap_or(1);
                if let Some(i) = select(ui, "sens", cur, &opts, w - 8.0) {
                    o.threshold = vals[i];
                }
            });
            field(
                ui,
                &format!("{}  {:.2} s", t("auto.duckAttack"), o.attack),
                |ui| {
                    if let (_, Some(v)) = slider(ui, o.attack, 0.05, 1.5, w) {
                        o.attack = (v / 0.05).round() * 0.05;
                    }
                },
            );
            field(
                ui,
                &format!("{}  {:.2} s", t("auto.duckRelease"), o.release),
                |ui| {
                    if let (_, Some(v)) = slider(ui, o.release, 0.1, 3.0, w) {
                        o.release = (v / 0.05).round() * 0.05;
                    }
                },
            );
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if primary(ui, t("auto.apply"), true).clicked() {
                        apply = true;
                    }
                    if Btn::new(t("common.cancel")).show(ui).clicked() {
                        cancel = true;
                    }
                });
            });
            let _ = RichText::new("");
        });
        app.auto_ui.duck = Some(o);
        if apply {
            duck_music(app, ids, o);
        }
        if apply || cancel || close {
            app.auto_ui.duck_ids = None;
        }
    }
}
