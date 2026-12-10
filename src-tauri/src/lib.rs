//! App-Crate: nur Tauri-Befehle und Verdrahtung. Logik gehört in die `editor-*`-Crates.

mod audiotools;
mod catalog;
mod editor;
mod export;
mod overview;
mod reverse;
mod playback;
mod plugins;
mod settings;
mod subtitles;

use editor_media::FfmpegInfo;
use tauri::Manager;

#[tauri::command]
fn ffmpeg_info() -> Result<FfmpegInfo, String> {
    editor_media::ffmpeg_info().map_err(|e| e.to_string())
}

/// Schreibt Abstürze (Rust-Panics, auch in Hintergrund-Threads) mit Ablauf in `crash.log`.
/// Die Datei bleibt klein: über 1 MB wird sie neu begonnen.
fn install_crash_log(path: std::path::PathBuf) {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        use std::io::Write;
        if std::fs::metadata(&path).is_ok_and(|m| m.len() > 1024 * 1024) {
            let _ = std::fs::remove_file(&path);
        }
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
            let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
            let thread = std::thread::current().name().unwrap_or("?").to_string();
            let version = env!("CARGO_PKG_VERSION");
            let trace = std::backtrace::Backtrace::force_capture();
            let _ = writeln!(f, "--- Meldori {version} · Unix-Zeit {secs} · Thread „{thread}“\n{info}\n{trace}");
        }
        default(info);
    }));
}

/// Ordner mit dem Absturzprotokoll (für „Über Meldori“).
#[tauri::command]
fn crash_log_path(app: tauri::AppHandle) -> Option<String> {
    let p = app.path().app_data_dir().ok()?.join("crash.log");
    p.exists().then(|| p.to_string_lossy().into_owned())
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
        .manage(subtitles::Subtitles::default())
        .manage(plugins::PendingOpen(std::sync::Mutex::new(plugins::files_in_args(&args))))
        .setup(|app| {
            let handle = app.handle().clone();
            if let Ok(dir) = app.path().app_data_dir() {
                let _ = std::fs::create_dir_all(&dir);
                install_crash_log(dir.join("crash.log"));
            }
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
            crash_log_path,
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
            editor::media_remove,
            overview::media_filmstrip,
            overview::media_waveform,
            reverse::clip_reverse,
            audiotools::clips_loudness,
            subtitles::subtitles_start,
            subtitles::subtitles_cancel,
            subtitles::subtitles_srt,
            subtitles::model_download,
            subtitles::model_cancel,
            playback::player_play,
            playback::player_pause,
            playback::player_seek,
            playback::player_frame,
            playback::preview_layers,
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
