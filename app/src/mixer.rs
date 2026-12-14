//! Mischpult (Profi, Seitenleiste „Audio“): Pegel, Stereo-Position, Stumm und Solo je Spur,
//! dazu Pegelanzeigen je Spur und für die Summe.

use crate::app::MeldoriApp;
use crate::i18n::t;
use crate::theme::{self, BAD, BORDER, CREAM, INPUT, MUTED, OK, TEXT};
use crate::widgets::{slider, toggle};
use editor_core::project::Edit;
use editor_core::time::Time;
use egui::{Rect, RichText, Sense, Ui, vec2};
use std::collections::HashMap;

/// Pegelbalken: −60 … +6 dBFS, grün / gelb ab −6 dB / rot über 0 dB.
fn meter(ui: &mut Ui, peak: [f32; 2], width: f32) {
    let (r, _) = ui.allocate_exact_size(vec2(width, 9.0), Sense::hover());
    let p = ui.painter();
    let pos = |v: f32| ((20.0 * v.max(1e-6).log10() + 60.0) / 66.0).clamp(0.0, 1.0);
    for (i, v) in peak.iter().enumerate() {
        let row = Rect::from_min_size(r.min + vec2(0.0, i as f32 * 5.0), vec2(r.width(), 4.0));
        p.rect_filled(row, 1.0, INPUT);
        let x = pos(*v);
        let color = if *v > 1.0 { BAD } else if *v > 0.5 { CREAM } else { OK };
        p.rect_filled(Rect::from_min_size(row.min, vec2(row.width() * x, 4.0)), 1.0, color);
        // 0-dB-Marke
        let zx = row.min.x + row.width() * pos(1.0);
        p.line_segment([egui::pos2(zx, row.min.y), egui::pos2(zx, row.max.y)], (1.0, BORDER));
    }
}

/// Spitzen mit langsamem Abfall, damit die Anzeige ruhig bleibt.
fn smoothed(ui: &Ui, app: &MeldoriApp) -> (HashMap<String, [f32; 2]>, [f32; 2]) {
    let id = egui::Id::unique("mixer-peaks");
    let now = app.playing.then(|| editor_media::timeline::meters_at(Time::from_seconds_f64(app.playhead))).flatten();
    ui.data_mut(|d| {
        let (map, master) = d.get_temp_mut_or_default::<(HashMap<String, [f32; 2]>, [f32; 2])>(id);
        let fall = |old: f32, new: f32| new.max(old * 0.88);
        for v in map.values_mut() {
            *v = [fall(v[0], 0.0), fall(v[1], 0.0)];
        }
        *master = [fall(master[0], 0.0), fall(master[1], 0.0)];
        if let Some(b) = now {
            for (tid, pk) in b.tracks {
                let v = map.entry(tid).or_default();
                *v = [v[0].max(pk[0]), v[1].max(pk[1])];
            }
            *master = [master[0].max(b.master[0]), master[1].max(b.master[1])];
        }
        (map.clone(), *master)
    })
}

/// Jedes neue Ziehen ist ein eigener Rückgängig-Schritt.
fn drag_group(ui: &Ui, resp: &egui::Response) -> u64 {
    let id = egui::Id::unique("mixer-drag");
    ui.data_mut(|d| {
        let n = d.get_temp_mut_or_default::<u64>(id);
        if resp.drag_started() || resp.clicked() {
            *n += 1;
        }
        *n
    })
}

pub fn show(ui: &mut Ui, app: &mut MeldoriApp) {
    let (peaks, master) = smoothed(ui, app);
    if app.playing {
        ui.ctx().request_repaint();
    }
    ui.label(RichText::new(t("mixer.title")).font(theme::font(13.0)).color(TEXT));
    ui.add_space(4.0);
    let tracks = app.view.project.timeline.tracks.clone();
    let w = ui.available_width();
    // Spaltenköpfe über den beiden Reglern je Spur
    {
        let (r, _) = ui.allocate_exact_size(vec2(w, 14.0), Sense::hover());
        let half = (w - 8.0) / 2.0;
        for (i, key) in ["mixer.volumeShort", "mixer.panShort"].iter().enumerate() {
            let x = r.left() + i as f32 * (half + 8.0) + half / 2.0;
            ui.painter().text(egui::pos2(x, r.center().y), egui::Align2::CENTER_CENTER, t(key), theme::font(11.0), MUTED);
        }
    }
    for (ti, tr) in tracks.iter().enumerate() {
        // nur Spuren mit Ton
        let has_audio = tr.clips.iter().any(|c| crate::automatik::has_audio(&app.view.project, c));
        if !has_audio && tr.kind == editor_core::project::TrackKind::Video {
            continue;
        }
        ui.horizontal(|ui| {
            ui.label(RichText::new(crate::timeline::track_label(&tracks, ti)).font(theme::font(12.0)).color(MUTED));
            if toggle(ui, "M", tr.muted).on_hover_text(t("mixer.mute")).clicked() {
                app.edit(Edit::SetTrackMuted { track_id: tr.id.clone(), muted: !tr.muted });
            }
            if toggle(ui, "S", tr.solo).on_hover_text(t("mixer.solo")).clicked() {
                app.edit(Edit::SetTrackMix { track_id: tr.id.clone(), volume: None, pan: None, solo: Some(!tr.solo) });
            }
            let db = 20.0 * tr.volume.max(1e-6).log10();
            let txt = if tr.volume <= 0.0 { "−∞ dB".to_string() } else { format!("{db:+.1} dB") };
            ui.label(RichText::new(txt).font(theme::mono(11.0)).color(MUTED));
        });
        meter(ui, peaks.get(&tr.id).copied().unwrap_or_default(), w);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let half = (w - 8.0) / 2.0;
            let (resp, v) = slider(ui, tr.volume, 0.0, 2.0, half);
            let resp = resp.on_hover_text(t("mixer.volume"));
            if resp.double_clicked() {
                app.edit(Edit::SetTrackMix { track_id: tr.id.clone(), volume: Some(1.0), pan: None, solo: None });
            } else if let Some(v) = v {
                app.edit_grouped(Edit::SetTrackMix { track_id: tr.id.clone(), volume: Some(v), pan: None, solo: None }, Some(format!("mix-vol-{}-{}", tr.id, drag_group(ui, &resp))));
            }
            let (resp, v) = slider(ui, tr.pan, -1.0, 1.0, half);
            let resp = resp.on_hover_text(t("mixer.pan"));
            if resp.double_clicked() {
                app.edit(Edit::SetTrackMix { track_id: tr.id.clone(), volume: None, pan: Some(0.0), solo: None });
            } else if let Some(v) = v {
                app.edit_grouped(Edit::SetTrackMix { track_id: tr.id.clone(), volume: None, pan: Some(v), solo: None }, Some(format!("mix-pan-{}-{}", tr.id, drag_group(ui, &resp))));
            }
        });
        ui.add_space(6.0);
    }
    ui.label(RichText::new(t("mixer.master")).font(theme::font(12.0)).color(MUTED));
    meter(ui, master, w);
    ui.add_space(10.0);
}
