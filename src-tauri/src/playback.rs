//! Vorschau-Wiedergabe (Phase 1: ein Medium; Stufe A = Bilder über IPC an ein Canvas).

use crate::media::MediaPool;
use editor_audio::AudioOutput;
use editor_core::time::Time;
use editor_media::player::Player;
use editor_media::probe::MediaInfo;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::State;
use tauri::ipc::Response;

/// Vorschau-Auflösung (Stufe A). Größere Quellen werden verkleinert.
const PREVIEW_W: u32 = 960;
const PREVIEW_H: u32 = 540;
/// Kopf vor den Pixeln in `player_frame`.
const HEADER_LEN: usize = 24;

pub struct Playback {
    audio: Option<Arc<AudioOutput>>,
    player: Mutex<Option<Player>>,
}

impl Playback {
    pub fn new() -> Self {
        let audio = match AudioOutput::open() {
            Ok(a) => Some(Arc::new(a)),
            Err(e) => {
                eprintln!("Keine Audio-Ausgabe: {e}");
                None
            }
        };
        Self { audio, player: Mutex::new(None) }
    }

    fn with<T>(&self, f: impl FnOnce(&Player) -> T) -> Result<T, String> {
        self.player.lock().unwrap().as_ref().map(f).ok_or_else(|| "Kein Medium geladen".into())
    }
}

#[tauri::command]
pub async fn player_load(id: String, pool: State<'_, MediaPool>, pb: State<'_, Playback>) -> Result<MediaInfo, String> {
    let asset = pool.get(&id).ok_or("Unbekanntes Medium")?;
    // Alten Player zuerst beenden (gibt die Audio-Ausgabe frei).
    pb.player.lock().unwrap().take();
    let audio = pb.audio.clone();
    let path = asset.path.clone();
    let player = tauri::async_runtime::spawn_blocking(move || {
        let p = Player::open(&path, audio, PREVIEW_W, PREVIEW_H)?;
        p.wait_frame_ready(Duration::from_secs(2));
        Ok::<_, editor_media::player::PlayerError>(p)
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())?;
    let info = asset.info.clone();
    *pb.player.lock().unwrap() = Some(player);
    Ok(info)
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
