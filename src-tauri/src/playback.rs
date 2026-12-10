//! Vorschau-Wiedergabe (Phase 1: ein Medium; Stufe A = Bilder über IPC an ein Canvas).

use editor_audio::AudioOutput;
use editor_core::project::Project;
use editor_core::time::Time;
use editor_media::player::Player;
use editor_media::timeline::{FrameGeometry, SharedGeometry, SharedPlugins, SharedProject, timeline_player};
use std::sync::{Arc, Mutex, RwLock};
use tauri::State;
use tauri::ipc::Response;

/// Kopf vor den Pixeln in `player_frame`.
const HEADER_LEN: usize = 24;

pub struct Playback {
    plugins: SharedPlugins,
    audio: Option<Arc<AudioOutput>>,
    player: Mutex<Option<Player>>,
    project: Mutex<Option<SharedProject>>,
    /// Vorschau-Auflösung (Einstellung „Vorschauqualität“). Größere Quellen werden verkleinert.
    size: Mutex<(u32, u32)>,
    /// Lage der Ebenen im zuletzt berechneten Bild (Griffe in der Vorschau)
    geometry: SharedGeometry,
}

impl Playback {
    pub fn new(plugins: SharedPlugins) -> Self {
        let audio = match AudioOutput::open() {
            Ok(a) => Some(Arc::new(a)),
            Err(e) => {
                eprintln!("Keine Audio-Ausgabe: {e}");
                None
            }
        };
        Self { plugins, audio, player: Mutex::new(None), project: Mutex::new(None), size: Mutex::new(crate::settings::PreviewQuality::Half.size()), geometry: SharedGeometry::default() }
    }

    pub fn set_quality(&self, q: crate::settings::PreviewQuality) {
        *self.size.lock().unwrap() = q.size();
    }

    /// Zeigt eine geänderte Timeline: Projekt austauschen und aktuelles Bild neu berechnen.
    /// Der Player läuft dabei weiter (kein Neuaufbau, keine neuen Decoder).
    pub fn update(&self, project: Project) {
        let guard = self.player.lock().unwrap();
        let shared = self.project.lock().unwrap().clone();
        match (guard.as_ref(), shared) {
            (Some(p), Some(shared)) => {
                let duration = project.timeline.duration();
                *shared.write().unwrap() = Arc::new(project);
                p.set_duration(duration);
                p.seek(p.position().min(duration));
            }
            _ => {
                drop(guard);
                self.reload(project);
            }
        }
    }

    /// Baut den Player neu auf (neues Projekt geöffnet). Position und Abspielzustand bleiben.
    pub fn reload(&self, project: Project) {
        let mut guard = self.player.lock().unwrap();
        let (pos, playing) = guard.as_ref().map_or((Time::ZERO, false), |p| (p.position(), p.is_playing()));
        guard.take(); // erst alten Player beenden (gibt die Audio-Ausgabe frei)
        let pos = pos.min(project.timeline.duration());
        let shared: SharedProject = Arc::new(RwLock::new(Arc::new(project)));
        *self.project.lock().unwrap() = Some(shared.clone());
        let (w, h) = *self.size.lock().unwrap();
        match timeline_player(shared, self.plugins.clone(), self.audio.clone(), w, h, pos, self.geometry.clone()) {
            Ok(p) => {
                if playing {
                    p.play();
                }
                *guard = Some(p);
            }
            Err(e) => eprintln!("Vorschau konnte nicht starten: {e}"),
        }
    }

    fn with<T>(&self, f: impl FnOnce(&Player) -> T) -> Result<T, String> {
        self.player.lock().unwrap().as_ref().map(f).ok_or_else(|| "Kein Medium geladen".into())
    }
}

#[tauri::command]
pub fn player_play(pb: State<'_, Playback>) -> Result<(), String> {
    pb.with(|p| p.play())
}

#[tauri::command]
pub fn player_pause(pb: State<'_, Playback>) -> Result<(), String> {
    pb.with(|p| p.pause())
}

#[tauri::command]
pub fn player_seek(seconds: f64, pb: State<'_, Playback>) -> Result<(), String> {
    pb.with(|p| p.seek(Time::from_seconds_f64(seconds)))
}

/// Binärantwort: [f64 Position s][u32 Flags: 1=spielt, 2=Bild][u32 Breite][u32 Höhe][u32 0][RGBA…]
/// Lage der sichtbaren Ebenen (Leinwandpixel) für die Griffe in der Vorschau.
#[tauri::command]
pub fn preview_layers(pb: State<'_, Playback>) -> FrameGeometry {
    pb.geometry.lock().unwrap().clone()
}

#[tauri::command]
pub fn player_frame(pb: State<'_, Playback>) -> Response {
    let guard = pb.player.lock().unwrap();
    let Some(p) = guard.as_ref() else {
        return Response::new(encode(0.0, 0, None));
    };
    let frame = p.current_frame();
    let flags = p.is_playing() as u32;
    Response::new(encode(p.position().as_seconds_f64(), flags, frame.as_ref()))
}

fn encode(pos: f64, mut flags: u32, frame: Option<&editor_media::decode::VideoFrame>) -> Vec<u8> {
    let len = HEADER_LEN + frame.map_or(0, |f| f.rgba.len());
    let mut out = Vec::with_capacity(len);
    out.extend_from_slice(&pos.to_le_bytes());
    if frame.is_some() {
        flags |= 2;
    }
    out.extend_from_slice(&flags.to_le_bytes());
    let (w, h) = frame.map_or((0, 0), |f| (f.width, f.height));
    out.extend_from_slice(&w.to_le_bytes());
    out.extend_from_slice(&h.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    if let Some(f) = frame {
        out.extend_from_slice(&f.rgba);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_layout() {
        let f = editor_media::decode::VideoFrame { pts: Time::ZERO, width: 2, height: 1, rgba: vec![1; 8] };
        let b = encode(1.5, 1, Some(&f));
        assert_eq!(b.len(), HEADER_LEN + 8);
        assert_eq!(f64::from_le_bytes(b[0..8].try_into().unwrap()), 1.5);
        assert_eq!(u32::from_le_bytes(b[8..12].try_into().unwrap()), 3);
        assert_eq!(u32::from_le_bytes(b[12..16].try_into().unwrap()), 2);
        assert_eq!(encode(0.0, 0, None).len(), HEADER_LEN);
    }
}
