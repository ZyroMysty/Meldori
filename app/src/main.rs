//! Meldori – native Oberfläche (egui, ohne WebView). Der App-Zustand liegt in `editor-host`.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod automatik;
mod dialogs;
mod i18n;
mod inspector;
mod instance;
mod library;
mod menu;
mod mixer;
mod curve;
mod overview;
mod plugins_ui;
mod preview;
mod subtitles;
mod theme;
mod timeline;
mod updater;
mod widgets;

use editor_host::{Events, Host, Paths};
use std::sync::Mutex;
use std::sync::mpsc::Sender;

/// Meldungen aus Hintergrundaufgaben → Oberfläche (und neu zeichnen lassen).
struct ChannelEvents {
    tx: Mutex<Sender<(String, serde_json::Value)>>,
    ctx: egui::Context,
}

impl Events for ChannelEvents {
    fn emit(&self, name: &str, payload: serde_json::Value) {
        let _ = self.tx.lock().unwrap().send((name.to_string(), payload));
        self.ctx.request_repaint();
    }
}

fn icon() -> Option<egui::IconData> {
    let img = image::load_from_memory(include_bytes!("../icons/128x128.png"))
        .ok()?
        .to_rgba8();
    Some(egui::IconData {
        width: img.width(),
        height: img.height(),
        rgba: img.into_raw(),
    })
}

fn main() -> eframe::Result {
    // Gleicher Ordner wie die bisherige App (Einstellungen, Plugins, Wiederherstellung bleiben).
    // Zum Testen lässt sich ein anderer Bezeichner setzen.
    let identifier = std::env::var("MELDORI_IDENTIFIER")
        .ok()
        .or(option_env!("MELDORI_BUILD_IDENTIFIER").map(String::from))
        .unwrap_or_else(|| "com.meldori.app".into());
    let paths = Paths::for_identifier(&identifier).expect("Kein Benutzerordner (APPDATA)");
    let _ = std::fs::create_dir_all(&paths.data);
    editor_host::install_crash_log(&paths.data.join("crash.log"));
    let args: Vec<String> = std::env::args().collect();
    let files = editor_host::plugins::files_in_args(&args);
    if instance::already_running(&identifier, &paths.data, &files) {
        return Ok(());
    }

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Meldori")
        .with_inner_size([1400.0, 860.0])
        .with_min_inner_size([1000.0, 640.0])
        .with_drag_and_drop(true);
    if let Some(i) = icon() {
        viewport = viewport.with_icon(i);
    }
    let mut options = eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };
    if let eframe::egui_wgpu::WgpuSetup::CreateNew(setup) = &mut options.wgpu_options.wgpu_setup {
        // Kleine Speicherblöcke statt der großen Standard-Blöcke (spart RAM bei Upload und Rücklesen).
        let base = setup.device_descriptor.clone();
        setup.device_descriptor = std::sync::Arc::new(move |adapter| {
            let mut d = base(adapter);
            d.memory_hints = eframe::wgpu::MemoryHints::MemoryUsage;
            d
        });
    }
    eframe::run_native(
        "Meldori",
        options,
        Box::new(move |cc| {
            theme::install(&cc.egui_ctx);
            let (tx, rx) = std::sync::mpsc::channel();
            let events = ChannelEvents {
                tx: Mutex::new(tx),
                ctx: cc.egui_ctx.clone(),
            };
            if let Some(rs) = &cc.wgpu_render_state {
                // Eine GPU-Verbindung für Oberfläche und Vorschau statt zwei (spart rund 100 MB).
                editor_render::share_device(
                    rs.device.clone(),
                    rs.queue.clone(),
                    rs.adapter.get_info().name,
                );
            }
            let host = Host::new(paths, Box::new(events), true);
            *host.pending_files.lock().unwrap() = files;
            host.start_background();
            Ok(Box::new(app::MeldoriApp::new(cc, host, rx)))
        }),
    )
}
