use std::path::PathBuf;

fn main() {
    copy_ffmpeg_dlls();
    tauri_build::build()
}

/// Kopiert die FFmpeg-DLLs neben die ausführbare Datei, damit `cargo run`/`tauri dev`
/// sie findet. Im Installer übernimmt das `bundle.resources` in tauri.conf.json.
fn copy_ffmpeg_dlls() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let bin = manifest.join("../third_party/ffmpeg/bin");
    println!("cargo:rerun-if-changed={}", bin.display());
    let Ok(entries) = std::fs::read_dir(&bin) else {
        println!("cargo:warning=FFmpeg fehlt in third_party/ffmpeg – bitte `npm run setup:ffmpeg` ausführen");
        return;
    };
    // OUT_DIR = target/<profil>/build/<crate>/out → drei Ebenen hoch ist target/<profil>
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let target_dir = out.ancestors().nth(3).unwrap().to_path_buf();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("dll")) {
            let dest = target_dir.join(path.file_name().unwrap());
            let _ = std::fs::copy(&path, &dest);
        }
    }
}
