//! Textvorlagen, Flächen/Formen, Effekte und Übergänge: Daten und Hinzufügen
//! (wie `text.svelte.ts` und `plugins.svelte.ts`).

use crate::app::MeldoriApp;
use crate::i18n::t;
use editor_core::anim::Param;
use editor_core::project::{
    Clip, Edit, Generator, ParamName, TextAlign, TextAnimation, TextSpec, TrackKind,
};
use editor_core::time::{TICKS_PER_SECOND, Time};
use editor_host::plugins::PluginInfo;
use editor_plugin_api::{Localized, PluginKind};

const T: i64 = TICKS_PER_SECOND;

fn base() -> TextSpec {
    TextSpec {
        text: "Titel".into(),
        font: "Segoe UI".into(),
        size: 120.0,
        color: [1.0, 1.0, 1.0, 1.0],
        bold: true,
        italic: false,
        align: TextAlign::Center,
        outline_color: [0.0, 0.0, 0.0, 1.0],
        outline_width: 0.0,
        box_color: [0.0, 0.0, 0.0, 0.0],
        animation_in: TextAnimation::Fade,
        animation_out: TextAnimation::Fade,
        animation_duration: Time(T / 2),
    }
}

/// Stil für automatisch erstellte Untertitel
pub fn subtitle_style() -> TextSpec {
    TextSpec {
        text: String::new(),
        size: 54.0,
        bold: false,
        box_color: [0.0, 0.0, 0.0, 0.55],
        animation_in: TextAnimation::None,
        animation_out: TextAnimation::None,
        ..base()
    }
}

pub struct TextPreset {
    pub id: &'static str,
    pub label: String,
    pub spec: TextSpec,
    pub x: f64,
    pub y: f64,
}

pub fn presets() -> Vec<TextPreset> {
    let b = base();
    vec![
        TextPreset {
            id: "title",
            label: t("text.presetTitle"),
            spec: TextSpec {
                text: t("text.presetTitle"),
                ..b.clone()
            },
            x: 0.0,
            y: 0.0,
        },
        TextPreset {
            id: "subtitle",
            label: t("text.presetSubtitle"),
            spec: TextSpec {
                text: t("text.presetSubtitle"),
                size: 54.0,
                bold: false,
                box_color: [0.0, 0.0, 0.0, 0.55],
                ..b.clone()
            },
            x: 0.0,
            y: 400.0,
        },
        TextPreset {
            id: "lower",
            label: t("text.presetLower"),
            spec: TextSpec {
                text: "Name\nFunktion".into(),
                size: 50.0,
                align: TextAlign::Left,
                box_color: [0.67, 0.55, 1.0, 0.9],
                color: [0.1, 0.08, 0.16, 1.0],
                animation_in: TextAnimation::SlideLeft,
                animation_out: TextAnimation::SlideLeft,
                ..b.clone()
            },
            x: -520.0,
            y: 330.0,
        },
        TextPreset {
            id: "typewriter",
            label: t("text.presetTypewriter"),
            spec: TextSpec {
                text: t("text.presetTypewriter"),
                font: "Consolas".into(),
                size: 72.0,
                bold: false,
                animation_in: TextAnimation::Typewriter,
                animation_duration: Time(2 * T),
                ..b.clone()
            },
            x: 0.0,
            y: 0.0,
        },
        TextPreset {
            id: "outline",
            label: t("text.presetOutline"),
            spec: TextSpec {
                text: "WOW!".into(),
                size: 180.0,
                color: [1.0, 0.9, 0.74, 1.0],
                outline_width: 8.0,
                outline_color: [0.1, 0.08, 0.16, 1.0],
                animation_in: TextAnimation::Pop,
                ..b
            },
            x: 0.0,
            y: 0.0,
        },
    ]
}

/// Name in der Sprache der Oberfläche.
pub fn label(l: &Localized) -> String {
    let lang = if crate::i18n::english() { "en" } else { "de" };
    l.get(lang)
        .or_else(|| l.get("en"))
        .or_else(|| l.values().next())
        .cloned()
        .unwrap_or_default()
}

pub fn plugin_name(app: &MeldoriApp, id: &str) -> String {
    app.plugins
        .iter()
        .find(|p| p.id == id)
        .map(|p| label(&p.name))
        .unwrap_or_else(|| id.to_string())
}

pub fn kind_icon(k: PluginKind) -> &'static str {
    match k {
        PluginKind::Transition => "⇄",
        PluginKind::AudioEffect => "♪",
        PluginKind::Generator => "◆",
        PluginKind::Model => "💬",
        PluginKind::VideoEffect => "✦",
    }
}

/// Oberste Videospur, die bei [start, start+dur) frei ist.
fn free_track(app: &MeldoriApp, start: i64, dur: i64) -> Option<String> {
    app.view
        .project
        .timeline
        .tracks
        .iter()
        .find(|tr| {
            tr.kind == TrackKind::Video
                && tr
                    .clips
                    .iter()
                    .all(|c| c.end().0 <= start || c.start.0 >= start + dur)
        })
        .map(|t| t.id.clone())
}

/// Generator-Clip ablegen (Abspielkopf oder `start`/`track`), ein Rückgängig-Schritt.
pub fn add_generator(
    app: &mut MeldoriApp,
    generator: Generator,
    start: Option<i64>,
    track: Option<Option<String>>,
    x: f64,
    y: f64,
) {
    let start = start.unwrap_or((app.playhead * T as f64) as i64);
    let duration = 5 * T;
    let track_id = track.unwrap_or_else(|| free_track(app, start, duration));
    // IDs vergibt der Kern fortlaufend: neue Spur (falls nötig), dann der Clip
    let mut next = app.view.project.next_id;
    if track_id.is_none() {
        next += 1;
    }
    let clip_id = format!("c{}", next + 1);
    let mut edits = vec![Edit::AddGenerator {
        track_id: track_id.clone(),
        start: Time(start),
        duration: Time(duration),
        generator: generator.clone(),
    }];
    for (param, v) in [(ParamName::X, x), (ParamName::Y, y)] {
        if v != 0.0 {
            edits.push(Edit::SetParam {
                clip_id: clip_id.clone(),
                param,
                value: v,
                at: Time(start),
            });
        }
    }
    if app.host.edit(&Edit::Batch { edits }, None).is_ok() {
        app.view = app.host.project_view();
        app.selection = vec![clip_id];
    } else if track_id.is_some() {
        // Stelle doch belegt → auf eine neue Spur
        add_generator(app, generator, Some(start), Some(None), x, y);
    } else {
        app.toast(t("timeline.noTrack"));
    }
}

pub fn add_text_preset(
    app: &mut MeldoriApp,
    p: &TextPreset,
    start: Option<i64>,
    track: Option<Option<String>>,
) {
    add_generator(app, Generator::Text(p.spec.clone()), start, track, p.x, p.y);
}

pub fn add_plugin_generator(
    app: &mut MeldoriApp,
    plugin_id: &str,
    start: Option<i64>,
    track: Option<Option<String>>,
) {
    let Some(p) = app.plugins.iter().find(|p| p.id == plugin_id).cloned() else {
        return;
    };
    let params = p
        .defaults
        .iter()
        .map(|(k, v)| (k.clone(), v.iter().map(|x| Param::constant(*x)).collect()))
        .collect();
    add_generator(
        app,
        Generator::Plugin {
            plugin_id: p.id,
            plugin_version: p.version,
            params,
        },
        start,
        track,
        0.0,
        0.0,
    );
}

pub fn add_effect(app: &mut MeldoriApp, clip_id: &str, p: &PluginInfo) {
    app.edit(Edit::AddEffect {
        clip_id: clip_id.into(),
        plugin_id: p.id.clone(),
        plugin_version: p.version.clone(),
        params: p.defaults.clone(),
        index: None,
    });
}

/// Übergang vom Vorgänger; Dauer 1 s, höchstens so lang wie der kürzere Clip.
pub fn set_transition(app: &mut MeldoriApp, clip: &Clip, p: &PluginInfo, prev_duration: i64) {
    let d = T.min(prev_duration).min(clip.duration().0);
    app.edit(Edit::SetTransition {
        clip_id: clip.id.clone(),
        plugin_id: p.id.clone(),
        plugin_version: p.version.clone(),
        duration: Time(d),
        params: p.defaults.clone(),
    });
}

/// Direkter Vorgänger eines Clips auf derselben Spur (falls er anschließt).
pub fn prev_of(app: &MeldoriApp, clip_id: &str) -> Option<(Clip, Clip)> {
    for tr in &app.view.project.timeline.tracks {
        if let Some(i) = tr.clips.iter().position(|c| c.id == clip_id) {
            let c = tr.clips[i].clone();
            let prev = (i > 0)
                .then(|| tr.clips[i - 1].clone())
                .filter(|p| (p.end().0 - c.start.0).abs() <= 1)?;
            return Some((c, prev));
        }
    }
    None
}

/// Effekt auf einen Clip, Übergang an dessen Anfang (Ziel: übergebener oder ausgewählter Clip).
pub fn apply_plugin(app: &mut MeldoriApp, p: &PluginInfo, target: Option<String>) {
    if p.kind == PluginKind::Generator {
        add_plugin_generator(app, &p.id, None, None);
        return;
    }
    let Some(id) = target.or_else(|| app.selection.first().cloned()) else {
        app.toast(t("plugins.selectClip"));
        return;
    };
    let Some(clip) = app.view.project.timeline.clip(&id).cloned() else {
        return;
    };
    let m = app.view.project.media(&clip.media_id).cloned();
    match p.kind {
        PluginKind::AudioEffect => {
            if clip.generator.is_some() || m.as_ref().is_none_or(|m| m.info.audio.is_none()) {
                app.toast(t("plugins.noAudio"));
                return;
            }
            add_effect(app, &id, p);
        }
        PluginKind::VideoEffect => {
            if clip.generator.is_none() && m.as_ref().is_none_or(|m| m.info.video.is_none()) {
                app.toast(t("plugins.noVideo"));
                return;
            }
            add_effect(app, &id, p);
        }
        PluginKind::Transition => match prev_of(app, &id) {
            Some((c, prev)) => set_transition(app, &c, p, prev.duration().0),
            None => app.toast(t("inspector.transitionNone")),
        },
        _ => {}
    }
    app.selection = vec![id];
}
