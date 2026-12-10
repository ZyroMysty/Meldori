//! Vorschau-Wiedergabe: Player für die Timeline, aktuelles Bild, Lage der Ebenen.

use editor_audio::AudioOutput;
use editor_core::project::Project;
use editor_core::time::Time;
use editor_media::decode::VideoFrame;
use editor_media::player::Player;
use editor_media::timeline::{
    FrameGeometry, SharedGeometry, SharedPlugins, SharedProject, timeline_player,
};
use std::sync::{Arc, Mutex, RwLock};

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
    pub fn new(plugins: SharedPlugins, with_audio: bool) -> Self {
        let audio = if !with_audio {
            None
        } else {
            match AudioOutput::open() {
                Ok(a) => Some(Arc::new(a)),
                Err(e) => {
                    eprintln!("Keine Audio-Ausgabe: {e}");
                    None
                }
            }
        };
        Self {
            plugins,
            audio,
            player: Mutex::new(None),
            project: Mutex::new(None),
            size: Mutex::new(crate::settings::PreviewQuality::Half.size()),
            geometry: SharedGeometry::default(),
        }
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
        let (pos, playing) = guard
            .as_ref()
            .map_or((Time::ZERO, false), |p| (p.position(), p.is_playing()));
        guard.take(); // erst alten Player beenden (gibt die Audio-Ausgabe frei)
        let pos = pos.min(project.timeline.duration());
        let shared: SharedProject = Arc::new(RwLock::new(Arc::new(project)));
        *self.project.lock().unwrap() = Some(shared.clone());
        let (w, h) = *self.size.lock().unwrap();
        match timeline_player(
            shared,
            self.plugins.clone(),
            self.audio.clone(),
            w,
            h,
            pos,
            self.geometry.clone(),
        ) {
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
        self.player
            .lock()
            .unwrap()
            .as_ref()
            .map(f)
            .ok_or_else(|| "Kein Medium geladen".into())
    }
}

/// Momentaufnahme der Vorschau.
pub struct FrameState {
    pub position: f64,
    pub playing: bool,
    /// Neues Bild seit der letzten Abfrage (wird dabei entnommen)
    pub frame: Option<VideoFrame>,
}

impl Playback {
    pub fn play(&self) -> Result<(), String> {
        self.with(|p| p.play())
    }

    pub fn pause(&self) -> Result<(), String> {
        self.with(|p| p.pause())
    }

    pub fn seek(&self, seconds: f64) -> Result<(), String> {
        self.with(|p| p.seek(Time::from_seconds_f64(seconds)))
    }

    /// Lage der sichtbaren Ebenen (Leinwandpixel) für die Griffe in der Vorschau.
    pub fn layers(&self) -> FrameGeometry {
        self.geometry.lock().unwrap().clone()
    }

    /// Aktuelles Bild, Position und ob gerade abgespielt wird.
    pub fn frame(&self) -> FrameState {
        let guard = self.player.lock().unwrap();
        match guard.as_ref() {
            None => FrameState {
                position: 0.0,
                playing: false,
                frame: None,
            },
            Some(p) => FrameState {
                position: p.position().as_seconds_f64(),
                playing: p.is_playing(),
                frame: p.current_frame(),
            },
        }
    }
}
