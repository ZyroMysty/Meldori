//! App-Crate: nur Tauri-Befehle und Verdrahtung. Logik gehört in die `editor-*`-Crates.

use editor_media::FfmpegInfo;

#[tauri::command]
fn ffmpeg_info() -> Result<FfmpegInfo, String> {
    editor_media::ffmpeg_info().map_err(|e| e.to_string())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![ffmpeg_info])
        .run(tauri::generate_context!())
        .expect("Fehler beim Starten der App");
}
