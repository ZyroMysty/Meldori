//! Fernsteuerung (MCP): Werkzeuge mit JSON-Schema und ihre Ausführung auf einem [`Host`].
//! Dieselben Werkzeuge nutzen die laufende App (live) und der fensterlose Modus.
//! Zeiten sind in Sekunden, Größen in Projektpixeln; jede Änderung ist rückgängig machbar.

use crate::Host;
use editor_core::project::{Edit, Generator, ParamName, Project, TextAlign, TextAnimation, TextSpec, TrackKind};
use editor_core::time::Time;
use editor_export::{Container, ExportSettings, Quality, VideoCodec};
use editor_plugin_api::PluginKind;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

/// Ergebnis eines Werkzeugs
pub enum Output {
    Text(String),
    /// PNG-Bild (für das Vorschaubild)
    Png(Vec<u8>),
}

pub struct Reply {
    pub output: Output,
    /// Projekt wurde verändert (die Oberfläche zeigt es dann neu an)
    pub changed: bool,
}

fn text(v: Value, changed: bool) -> Reply {
    Reply { output: Output::Text(serde_json::to_string_pretty(&v).unwrap_or_default()), changed }
}

fn secs(t: Time) -> f64 {
    (t.as_seconds_f64() * 1000.0).round() / 1000.0
}

fn time(v: f64) -> Time {
    Time::from_seconds_f64(v.max(0.0))
}

fn tool(name: &str, description: &str, props: Value, required: &[&str]) -> Value {
    json!({ "name": name, "description": description, "inputSchema": { "type": "object", "properties": props, "required": required } })
}

/// Alle Werkzeuge (MCP `tools/list`).
pub fn tools() -> Value {
    let s = |d: &str| json!({ "type": "string", "description": d });
    let n = |d: &str| json!({ "type": "number", "description": d });
    let b = |d: &str| json!({ "type": "boolean", "description": d });
    let ids = |d: &str| json!({ "type": "array", "items": { "type": "string" }, "description": d });
    json!([
        tool("get_project", "Aktuelles Projekt lesen: Format, Medien, Spuren und Clips (Zeiten in Sekunden).", json!({}), &[]),
        tool("new_project", "Neues, leeres Projekt (ungespeicherte Änderungen gehen verloren).", json!({}), &[]),
        tool("open_project", "Projektdatei (.meld) öffnen.", json!({ "path": s("Pfad zur .meld-Datei") }), &["path"]),
        tool("save_project", "Projekt speichern (ohne Pfad unter dem bisherigen Namen).", json!({ "path": s("Ziel (.meld), optional") }), &[]),
        tool("set_format", "Projektformat setzen, z. B. 1920×1080 (16:9) oder 1080×1920 (9:16).", json!({ "width": n("Breite"), "height": n("Höhe"), "fps": n("Bilder pro Sekunde, optional") }), &["width", "height"]),
        tool("import_media", "Dateien (Video, Audio, Bilder) ins Projekt aufnehmen. Gibt die Medien-IDs zurück.", json!({ "paths": ids("Absolute Dateipfade") }), &["paths"]),
        tool("import_url", "Video von einem Link (z. B. YouTube) laden und aufnehmen. Nur eigene oder freigegebene Videos.", json!({ "url": s("Adresse des Videos") }), &["url"]),
        tool("add_clip", "Medium auf die Timeline legen. Ohne start ans Ende der passenden Spur.", json!({ "media_id": s("Medien-ID"), "start": n("Startzeit (s), optional"), "track_id": s("Spur, optional") }), &["media_id"]),
        tool("move_clip", "Clip verschieben (auch auf eine andere Spur derselben Art).", json!({ "clip_id": s("Clip"), "start": n("neue Startzeit (s)"), "track_id": s("Zielspur, optional") }), &["clip_id", "start"]),
        tool("trim_clip", "Clip kürzen: Startzeit auf der Timeline und Ausschnitt der Quelle (s). Fehlende Werte bleiben.", json!({ "clip_id": s("Clip"), "start": n("Start auf der Timeline"), "source_in": n("Anfang in der Quelle"), "source_out": n("Ende in der Quelle") }), &["clip_id"]),
        tool("split_clip", "Clip(s) an einer Zeit teilen. Ohne clip_id alle Clips unter dieser Zeit.", json!({ "at": n("Zeit (s)"), "clip_id": s("Clip, optional") }), &["at"]),
        tool("detach_audio", "Ton eines Video-Clips als eigenen Clip auf eine Audiospur legen; der Video-Clip wird stumm.", json!({ "clip_id": s("Video-Clip") }), &["clip_id"]),
        tool("delete_clips", "Clips löschen; mit ripple rücken nachfolgende Clips auf.", json!({ "clip_ids": ids("Clips"), "ripple": b("Lücke schließen") }), &["clip_ids"]),
        tool("set_property", "Eigenschaft eines Clips setzen: x, y (px, 0 = Mitte), scale (1 = eingepasst), rotation (°), opacity (0–1), volume (0–2), cropLeft/cropRight/cropTop/cropBottom (0–0.95). Ist die Eigenschaft animiert, entsteht bei at ein Keyframe.", json!({ "clip_id": s("Clip"), "property": s("Name"), "value": n("Wert"), "at": n("Zeit (s), optional") }), &["clip_id", "property", "value"]),
        tool("set_keyframes", "Kurveneditor: alle Keyframes einer Eigenschaft ersetzen. keyframes = [{at: Timeline-Sekunde, value, easing: linear|easeIn|easeOut|easeInOut|hold}]; leere Liste entfernt die Animation.", json!({ "clip_id": s("Clip"), "property": s("Name wie bei set_property"), "keyframes": { "type": "array", "items": { "type": "object" }, "description": "Keyframes" } }), &["clip_id", "property", "keyframes"]),
        tool("add_keyframe", "Keyframe für eine Eigenschaft bei einer Zeit setzen (Wert wird zugleich gesetzt).", json!({ "clip_id": s("Clip"), "property": s("Name wie bei set_property"), "value": n("Wert"), "at": n("Zeit (s)") }), &["clip_id", "property", "value", "at"]),
        tool("set_speed", "Abspielgeschwindigkeit (0.1–10, 1 = normal).", json!({ "clip_id": s("Clip"), "speed": n("Faktor") }), &["clip_id", "speed"]),
        tool("set_track_mix", "Mischpult einer Spur: volume (0–2, 1 = 0 dB), pan (−1 links … 1 rechts), solo, muted. Nur angegebene Werte ändern sich.", json!({ "track_id": s("Spur"), "volume": n("Pegel 0–2"), "pan": n("−1 … 1"), "solo": b("Solo"), "muted": b("Stumm") }), &["track_id"]),
        tool("set_blend", "Füllmethode eines Clips: normal, multiply, screen, overlay, softLight, add, darken, lighten, difference.", json!({ "clip_id": s("Clip"), "mode": s("Füllmethode") }), &["clip_id", "mode"]),
        tool("ripple_trim", "Quellausschnitt eines Clips ändern (Sekunden); der Anfang bleibt, spätere Clips der Spur rücken mit.", json!({ "clip_id": s("Clip"), "source_in": n("Quell-Anfang"), "source_out": n("Quell-Ende") }), &["clip_id", "source_in", "source_out"]),
        tool("roll_edit", "Schnitt zwischen einem Clip und dem direkt folgenden auf eine neue Zeit (s) verschieben.", json!({ "clip_id": s("Linker Clip"), "at": n("Neue Schnittzeit") }), &["clip_id", "at"]),
        tool("set_speed_ramp", "Geschwindigkeitsrampe eines Clips: points = [{source: Quellsekunde, speed}] (dazwischen gleichmäßiger Übergang) oder preset: speed_up, slow_down, slow_mo, off. Die Clip-Länge ändert sich mit.", json!({ "clip_id": s("Clip"), "points": { "type": "array", "items": { "type": "object", "properties": { "source": n("Stelle im Material (s)"), "speed": n("Tempo 0.1–10") } }, "description": "Stützpunkte" }, "preset": s("speed_up | slow_down | slow_mo | off") }), &["clip_id"]),
        tool("slide", "Clip zwischen seinen direkten Nachbarn verschieben: der vordere wird länger/kürzer, der hintere beginnt später/früher. offset in Sekunden Timeline-Zeit.", json!({ "clip_id": s("Clip"), "offset": n("Sekunden, + nach hinten") }), &["clip_id", "offset"]),
        tool("slip", "Inhalt eines Clips verschieben, Lage und Länge bleiben (Sekunden Quellzeit, negativ = früher).", json!({ "clip_id": s("Clip"), "offset": n("Verschiebung") }), &["clip_id", "offset"]),
        tool("add_adjustment_layer", "Einstellungsebene auf neuer oberster Spur: Effekte daran (add_effect) wirken auf alles darunter. Gibt die Clip-ID zurück.", json!({ "start": n("Start (s), Standard 0"), "duration": n("Dauer (s), Standard: bis zum Ende") }), &[]),
        tool("set_fades", "Ein-/Ausblenden (Bild und Ton) in Sekunden.", json!({ "clip_id": s("Clip"), "fade_in": n("Einblenden"), "fade_out": n("Ausblenden") }), &["clip_id"]),
        tool("add_text", "Textclip hinzufügen (eigene Videospur, falls die Stelle belegt ist).", json!({ "text": s("Text, \\n für Zeilen"), "start": n("Start (s)"), "duration": n("Dauer (s), Standard 5"), "x": n("x (px)"), "y": n("y (px)"), "size": n("Schriftgröße (px), Standard 120"), "color": s("#rrggbb"), "box": b("halbtransparenter Kasten dahinter"), "bold": b("fett") }), &["text"]),
        tool("list_plugins", "Installierte Plugins (Effekte, Übergänge, Generatoren, Audio-Effekte, Modelle) mit IDs und Parametern.", json!({ "kind": s("video-effect, transition, generator, audio-effect oder model; optional") }), &[]),
        tool("detect_scenes", "Szenenwechsel in einem Videoclip finden (Timeline-Zeiten); mit split=true den Clip dort teilen.", json!({ "clip_id": s("Clip"), "sensitivity": n("0–1, Standard 0.5"), "split": b("Clip an den Wechseln teilen") }), &["clip_id"]),
        tool("detect_beats", "Tempo (BPM) und Taktschläge eines Musik-Clips erkennen; mit set_markers=true als Taktmarker setzen (Clips rasten daran ein, keine Kapitel).", json!({ "clip_id": s("Clip"), "set_markers": b("Taktmarker setzen (ersetzt vorhandene)") }), &["clip_id"]),
        tool("clear_beat_markers", "Alle Taktmarker entfernen.", json!({}), &[]),
        tool("sync_audio", "Clips am Ton ausrichten (z. B. zweite Kamera zum Mikrofon): verschiebt clip_ids so, dass ihr Ton zur Referenz passt.", json!({ "reference": s("Clip, der liegen bleibt"), "clip_ids": ids("Clips, die verschoben werden") }), &["reference", "clip_ids"]),
        tool("create_proxies", "Proxy-Dateien (960×540 H.264) für Videos erzeugen; die Vorschau nutzt sie, der Export immer das Original. Ohne media_ids alle Videos. Blockiert bis fertig.", json!({ "media_ids": ids("Medien, optional") }), &[]),
        tool("set_use_proxies", "Vorschau mit vorhandenen Proxys (true) oder mit den Originalen (false).", json!({ "on": b("Proxys nutzen") }), &["on"]),
        tool("stabilize", "Wackelnde Aufnahme beruhigen: misst die Kamerabewegung und legt den Effekt „Stabilisieren“ mit Ausgleichs-Keyframes und passendem Zoom an (ersetzt eine frühere Stabilisierung). Blockiert während der Analyse.", json!({ "clip_id": s("Videoclip"), "smoothing": n("0–1, Standard 0.5: höher = ruhiger") }), &["clip_id"]),
        tool("remove_silence", "Pausen (Stille) aus Clips herausschneiden; der Rest rückt zusammen. Ohne clip_ids alle Clips mit Ton. Gibt die entfernten Sekunden zurück.", json!({ "clip_ids": ids("Clips, optional"), "threshold_db": n("Schwelle in dBFS, Standard −40"), "min_silence": n("Mindestlänge einer Pause (s), Standard 0.6"), "padding": n("Ton, der an jeder Pause bleibt (s), Standard 0.12") }), &[]),
        tool("import_lut", "Farb-LUT (.cube) importieren; sie wird ein Effekt (Kennung „lut.<name>“, Regler „strength“ 0–100), der sich mit add_effect anhängen lässt.", json!({ "path": s("Pfad zur .cube-Datei") }), &["path"]),
        tool("add_marker", "Marker (z. B. Kapitel) setzen.", json!({ "time": n("Zeit (s)"), "label": s("Bezeichnung, optional") }), &["time"]),
        tool("set_marker", "Marker verschieben oder umbenennen.", json!({ "id": s("Marker-ID aus get_project"), "time": n("Zeit (s), optional"), "label": s("Bezeichnung, optional") }), &["id"]),
        tool("remove_marker", "Marker entfernen.", json!({ "id": s("Marker-ID") }), &["id"]),
        tool("youtube_chapters", "Kapitelliste aus den Markern für die YouTube-Beschreibung („0:00 Titel“ je Zeile).", json!({}), &[]),
        tool("reload_plugins", "Plugins neu einlesen, z. B. nachdem After-Effects-Plugins (.aex) in den Ordner „ae-plugins“ im Datenordner gelegt wurden. Gibt die Anzahl und die Kennungen der After-Effects-Plugins zurück.", json!({}), &[]),
        tool("add_effect", "Effekt (Video oder Audio) an einen Clip hängen.", json!({ "clip_id": s("Clip"), "plugin_id": s("Plugin-ID aus list_plugins") }), &["clip_id", "plugin_id"]),
        tool("set_effect_param", "Parameter eines Effekts setzen.", json!({ "clip_id": s("Clip"), "effect_id": s("Effekt-ID aus get_project"), "name": s("Parameter"), "value": n("Wert"), "component": n("Komponente (Farbe/Punkt), Standard 0") }), &["clip_id", "effect_id", "name", "value"]),
        tool("set_transition", "Übergang vom vorherigen Clip (muss direkt anschließen).", json!({ "clip_id": s("Clip, an dessen Anfang"), "plugin_id": s("Übergangs-Plugin"), "duration": n("Dauer (s), Standard 1") }), &["clip_id", "plugin_id"]),
        tool("create_subtitles", "Untertitel aus der Sprache erstellen (lokal, braucht ein Untertitel-Modell). Ohne clip_ids aus der ganzen Timeline.", json!({ "language": s("z. B. de, en; Standard automatisch"), "model_id": s("Modell, optional"), "clip_ids": ids("nur diese Clips, optional") }), &[]),
        tool("export", "Video exportieren (wartet, bis fertig). Format aus der Dateiendung (mp4, mov, webm, mp3, wav).", json!({ "path": s("Zieldatei"), "short_side": n("kürzere Bildseite, Standard 1080"), "quality": s("low, medium, high"), "normalize": b("Lautstärke auf −14 LUFS angleichen (Standard ja)"), "from": n("Start (s), optional"), "to": n("Ende (s), optional"), "alpha": b("Durchsichtiger Hintergrund (nur .webm oder .mov, dann ProRes 4444)") }), &["path"]),
        tool("export_batch", "Mehrere Exporte nacheinander (Warteschlange), z. B. verschiedene Formate. Jedes Element hat dieselben Felder wie export.", json!({ "items": { "type": "array", "items": { "type": "object" }, "description": "Liste von { path, short_side, quality, normalize, from, to, alpha }" } }), &["items"]),
        tool("scopes", "Farbkorrektur messen: ohne scope Kennzahlen des Bildes (Helligkeit, abgesoffene Tiefen, ausgefressene Lichter, mittlere Farbe, Sättigung); mit scope das Messbild als PNG (waveform, histogram, vectorscope).", json!({ "at": n("Zeit (s)"), "scope": s("waveform, histogram oder vectorscope, optional") }), &["at"]),
        tool("preview_frame", "Vorschaubild der Timeline zu einer Zeit (PNG), um das Ergebnis zu sehen.", json!({ "at": n("Zeit (s)"), "short_side": n("kürzere Bildseite, Standard 540") }), &["at"]),
        tool("undo", "Letzte Änderung rückgängig machen.", json!({}), &[]),
        tool("redo", "Rückgängig gemachte Änderung wiederholen.", json!({}), &[]),
        tool("apply_edit", "Für Fortgeschrittene: eine Bearbeitung im internen Format (JSON mit \"type\", Zeiten in Ticks à 1/705600000 s).", json!({ "edit": { "type": "object" } }), &["edit"]),
    ])
}

/// Projekt als übersichtliches JSON (Zeiten in Sekunden).
pub fn project_summary(host: &Host) -> Value {
    let v = host.project_view();
    let p = &v.project;
    let fr = p.settings.frame_rate;
    let media: Vec<Value> = p
        .media
        .iter()
        .filter(|m| !m.generated)
        .map(|m| {
            json!({ "id": m.id, "name": m.name, "path": m.path, "duration": secs(m.info.duration), "missing": m.missing,
                "video": m.info.video.as_ref().map(|v| json!({ "width": v.width, "height": v.height, "still": v.still })), "audio": m.info.audio.is_some() })
        })
        .collect();
    let tracks: Vec<Value> = p
        .timeline
        .tracks
        .iter()
        .map(|t| {
            let clips: Vec<Value> = t
                .clips
                .iter()
                .map(|c| {
                    let content = match &c.generator {
                        Some(Generator::Text(s)) => json!({ "text": s.text }),
                        Some(Generator::Plugin { plugin_id, .. }) => json!({ "generator": plugin_id }),
                        None => json!({ "media_id": c.media_id, "source_in": secs(c.source_in), "source_out": secs(c.source_out) }),
                    };
                    let mut o = json!({ "id": c.id, "start": secs(c.start), "end": secs(c.end()), "speed": c.speed,
                        "effects": c.effects.iter().map(|e| json!({ "id": e.id, "plugin": e.plugin_id, "enabled": e.enabled })).collect::<Vec<_>>(),
                        "transition_in": c.transition_in.as_ref().map(|t| json!({ "plugin": t.plugin_id, "duration": secs(t.duration) })),
                        "x": c.props.x.value, "y": c.props.y.value, "scale": c.props.scale.value, "opacity": c.props.opacity.value, "volume": c.props.volume.value, "blend": c.blend.key() });
                    if !c.ramp.is_empty() {
                        o["ramp"] = json!(c.ramp.iter().map(|r| json!({ "source": r.src, "speed": r.speed })).collect::<Vec<_>>());
                    }
                    if let (Value::Object(o), Value::Object(extra)) = (&mut o, content) {
                        o.extend(extra);
                    }
                    o
                })
                .collect();
            json!({ "id": t.id, "kind": if t.kind == TrackKind::Video { "video" } else { "audio" }, "muted": t.muted, "volume": t.volume, "pan": t.pan, "solo": t.solo, "subtitles": t.subtitles, "clips": clips })
        })
        .collect();
    json!({ "file": v.file, "unsaved": v.history.dirty, "undo": v.history.undo, "redo": v.history.redo,
        "format": { "width": p.settings.width, "height": p.settings.height, "fps": fr.num as f64 / fr.den as f64 },
        "duration": secs(p.timeline.duration()), "media": media, "tracks": tracks,
        "markers": p.timeline.markers.iter().filter(|m| !m.beat).map(|m| json!({ "id": m.id, "time": secs(m.time), "label": m.label })).collect::<Vec<_>>(),
        "beats": p.timeline.markers.iter().filter(|m| m.beat).count(),
        "note": "Videospuren: die erste liegt oben (deckt die anderen ab)." })
}

fn arg_str<'a>(a: &'a Value, k: &str) -> Result<&'a str, String> {
    a.get(k).and_then(|v| v.as_str()).ok_or_else(|| format!("„{k}“ fehlt"))
}

fn arg_f64(a: &Value, k: &str) -> Option<f64> {
    a.get(k).and_then(|v| v.as_f64())
}

fn param_name(s: &str) -> Result<ParamName, String> {
    serde_json::from_value(json!(s)).map_err(|_| format!("Unbekannte Eigenschaft „{s}“ (x, y, scale, rotation, opacity, volume, cropLeft, cropRight, cropTop, cropBottom)"))
}

/// Passende Spur für ein Medium (Video → erste Videospur, nur Ton → erste Audiospur).
fn track_for(p: &Project, media_id: &str) -> Result<String, String> {
    let m = p.media(media_id).ok_or("Unbekanntes Medium")?;
    let kind = if m.info.video.is_some() { TrackKind::Video } else { TrackKind::Audio };
    p.timeline.tracks.iter().find(|t| t.kind == kind).map(|t| t.id.clone()).ok_or_else(|| "Keine passende Spur".into())
}

fn hex_color(s: &str) -> Option<[f64; 4]> {
    let h = s.trim_start_matches('#');
    if h.len() != 6 {
        return None;
    }
    let c = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok().map(|v| v as f64 / 255.0);
    Some([c(0)?, c(2)?, c(4)?, 1.0])
}

/// Stil für automatisch erstellte Untertitel (wie in der Oberfläche)
pub fn subtitle_style() -> TextSpec {
    TextSpec { text: String::new(), size: 54.0, bold: false, box_color: [0.0, 0.0, 0.0, 0.55], animation_in: TextAnimation::None, animation_out: TextAnimation::None, ..TextSpec::default() }
}

/// Ein Werkzeug ausführen (MCP `tools/call`).
pub fn call(host: &Arc<Host>, name: &str, a: &Value) -> Result<Reply, String> {
    let edit = |e: Edit| -> Result<Reply, String> {
        host.edit(&e, None)?;
        Ok(text(json!({ "ok": true, "undo": host.project_view().history.undo }), true))
    };
    let p = host.editor.project();
    let at = |a: &Value| time(arg_f64(a, "at").unwrap_or(0.0));
    match name {
        "get_project" => Ok(text(project_summary(host), false)),
        "new_project" => {
            host.project_new();
            Ok(text(json!({ "ok": true }), true))
        }
        "open_project" => {
            host.project_open(PathBuf::from(arg_str(a, "path")?))?;
            Ok(text(project_summary(host), true))
        }
        "save_project" => {
            let v = host.project_save(a.get("path").and_then(|v| v.as_str()).map(PathBuf::from))?;
            Ok(text(json!({ "ok": true, "file": v.file }), true))
        }
        "set_format" => {
            let fps = arg_f64(a, "fps");
            let fr = p.settings.frame_rate;
            let (num, den) = match fps {
                Some(f) if (f - 29.97).abs() < 0.01 => (30000, 1001),
                Some(f) if (f - 59.94).abs() < 0.01 => (60000, 1001),
                Some(f) => (f.round() as u32, 1),
                None => (fr.num, fr.den),
            };
            host.project_set_format(arg_f64(a, "width").ok_or("„width“ fehlt")? as u32, arg_f64(a, "height").ok_or("„height“ fehlt")? as u32, num, den)?;
            Ok(text(json!({ "ok": true }), true))
        }
        "import_media" => {
            let paths: Vec<PathBuf> = a.get("paths").and_then(|v| v.as_array()).ok_or("„paths“ fehlt")?.iter().filter_map(|v| v.as_str().map(PathBuf::from)).collect();
            let r = host.import_media(paths);
            Ok(text(json!({ "imported": r.imported, "failed": r.failed }), true))
        }
        "import_url" => {
            let path = crate::links::download(host, arg_str(a, "url")?, &AtomicBool::new(false), |_| {})?;
            let r = host.import_media(vec![path.clone()]);
            Ok(text(json!({ "imported": r.imported, "file": path, "failed": r.failed }), true))
        }
        "add_clip" => {
            let media_id = arg_str(a, "media_id")?.to_string();
            let track_id = match a.get("track_id").and_then(|v| v.as_str()) {
                Some(t) => t.to_string(),
                None => track_for(&p, &media_id)?,
            };
            let start = match arg_f64(a, "start") {
                Some(s) => time(s),
                None => p.timeline.tracks.iter().find(|t| t.id == track_id).and_then(|t| t.clips.iter().map(|c| c.end()).max()).unwrap_or(Time::ZERO),
            };
            let before: Vec<String> = p.timeline.tracks.iter().flat_map(|t| t.clips.iter().map(|c| c.id.clone())).collect();
            host.edit(&Edit::PlaceMedia { media_id, track_id, start }, None)?;
            let added: Vec<String> = host.editor.project().timeline.tracks.iter().flat_map(|t| t.clips.iter().map(|c| c.id.clone())).filter(|id| !before.contains(id)).collect();
            Ok(text(json!({ "clip_ids": added }), true))
        }
        "move_clip" => {
            let id = arg_str(a, "clip_id")?;
            let track_id = match a.get("track_id").and_then(|v| v.as_str()) {
                Some(t) => t.to_string(),
                None => p.timeline.tracks.iter().find(|t| t.clips.iter().any(|c| c.id == id)).map(|t| t.id.clone()).ok_or("Unbekannter Clip")?,
            };
            edit(Edit::MoveClip { clip_id: id.into(), track_id, start: time(arg_f64(a, "start").ok_or("„start“ fehlt")?) })
        }
        "trim_clip" => {
            let id = arg_str(a, "clip_id")?;
            let c = p.timeline.clip(id).ok_or("Unbekannter Clip")?;
            edit(Edit::TrimClip {
                clip_id: id.into(),
                start: arg_f64(a, "start").map_or(c.start, time),
                source_in: arg_f64(a, "source_in").map_or(c.source_in, time),
                source_out: arg_f64(a, "source_out").map_or(c.source_out, time),
            })
        }
        "split_clip" => {
            let t = at(a);
            let edits: Vec<Edit> = match a.get("clip_id").and_then(|v| v.as_str()) {
                Some(id) => vec![Edit::SplitClip { clip_id: id.into(), at: t }],
                None => p.timeline.tracks.iter().flat_map(|tr| tr.clips.iter()).filter(|c| c.start < t && t < c.end()).map(|c| Edit::SplitClip { clip_id: c.id.clone(), at: t }).collect(),
            };
            if edits.is_empty() {
                return Err("Kein Clip an dieser Stelle".into());
            }
            edit(Edit::Batch { edits })
        }
        "detach_audio" => edit(Edit::DetachAudio { clip_id: arg_str(a, "clip_id")?.into() }),
        "delete_clips" => {
            let ids: Vec<String> = a.get("clip_ids").and_then(|v| v.as_array()).ok_or("„clip_ids“ fehlt")?.iter().filter_map(|v| v.as_str().map(String::from)).collect();
            edit(Edit::DeleteClips { clip_ids: ids, ripple: a.get("ripple").and_then(|v| v.as_bool()).unwrap_or(false) })
        }
        "set_property" => edit(Edit::SetParam { clip_id: arg_str(a, "clip_id")?.into(), param: param_name(arg_str(a, "property")?)?, value: arg_f64(a, "value").ok_or("„value“ fehlt")?, at: at(a) }),
        "set_keyframes" => {
            use editor_core::anim::{Easing, Keyframe};
            let id = arg_str(a, "clip_id")?;
            let c = p.timeline.clip(id).ok_or("Unbekannter Clip")?;
            let param = param_name(arg_str(a, "property")?)?;
            let list = a.get("keyframes").and_then(|v| v.as_array()).ok_or("„keyframes“ fehlt")?;
            let keyframes = list
                .iter()
                .map(|k| {
                    let easing: Easing = match k.get("easing") {
                        Some(e) => serde_json::from_value(e.clone()).map_err(|_| "Unbekannter Verlauf".to_string())?,
                        None => Easing::Linear,
                    };
                    Ok(Keyframe { time: c.source_time(time(arg_f64(k, "at").ok_or("„at“ fehlt")?)), value: arg_f64(k, "value").ok_or("„value“ fehlt")?, easing })
                })
                .collect::<Result<Vec<_>, String>>()?;
            edit(Edit::SetCurve { clip_id: id.into(), param, keyframes })
        }
        "add_keyframe" => {
            let (id, param, t) = (arg_str(a, "clip_id")?.to_string(), param_name(arg_str(a, "property")?)?, at(a));
            p.timeline.clip(&id).ok_or("Unbekannter Clip")?;
            edit(Edit::Batch { edits: vec![Edit::AddKeyframe { clip_id: id.clone(), param, at: t }, Edit::SetParam { clip_id: id, param, value: arg_f64(a, "value").ok_or("„value“ fehlt")?, at: t }] })
        }
        "set_speed" => edit(Edit::SetSpeed { clip_id: arg_str(a, "clip_id")?.into(), speed: arg_f64(a, "speed").ok_or("„speed“ fehlt")? }),
        "set_track_mix" => {
            let track_id = arg_str(a, "track_id")?.to_string();
            let mut edits = vec![Edit::SetTrackMix { track_id: track_id.clone(), volume: arg_f64(a, "volume"), pan: arg_f64(a, "pan"), solo: a.get("solo").and_then(|v| v.as_bool()) }];
            if let Some(m) = a.get("muted").and_then(|v| v.as_bool()) {
                edits.push(Edit::SetTrackMuted { track_id, muted: m });
            }
            edit(Edit::Batch { edits })
        }
        "set_blend" => {
            let mode = arg_str(a, "mode")?;
            let blend = editor_core::project::BlendMode::from_key(mode).ok_or("Unbekannte Füllmethode")?;
            edit(Edit::SetBlend { clip_id: arg_str(a, "clip_id")?.into(), blend })
        }
        "ripple_trim" => edit(Edit::RippleTrim {
            clip_id: arg_str(a, "clip_id")?.into(),
            source_in: time(arg_f64(a, "source_in").ok_or("„source_in“ fehlt")?),
            source_out: time(arg_f64(a, "source_out").ok_or("„source_out“ fehlt")?),
        }),
        "roll_edit" => edit(Edit::RollEdit { clip_id: arg_str(a, "clip_id")?.into(), at: time(arg_f64(a, "at").ok_or("„at“ fehlt")?) }),
        "set_speed_ramp" => {
            use editor_core::project::RampPoint;
            let id = arg_str(a, "clip_id")?;
            let c = p.timeline.clip(id).ok_or("Unbekannter Clip")?;
            let (s0, s1) = (c.source_in.as_seconds_f64(), c.source_out.as_seconds_f64());
            let rp = |src: f64, speed: f64| RampPoint { src, speed };
            let points = match a.get("preset").and_then(|v| v.as_str()) {
                Some("speed_up") => vec![rp(s0, 0.5), rp(s1, 2.0)],
                Some("slow_down") => vec![rp(s0, 2.0), rp(s1, 0.5)],
                Some("slow_mo") => { let l = s1 - s0; vec![rp(s0 + 0.3 * l, 1.0), rp(s0 + 0.4 * l, 0.3), rp(s0 + 0.6 * l, 0.3), rp(s0 + 0.7 * l, 1.0)] }
                Some("off") => vec![],
                Some(_) => return Err("Unbekannte Vorlage".into()),
                None => a.get("points").and_then(|v| v.as_array()).ok_or("„points“ oder „preset“ fehlt")?.iter().map(|v| Ok(rp(arg_f64(v, "source").ok_or("„source“ fehlt")?, arg_f64(v, "speed").ok_or("„speed“ fehlt")?))).collect::<Result<Vec<_>, String>>()?,
            };
            edit(Edit::SetRamp { clip_id: id.into(), points })
        }
        "slide" => edit(Edit::Slide { clip_id: arg_str(a, "clip_id")?.into(), offset: Time::from_seconds_f64(arg_f64(a, "offset").ok_or("„offset“ fehlt")?) }),
        "slip" => edit(Edit::Slip { clip_id: arg_str(a, "clip_id")?.into(), offset: Time::from_seconds_f64(arg_f64(a, "offset").ok_or("„offset“ fehlt")?) }),
        "set_fades" => {
            let id = arg_str(a, "clip_id")?;
            let c = p.timeline.clip(id).ok_or("Unbekannter Clip")?;
            edit(Edit::SetFades { clip_id: id.into(), fade_in: arg_f64(a, "fade_in").map_or(c.fade_in, time), fade_out: arg_f64(a, "fade_out").map_or(c.fade_out, time) })
        }
        "add_text" => {
            let mut spec = TextSpec { text: arg_str(a, "text")?.into(), size: arg_f64(a, "size").unwrap_or(120.0), align: TextAlign::Center, ..TextSpec::default() };
            if let Some(c) = a.get("color").and_then(|v| v.as_str()).and_then(hex_color) {
                spec.color = c;
            }
            if a.get("box").and_then(|v| v.as_bool()) == Some(true) {
                spec.box_color = [0.0, 0.0, 0.0, 0.55];
            }
            if let Some(b) = a.get("bold").and_then(|v| v.as_bool()) {
                spec.bold = b;
            }
            let start = time(arg_f64(a, "start").unwrap_or(0.0));
            let duration = time(arg_f64(a, "duration").unwrap_or(5.0).max(0.1));
            let before: Vec<String> = p.timeline.tracks.iter().flat_map(|t| t.clips.iter().map(|c| c.id.clone())).collect();
            // oberste Videospur, die dort frei ist, sonst eine neue
            let free = p.timeline.tracks.iter().find(|t| t.kind == TrackKind::Video && t.clips.iter().all(|c| c.end() <= start || c.start >= start + duration)).map(|t| t.id.clone());
            host.edit(&Edit::AddGenerator { track_id: free, start, duration, generator: Generator::Text(spec) }, None)?;
            let id = host.editor.project().timeline.tracks.iter().flat_map(|t| t.clips.iter().map(|c| c.id.clone())).find(|id| !before.contains(id)).ok_or("Text nicht angelegt")?;
            for (k, param) in [("x", ParamName::X), ("y", ParamName::Y)] {
                if let Some(v) = arg_f64(a, k) {
                    host.edit(&Edit::SetParam { clip_id: id.clone(), param, value: v, at: start }, None)?;
                }
            }
            Ok(text(json!({ "clip_id": id }), true))
        }
        "add_adjustment_layer" => {
            let start = time(arg_f64(a, "start").unwrap_or(0.0));
            let rest = (p.timeline.duration() - start).as_seconds_f64();
            let duration = time(arg_f64(a, "duration").unwrap_or(if rest > 0.1 { rest } else { 5.0 }).max(0.1));
            let generator = Generator::Plugin { plugin_id: editor_media::timeline::ADJUSTMENT.into(), plugin_version: "1.0.0".into(), params: Default::default() };
            host.edit(&Edit::AddGenerator { track_id: None, start, duration, generator }, None)?;
            let id = host.editor.project().timeline.tracks[0].clips.first().map(|c| c.id.clone()).ok_or("Ebene nicht angelegt")?;
            Ok(text(json!({ "clip_id": id }), true))
        }
        "list_plugins" => {
            let kind = a.get("kind").and_then(|v| v.as_str());
            let list = crate::plugins::plugins_list(&host.plugins);
            let out: Vec<Value> = list
                .plugins
                .iter()
                .filter(|p| kind.is_none_or(|k| serde_json::to_value(p.kind).ok().and_then(|v| v.as_str().map(|s| s == k)).unwrap_or(false)))
                .map(|p| json!({ "id": p.id, "kind": p.kind, "name": p.name, "params": p.params.iter().map(|s| json!({ "name": s.id, "label": s.label })).collect::<Vec<_>>(), "ready": p.kind != PluginKind::Model || p.model_ready }))
                .collect();
            Ok(text(json!(out), false))
        }
        "detect_scenes" => {
            let id = arg_str(a, "clip_id")?.to_string();
            let sens = arg_f64(a, "sensitivity").unwrap_or(0.5);
            let cuts = crate::analysis::scene_cuts(&p, &id, sens)?;
            let times: Vec<f64> = cuts.iter().map(|t| secs(*t)).collect();
            if a.get("split").and_then(|v| v.as_bool()) == Some(true) {
                if let (Some(e), _) = crate::analysis::scene_split_edit(&p, &[id], sens)? {
                    host.edit(&e, None)?;
                }
                return Ok(text(json!({ "cuts": times, "split": true }), true));
            }
            Ok(text(json!({ "cuts": times }), false))
        }
        "detect_beats" => {
            let b = crate::analysis::beats(&p, arg_str(a, "clip_id")?)?;
            let first: Vec<f64> = b.times.iter().take(8).map(|t| secs(*t)).collect();
            let n = b.times.len();
            let set = a.get("set_markers").and_then(|v| v.as_bool()) == Some(true);
            if set {
                host.edit(&Edit::SetBeatMarkers { times: b.times }, None)?;
            }
            Ok(text(json!({ "bpm": (b.bpm * 10.0).round() / 10.0, "beats": n, "first": first, "markers_set": set }), set))
        }
        "clear_beat_markers" => edit(Edit::SetBeatMarkers { times: vec![] }),
        "sync_audio" => {
            let reference = arg_str(a, "reference")?;
            let ids: Vec<String> = a.get("clip_ids").and_then(|v| v.as_array()).ok_or("„clip_ids“ fehlt")?.iter().filter_map(|x| x.as_str().map(String::from)).collect();
            let (e, moved) = crate::analysis::sync_edit(&p, reference, &ids)?;
            host.edit(&e, None)?;
            let moved: Vec<Value> = moved.into_iter().map(|(id, s)| json!({ "clip_id": id, "shift": (s * 1000.0).round() / 1000.0 })).collect();
            Ok(text(json!({ "moved": moved }), true))
        }
        "create_proxies" => {
            let ids: Option<Vec<String>> = a.get("media_ids").and_then(|v| v.as_array()).map(|v| v.iter().filter_map(|x| x.as_str().map(String::from)).collect());
            let created = host.create_proxies(ids, |_, _, _| {})?;
            let (ready, videos) = host.proxy_status();
            Ok(text(json!({ "created": created, "ready": ready, "videos": videos }), false))
        }
        "set_use_proxies" => {
            let mut st = host.settings.get();
            st.use_proxies = a.get("on").and_then(|v| v.as_bool()).ok_or("„on“ fehlt")?;
            host.settings_set(st)?;
            Ok(text(json!({ "ok": true, "use_proxies": host.settings.get().use_proxies }), false))
        }
        "stabilize" => {
            let id = arg_str(a, "clip_id")?;
            let e = crate::analysis::stabilize(host, id, arg_f64(a, "smoothing").unwrap_or(0.5))?;
            host.edit(&e, None)?;
            let c = host.editor.project().timeline.clip(id).cloned().ok_or("Unbekannter Clip")?;
            let fx = c.effects.iter().find(|f| f.plugin_id == crate::analysis::STABILIZE).ok_or("Effekt fehlt")?;
            let kf = fx.params.get("shift_x").and_then(|v| v.first()).map_or(0, |p| p.keyframes.len());
            let zoom = fx.params.get("zoom").and_then(|v| v.first()).map_or(1.0, |p| p.value);
            Ok(text(json!({ "ok": true, "effect_id": fx.id, "keyframes": kf, "zoom": zoom }), true))
        }
        "remove_silence" => {
            let ids: Vec<String> = match a.get("clip_ids").and_then(|v| v.as_array()) {
                Some(v) => v.iter().filter_map(|x| x.as_str().map(String::from)).collect(),
                None => p.timeline.tracks.iter().flat_map(|t| t.clips.iter()).filter(|c| p.media(&c.media_id).is_some_and(|m| m.info.audio.is_some())).map(|c| c.id.clone()).collect(),
            };
            let d = crate::audiotools::SilenceOptions::default();
            let o = crate::audiotools::SilenceOptions { threshold_db: arg_f64(a, "threshold_db").unwrap_or(d.threshold_db), min_silence: arg_f64(a, "min_silence").unwrap_or(d.min_silence), padding: arg_f64(a, "padding").unwrap_or(d.padding) };
            let removed = crate::audiotools::remove_silence(host, &ids, o)?;
            Ok(text(json!({ "removed_seconds": (removed * 100.0).round() / 100.0 }), true))
        }
        "import_lut" => {
            let id = host.plugins.import_lut(std::path::Path::new(arg_str(a, "path")?))?;
            host.emit("plugins-changed", ());
            Ok(text(json!({ "plugin_id": id }), true))
        }
        "add_marker" => edit(Edit::AddMarker { time: time(arg_f64(a, "time").ok_or("„time“ fehlt")?), label: a.get("label").and_then(|v| v.as_str()).unwrap_or("").into() }),
        "set_marker" => {
            let id = arg_str(a, "id")?;
            let m = p.timeline.markers.iter().find(|m| m.id == id).ok_or("Unbekannter Marker")?;
            edit(Edit::SetMarker { id: id.into(), time: arg_f64(a, "time").map_or(m.time, time), label: a.get("label").and_then(|v| v.as_str()).map_or(m.label.clone(), String::from) })
        }
        "remove_marker" => edit(Edit::RemoveMarker { id: arg_str(a, "id")?.into() }),
        "youtube_chapters" => Ok(text(json!({ "chapters": p.timeline.youtube_chapters() }), false)),
        "reload_plugins" => {
            host.plugins.reload();
            host.emit("plugins-changed", ());
            let list = crate::plugins::plugins_list(&host.plugins);
            let ae: Vec<&str> = list.plugins.iter().filter(|p| p.id.starts_with("ae.")).map(|p| p.id.as_str()).collect();
            Ok(text(json!({ "plugins": list.plugins.len(), "after_effects": ae, "folder": host.paths.data.join("ae-plugins") }), true))
        }
        "add_effect" => {
            let pid = arg_str(a, "plugin_id")?;
            let list = crate::plugins::plugins_list(&host.plugins);
            let pl = list.plugins.iter().find(|p| p.id == pid).ok_or("Unbekanntes Plugin")?;
            edit(Edit::AddEffect { clip_id: arg_str(a, "clip_id")?.into(), plugin_id: pl.id.clone(), plugin_version: pl.version.clone(), params: pl.defaults.clone(), index: None })
        }
        "set_effect_param" => edit(Edit::SetEffectParam {
            clip_id: arg_str(a, "clip_id")?.into(),
            effect_id: arg_str(a, "effect_id")?.into(),
            name: arg_str(a, "name")?.into(),
            component: arg_f64(a, "component").unwrap_or(0.0) as usize,
            value: arg_f64(a, "value").ok_or("„value“ fehlt")?,
            at: at(a),
        }),
        "set_transition" => {
            let pid = arg_str(a, "plugin_id")?;
            let list = crate::plugins::plugins_list(&host.plugins);
            let pl = list.plugins.iter().find(|p| p.id == pid && p.kind == PluginKind::Transition).ok_or("Unbekannter Übergang")?;
            edit(Edit::SetTransition { clip_id: arg_str(a, "clip_id")?.into(), plugin_id: pl.id.clone(), plugin_version: pl.version.clone(), duration: time(arg_f64(a, "duration").unwrap_or(1.0)), params: pl.defaults.clone() })
        }
        "create_subtitles" => {
            let ids: Vec<String> = a.get("clip_ids").and_then(|v| v.as_array()).map(|l| l.iter().filter_map(|v| v.as_str().map(String::from)).collect()).unwrap_or_default();
            let (n, lang) = host.subtitles_blocking(a.get("model_id").and_then(|v| v.as_str()), a.get("language").and_then(|v| v.as_str()).map(String::from), ids, subtitle_style())?;
            Ok(text(json!({ "lines": n, "language": lang }), true))
        }
        "export" => Ok(text(export_one(host, p, a)?, false)),
        "export_batch" => {
            // Nacheinander, jeder mit demselben Projektstand; Fehler brechen nicht ab
            let items = a.get("items").and_then(|v| v.as_array()).ok_or("„items“ fehlt")?;
            let results: Vec<Value> = items.iter().map(|it| export_one(host, p.clone(), it).unwrap_or_else(|e| json!({ "ok": false, "path": it.get("path"), "error": e }))).collect();
            Ok(text(json!(results), false))
        }
        "scopes" => {
            let (rgba, w, h) = host.frame_rgba(arg_f64(a, "at").unwrap_or(0.0), 360)?;
            match a.get("scope").and_then(|v| v.as_str()) {
                Some(k) => {
                    let scope = crate::scopes::Scope::from_key(k).ok_or("Unbekanntes Messbild")?;
                    let img = crate::scopes::render(scope, &rgba, w, h);
                    let png = editor_export::png_bytes(&img.rgba, img.width, img.height).map_err(|e| e.to_string())?;
                    Ok(Reply { output: Output::Png(png), changed: false })
                }
                None => Ok(text(json!(crate::scopes::stats(&rgba, w, h)), false)),
            }
        }
        "preview_frame" => {
            let file = std::env::temp_dir().join(format!("meldori-mcp-{}.png", std::process::id()));
            host.export_frame_png(&file, arg_f64(a, "at").unwrap_or(0.0), arg_f64(a, "short_side").unwrap_or(540.0) as u32)?;
            let png = std::fs::read(&file).map_err(|e| e.to_string())?;
            let _ = std::fs::remove_file(&file);
            Ok(Reply { output: Output::Png(png), changed: false })
        }
        "undo" => {
            let v = host.undo();
            Ok(text(json!({ "ok": true, "undo": v.history.undo, "redo": v.history.redo }), true))
        }
        "redo" => {
            let v = host.redo();
            Ok(text(json!({ "ok": true, "undo": v.history.undo, "redo": v.history.redo }), true))
        }
        "apply_edit" => {
            let e: Edit = serde_json::from_value(a.get("edit").cloned().ok_or("„edit“ fehlt")?).map_err(|e| format!("Ungültige Bearbeitung: {e}"))?;
            edit(e)
        }
        other => Err(format!("Unbekanntes Werkzeug „{other}“")),
    }
}

// ------------------------------------------------------------ Live-Verbindung zur laufenden App

/// Wo die laufende App ihren Anschluss bekannt gibt (nur lokal lesbar, im Datenordner).
pub fn live_file(host: &Host) -> PathBuf {
    host.paths.data.join("mcp-live.json")
}

/// Anfrage über die Live-Verbindung (eine JSON-Zeile)
#[derive(serde::Serialize, serde::Deserialize)]
pub struct LiveRequest {
    pub token: String,
    pub name: String,
    pub args: Value,
}

/// Antwort (eine JSON-Zeile): `text` oder `png` (Base64), sonst `error`
#[derive(serde::Serialize, serde::Deserialize, Default)]
pub struct LiveReply {
    pub text: Option<String>,
    pub png: Option<String>,
    pub error: Option<String>,
}

pub fn to_live(r: Result<Reply, String>) -> LiveReply {
    use base64::Engine;
    match r {
        Ok(Reply { output: Output::Text(t), .. }) => LiveReply { text: Some(t), ..Default::default() },
        Ok(Reply { output: Output::Png(p), .. }) => LiveReply { png: Some(base64::engine::general_purpose::STANDARD.encode(p)), ..Default::default() },
        Err(e) => LiveReply { error: Some(e), ..Default::default() },
    }
}

/// Live-Steuerung starten: lauscht auf 127.0.0.1 (zufälliger Anschluss, Zugangsschlüssel) und
/// führt Werkzeuge auf diesem Host aus. Nach Änderungen meldet er „mcp-changed“.
pub fn serve_live(host: &Arc<Host>) -> Result<(), String> {
    use std::io::{BufRead, BufReader, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let token: String = {
        use std::hash::{BuildHasher, Hasher};
        let mut s = String::new();
        for i in 0..4 {
            let mut h = std::collections::hash_map::RandomState::new().build_hasher();
            h.write_u64(i ^ std::process::id() as u64);
            h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
            s.push_str(&format!("{:016x}", h.finish()));
        }
        s
    };
    std::fs::write(live_file(host), serde_json::to_vec(&json!({ "port": port, "token": token, "pid": std::process::id() })).unwrap()).map_err(|e| e.to_string())?;
    let host = host.clone();
    std::thread::Builder::new()
        .name("mcp-live".into())
        .spawn(move || {
            for stream in listener.incoming().flatten() {
                let (host, token) = (host.clone(), token.clone());
                std::thread::spawn(move || {
                    let mut out = match stream.try_clone() {
                        Ok(s) => s,
                        Err(_) => return,
                    };
                    for line in BufReader::new(stream).lines().map_while(Result::ok) {
                        let reply = match serde_json::from_str::<LiveRequest>(&line) {
                            Ok(r) if r.token == token => {
                                let res = call(&host, &r.name, &r.args);
                                if res.as_ref().is_ok_and(|x| x.changed) {
                                    host.emit("mcp-changed", ());
                                }
                                to_live(res)
                            }
                            Ok(_) => LiveReply { error: Some("Falscher Zugangsschlüssel".into()), ..Default::default() },
                            Err(e) => LiveReply { error: Some(e.to_string()), ..Default::default() },
                        };
                        let mut s = serde_json::to_string(&reply).unwrap_or_default();
                        s.push('\n');
                        if out.write_all(s.as_bytes()).is_err() {
                            return;
                        }
                    }
                });
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// Live-Steuerung beenden (Anschluss nicht mehr bekannt geben).
pub fn stop_live(host: &Host) {
    let _ = std::fs::remove_file(live_file(host));
}

/// Ein Export nach den MCP-Argumenten (`path`, `short_side`, `quality`, `normalize`, `from`, `to`, `alpha`).
fn export_one(host: &Arc<Host>, p: Project, a: &Value) -> Result<Value, String> {
        let path = PathBuf::from(arg_str(a, "path")?);
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("mp4").to_ascii_lowercase();
        let alpha = a.get("alpha").and_then(|v| v.as_bool()) == Some(true);
        let (container, codec) = match ext.as_str() {
            "mov" if alpha => (Container::Mov, VideoCodec::ProRes),
            "mov" => (Container::Mov, VideoCodec::H264),
            "webm" => (Container::Webm, VideoCodec::Vp9),
            "mp3" => (Container::Mp3, VideoCodec::H264),
            "wav" => (Container::Wav, VideoCodec::H264),
            _ => (Container::Mp4, VideoCodec::H264),
        };
        let quality = match a.get("quality").and_then(|v| v.as_str()) {
            Some("low") => Quality::Low,
            Some("medium") => Quality::Medium,
            _ => Quality::High,
        };
        let (w, h) = editor_export::size_for(&p, arg_f64(a, "short_side").unwrap_or(1080.0) as u32);
        let range = match (arg_f64(a, "from"), arg_f64(a, "to")) {
            (None, None) => None,
            (f, t) => Some((time(f.unwrap_or(0.0)), t.map_or(p.timeline.duration(), time))),
        };
        let s = ExportSettings {
            path,
            container,
            video_codec: codec,
            width: w,
            height: h,
            quality,
            hardware: true,
            range,
            encoder_override: None,
            loudness_target: (a.get("normalize").and_then(|v| v.as_bool()) != Some(false)).then_some(-14.0),
            alpha,
        };
        let r = editor_export::export(Arc::new(p), host.plugins.registry.clone(), &s, &AtomicBool::new(false), |_| {}).map_err(|e| e.to_string())?;
        Ok(json!({ "ok": true, "path": r.path, "seconds": r.seconds, "took": r.elapsed_secs, "encoder": r.video_encoder.or(r.audio_encoder) }))
}
