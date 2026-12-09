//! App-Crate: nur Tauri-Befehle und Verdrahtung. Logik gehört in die `editor-*`-Crates.

mod media;
mod playback;

use editor_media::FfmpegInfo;

#[tauri::command]
fn ffmpeg_info() -> Result<FfmpegInfo, String> {
    editor_media::ffmpeg_info().map_err(|e| e.to_string())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(media::MediaPool::default())
        .manage(playback::Playback::new())
        .invoke_handler(tauri::generate_handler![
            ffmpeg_info,
            media::import_media,
            media::media_thumbnail,
            playback::player_load,
            playback::player_play,
            playback::player_pause,
            playback::player_seek,
            playback::player_frame,
        ])
        .run(tauri::generate_context!())
        .expect("Fehler beim Starten der App");
}
