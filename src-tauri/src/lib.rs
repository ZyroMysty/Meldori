//! Tauri-Oberfläche: nur dünne Befehle auf [`editor_host::Host`]. Logik gehört in die
//! `editor-*`-Crates (App-Zustand in `editor-host`).

use editor_core::project::Edit;
use editor_export::ExportSettings;
use editor_host::catalog::CatalogView;
use editor_host::plugins::{self, InstallPreview, PluginList};
use editor_host::settings::AppSettings;
use editor_host::{Events, Host, ImportResult, Paths, ProjectView};
use editor_media::timeline::FrameGeometry;
use editor_plugins::pack::PackInfo;
use std::path::PathBuf;
use std::sync::Arc;
use tauri::ipc::Response;
use tauri::{AppHandle, Emitter, Manager, State};

type H<'a> = State<'a, Arc<Host>>;

struct TauriEvents(AppHandle);
impl Events for TauriEvents {
    fn emit(&self, name: &str, payload: serde_json::Value) {
        let _ = self.0.emit(name, payload);
    }
}

/// Blockierende Arbeit außerhalb des Oberflächen-Threads.
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(|e| e.to_string())?
}

#[tauri::command]
fn ffmpeg_info() -> Result<editor_host::FfmpegInfo, String> {
    editor_host::ffmpeg_info()
}

/// Ordner mit dem Absturzprotokoll (für „Über Meldori“).
#[tauri::command]
fn crash_log_path(host: H) -> Option<String> {
    let p = host.crash_log();
    p.exists().then(|| p.to_string_lossy().into_owned())
}

// ---------------------------------------------------------------- Projekt

#[tauri::command]
fn project_get(host: H) -> ProjectView {
    host.project_view()
}
#[tauri::command]
async fn import_media(paths: Vec<PathBuf>, host: H<'_>) -> Result<ImportResult, String> {
    let h = host.inner().clone();
    blocking(move || Ok(h.import_media(paths))).await
}
#[tauri::command]
fn edit(edit: Edit, group: Option<String>, host: H) -> Result<ProjectView, String> {
    host.edit(&edit, group)
}
#[tauri::command]
fn undo(host: H) -> ProjectView {
    host.undo()
}
#[tauri::command]
fn redo(host: H) -> ProjectView {
    host.redo()
}
#[tauri::command]
fn project_new(host: H) -> ProjectView {
    host.project_new()
}
#[tauri::command]
fn project_open(path: PathBuf, host: H) -> Result<ProjectView, String> {
    host.project_open(path)
}
#[tauri::command]
fn project_save(path: Option<PathBuf>, host: H) -> Result<ProjectView, String> {
    host.project_save(path)
}
#[tauri::command]
fn project_set_format(width: u32, height: u32, fps_num: u32, fps_den: u32, host: H) -> Result<ProjectView, String> {
    host.project_set_format(width, height, fps_num, fps_den)
}
#[tauri::command]
fn media_remove(id: String, host: H) -> Result<ProjectView, String> {
    host.media_remove(&id)
}
#[tauri::command]
fn recovery_available(host: H) -> bool {
    host.recovery_available()
}
#[tauri::command]
fn recovery_restore(host: H) -> Result<ProjectView, String> {
    host.recovery_restore()
}
#[tauri::command]
fn recovery_discard(host: H) {
    host.recovery_discard()
}
#[tauri::command]
async fn media_thumbnail(id: String, host: H<'_>) -> Result<Response, String> {
    let h = host.inner().clone();
    blocking(move || h.media_thumbnail(&id).map(Response::new)).await
}
#[tauri::command]
async fn media_filmstrip(id: String, host: H<'_>) -> Result<Response, String> {
    let h = host.inner().clone();
    blocking(move || editor_host::overview::media_filmstrip(&h, &id).map(Response::new)).await
}
#[tauri::command]
async fn media_waveform(id: String, host: H<'_>) -> Result<Response, String> {
    let h = host.inner().clone();
    blocking(move || editor_host::overview::media_waveform(&h, &id).map(Response::new)).await
}
#[tauri::command]
fn clip_reverse(clip_id: String, host: H) -> Result<(), String> {
    editor_host::reverse::clip_reverse(&host, clip_id)
}
#[tauri::command]
async fn clips_loudness(clip_ids: Vec<String>, host: H<'_>) -> Result<Vec<editor_host::audiotools::ClipLoudness>, String> {
    let h = host.inner().clone();
    blocking(move || Ok(editor_host::audiotools::clips_loudness(&h, clip_ids))).await
}

// ---------------------------------------------------------------- Plugins

#[tauri::command]
fn plugins_list(host: H) -> PluginList {
    plugins::plugins_list(&host.plugins)
}
/// Die Oberfläche läuft: Start war erfolgreich, kein abgesicherter Modus beim nächsten Mal nötig.
#[tauri::command]
fn app_ready(host: H) {
    host.plugins.clear_lock();
}
#[tauri::command]
async fn fonts_list() -> Result<Vec<String>, String> {
    blocking(|| Ok(plugins::fonts_list())).await
}
#[tauri::command]
async fn plugin_inspect(path: PathBuf, host: H<'_>) -> Result<InstallPreview, String> {
    let h = host.inner().clone();
    blocking(move || h.plugin_inspect(&path)).await
}
#[tauri::command]
async fn plugin_install(path: PathBuf, host: H<'_>) -> Result<PackInfo, String> {
    let h = host.inner().clone();
    blocking(move || h.plugin_install(&path)).await
}
#[tauri::command]
fn plugin_uninstall(id: String, host: H) -> Result<(), String> {
    host.plugin_uninstall(&id)
}
#[tauri::command]
fn dev_folder_set(path: Option<PathBuf>, host: H) -> Result<(), String> {
    host.dev_folder_set(path)
}
#[tauri::command]
fn pending_files(host: H) -> Vec<PathBuf> {
    host.take_pending_files()
}

// ---------------------------------------------------------------- Einstellungen, Katalog

#[tauri::command]
fn settings_get(host: H) -> AppSettings {
    host.settings.get()
}
#[tauri::command]
fn settings_set(value: AppSettings, host: H) -> Result<(), String> {
    host.settings_set(value)
}
#[tauri::command]
fn catalog_get(host: H) -> CatalogView {
    host.catalog_get()
}
#[tauri::command]
async fn catalog_refresh(host: H<'_>) -> Result<(), String> {
    let h = host.inner().clone();
    blocking(move || h.catalog_refresh()).await
}
#[tauri::command]
async fn catalog_set_location(location: Option<String>, host: H<'_>) -> Result<(), String> {
    let h = host.inner().clone();
    blocking(move || h.catalog_set_location(location)).await
}
#[tauri::command]
fn catalog_set_auto_update(enabled: bool, host: H) {
    host.catalog_set_auto_update(enabled)
}
#[tauri::command]
async fn catalog_install(id: String, host: H<'_>) -> Result<PackInfo, String> {
    let h = host.inner().clone();
    blocking(move || h.catalog_install(&id)).await
}
#[tauri::command]
async fn catalog_asset(url: String, host: H<'_>) -> Result<Response, String> {
    let h = host.inner().clone();
    blocking(move || h.catalog_asset(&url).map(Response::new)).await
}

// ---------------------------------------------------------------- Export, Untertitel

#[tauri::command]
fn export_start(settings: ExportSettings, host: H) -> Result<(), String> {
    host.export_start(settings)
}
#[tauri::command]
fn export_cancel(host: H) {
    host.export_cancel()
}
#[tauri::command]
async fn export_frame_png(path: PathBuf, seconds: f64, short_side: u32, host: H<'_>) -> Result<(), String> {
    let h = host.inner().clone();
    blocking(move || h.export_frame_png(&path, seconds, short_side)).await
}
#[tauri::command]
fn subtitles_start(model_id: String, language: Option<String>, clip_ids: Vec<String>, host: H) -> Result<(), String> {
    host.subtitles_start(&model_id, language, clip_ids)
}
#[tauri::command]
fn subtitles_cancel(host: H) {
    host.subtitles_cancel()
}
#[tauri::command]
fn subtitles_srt(track_id: String, path: PathBuf, host: H) -> Result<(), String> {
    host.subtitles_srt(&track_id, path)
}
#[tauri::command]
fn model_download(id: String, host: H) -> Result<(), String> {
    host.model_download(&id)
}
#[tauri::command]
fn model_cancel(id: String, host: H) {
    host.model_cancel(&id)
}

// ---------------------------------------------------------------- Vorschau

#[tauri::command]
fn player_play(host: H) -> Result<(), String> {
    host.playback.play()
}
#[tauri::command]
fn player_pause(host: H) -> Result<(), String> {
    host.playback.pause()
}
#[tauri::command]
fn player_seek(seconds: f64, host: H) -> Result<(), String> {
    host.playback.seek(seconds)
}
#[tauri::command]
fn preview_layers(host: H) -> FrameGeometry {
    host.playback.layers()
}

/// Kopf vor den Pixeln in `player_frame`.
const HEADER_LEN: usize = 24;

/// Binärantwort: [f64 Position s][u32 Flags: 1=spielt, 2=Bild][u32 Breite][u32 Höhe][u32 0][RGBA…]
#[tauri::command]
fn player_frame(host: H) -> Response {
    let f = host.playback.frame();
    Response::new(encode(f.position, f.playing as u32, f.frame.as_ref()))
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

// ---------------------------------------------------------------- Start

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let args: Vec<String> = std::env::args().collect();
    tauri::Builder::default()
        // Zweiter Start (z. B. Doppelklick auf ein .meldpack): Datei an das laufende Fenster geben.
        .plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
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
        .setup(move |app| {
            let path = app.path();
            let builtin = path.resource_dir().map(|d| d.join("plugins-builtin")).ok().filter(|d| d.is_dir()).unwrap_or_else(editor_host::default_builtin_plugins);
            let paths = Paths { data: path.app_data_dir()?, cache: path.app_cache_dir()?, builtin_plugins: builtin };
            let _ = std::fs::create_dir_all(&paths.data);
            editor_host::install_crash_log(&paths.data.join("crash.log"));
            let host = Host::new(paths, Box::new(TauriEvents(app.handle().clone())), true);
            *host.pending_files.lock().unwrap() = plugins::files_in_args(&args);
            host.start_background();
            app.manage(host);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            ffmpeg_info,
            crash_log_path,
            project_get,
            import_media,
            edit,
            undo,
            redo,
            project_new,
            project_open,
            project_save,
            recovery_available,
            recovery_restore,
            recovery_discard,
            media_thumbnail,
            plugins_list,
            app_ready,
            fonts_list,
            plugin_inspect,
            plugin_install,
            plugin_uninstall,
            dev_folder_set,
            pending_files,
            settings_get,
            settings_set,
            catalog_get,
            catalog_refresh,
            catalog_set_location,
            catalog_set_auto_update,
            catalog_install,
            catalog_asset,
            export_start,
            export_cancel,
            export_frame_png,
            project_set_format,
            media_remove,
            media_filmstrip,
            media_waveform,
            clip_reverse,
            clips_loudness,
            subtitles_start,
            subtitles_cancel,
            subtitles_srt,
            model_download,
            model_cancel,
            player_play,
            player_pause,
            player_seek,
            player_frame,
            preview_layers,
        ])
        .build(tauri::generate_context!())
        .expect("Fehler beim Starten der App")
        .run(|app, event| {
            // Normales Beenden: keine Wiederherstellung nötig.
            if let tauri::RunEvent::Exit = event {
                app.state::<Arc<Host>>().shutdown();
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use editor_core::time::Time;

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
