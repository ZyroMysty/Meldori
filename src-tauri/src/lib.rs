//! App-Crate: nur Tauri-Befehle und Verdrahtung. Logik gehört in die `editor-*`-Crates.

mod editor;
mod export;
mod playback;
mod plugins;

use editor_media::FfmpegInfo;
use tauri::Manager;

#[tauri::command]
fn ffmpeg_info() -> Result<FfmpegInfo, String> {
    editor_media::ffmpeg_info().map_err(|e| e.to_string())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .manage(editor::Editor::default())
        .manage(export::Exports::default())
        .setup(|app| {
            let handle = app.handle().clone();
            let plugins = plugins::Plugins::load(&handle);
            plugins::preload_fonts();
            app.manage(playback::Playback::new(plugins.registry.clone()));
            app.manage(plugins);
            app.state::<playback::Playback>().reload(app.state::<editor::Editor>().project());
            editor::start_autosave(handle);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            ffmpeg_info,
            editor::project_get,
            editor::import_media,
            editor::edit,
            editor::undo,
            editor::redo,
            editor::project_new,
            editor::project_open,
            editor::project_save,
            editor::recovery_available,
            editor::recovery_restore,
            editor::recovery_discard,
            editor::media_thumbnail,
            plugins::plugins_list,
            plugins::app_ready,
            plugins::fonts_list,
            export::export_start,
            export::export_cancel,
            export::export_frame_png,
            editor::project_set_format,
            playback::player_play,
            playback::player_pause,
            playback::player_seek,
            playback::player_frame,
        ])
        .build(tauri::generate_context!())
        .expect("Fehler beim Starten der App")
        .run(|app, event| {
            // Normales Beenden: keine Wiederherstellung nötig.
            if let tauri::RunEvent::Exit = event {
                editor::clear_autosave(app);
                app.state::<plugins::Plugins>().clear_lock();
            }
        });
}
