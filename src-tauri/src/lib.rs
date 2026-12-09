//! App-Crate: nur Tauri-Befehle und Verdrahtung. Logik gehört in die `editor-*`-Crates.

mod catalog;
mod editor;
mod export;
mod playback;
mod plugins;
mod settings;

use editor_media::FfmpegInfo;
use tauri::Manager;

#[tauri::command]
fn ffmpeg_info() -> Result<FfmpegInfo, String> {
    editor_media::ffmpeg_info().map_err(|e| e.to_string())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let args: Vec<String> = std::env::args().collect();
    tauri::Builder::default()
        // Zweiter Start (z. B. Doppelklick auf ein .meldpack): Datei an das laufende Fenster geben.
        .plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            use tauri::{Emitter, Manager};
            let files = plugins::files_in_args(&argv);
            if !files.is_empty() {
                let _ = app.emit("open-files", files);
            }
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.unminimize();
                let _ = w.set_focus();
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_opener::init())
        .manage(editor::Editor::default())
        .manage(export::Exports::default())
        .manage(plugins::PendingOpen(std::sync::Mutex::new(plugins::files_in_args(&args))))
        .setup(|app| {
            let handle = app.handle().clone();
            // Katalog zuerst: setzt die vertrauten Schlüssel, bevor Plugins geprüft werden
            app.manage(catalog::Catalog::init(&handle));
            let plugins = plugins::Plugins::load(&handle);
            let settings = settings::Settings::load(&handle);
            plugins::preload_fonts();
            let playback = playback::Playback::new(plugins.registry.clone());
            playback.set_quality(settings.get().preview_quality);
            app.manage(playback);
            app.manage(settings);
            app.manage(plugins);
            app.state::<playback::Playback>().reload(app.state::<editor::Editor>().project());
            plugins::watch_dev_folder(handle.clone());
            catalog::start(handle.clone());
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
            plugins::plugin_inspect,
            plugins::plugin_install,
            plugins::plugin_uninstall,
            plugins::dev_folder_set,
            plugins::pending_files,
            settings::settings_get,
            settings::settings_set,
            catalog::catalog_get,
            catalog::catalog_refresh,
            catalog::catalog_set_location,
            catalog::catalog_set_auto_update,
            catalog::catalog_install,
            catalog::catalog_asset,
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
