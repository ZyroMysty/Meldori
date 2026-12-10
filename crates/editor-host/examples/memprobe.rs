//! Speicherverbrauch beim Abspielen messen (ohne Fenster):
//! `cargo run --release -p editor-host --example memprobe -- <video>`; FULL=1 volle Vorschau, SAVE=<datei.meld> nur Projekt speichern.
use editor_core::project::{Edit, TrackKind};
use editor_host::{Host, NoEvents, Paths};
use std::{path::PathBuf, thread::sleep, time::Duration};

#[repr(C)]
#[derive(Default)]
struct Pmc { cb: u32, faults: u32, peak_ws: usize, ws: usize, a: usize, b: usize, c: usize, d: usize, pf: usize, peak_pf: usize, private: usize }
#[link(name = "psapi")]
unsafe extern "system" { fn GetProcessMemoryInfo(h: isize, c: *mut Pmc, cb: u32) -> i32; }
#[link(name = "kernel32")]
unsafe extern "system" { fn GetCurrentProcess() -> isize; }

pub fn mem() -> (usize, usize, usize) {
    let mut m = Pmc { cb: std::mem::size_of::<Pmc>() as u32, ..Default::default() };
    unsafe { GetProcessMemoryInfo(GetCurrentProcess(), &mut m, m.cb) };
    (m.ws >> 20, m.private >> 20, m.peak_ws >> 20)
}
pub fn report(label: &str) { let (ws, p, pk) = mem(); println!("{label:<28} RAM {ws:>5} MB  privat {p:>5} MB  Spitze {pk:>5} MB"); }

fn main() {
    let file = PathBuf::from(std::env::args().nth(1).expect("Datei"));
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/mem-test");
    let _ = std::fs::remove_dir_all(&root);
    report("Start");
    let paths = Paths { data: root.join("data"), cache: root.join("cache"), builtin_plugins: if std::env::var("NOPLUG").is_ok() { root.join("none") } else { editor_host::default_builtin_plugins() } };
    let host = Host::new(paths, Box::new(NoEvents), std::env::var("AUDIO").is_ok());
    if std::env::var("BG").is_ok() { host.start_background(); }
    sleep(Duration::from_secs(2));
    report("Host bereit");
    if std::env::var("FULL").is_ok() { host.playback.set_quality(editor_host::settings::PreviewQuality::Full); }
    let r = host.import_media(vec![file]);
    let track = r.view.project.timeline.tracks.iter().find(|t| t.kind == TrackKind::Video).unwrap().id.clone();
    host.edit(&Edit::PlaceMedia { media_id: r.imported[0].clone(), track_id: track, start: editor_core::time::Time::ZERO }, None).unwrap();
    if std::env::var("FULL").is_ok() { host.playback.reload(host.project_view().project.clone()); }
    sleep(Duration::from_secs(3));
    report("Importiert + platziert");
    if std::env::var("EXTRAS").is_ok() {
        let id = r.imported[0].clone();
        let _ = host.media_thumbnail(&id); report("+ Vorschaubild");
        let _ = editor_host::overview::media_filmstrip(&host, &id); report("+ Filmstreifen");
        let _ = editor_host::overview::media_waveform(&host, &id); report("+ Wellenform");
        sleep(Duration::from_secs(2)); report("2s danach");
    }
    if let Ok(out) = std::env::var("SAVE") { host.project_save(Some(PathBuf::from(out))).unwrap(); host.shutdown(); return; }
    host.playback.play().unwrap();
    let (mut last, mut n) = (None, 0);
    let t0 = std::time::Instant::now();
    while t0.elapsed() < Duration::from_secs(8) { sleep(Duration::from_millis(4)); if let Some(f) = host.playback.frame().frame { if last != Some(f.pts) { last = Some(f.pts); n += 1; } } }
    report(&format!("Abspielen 8s ({:.0} B/s)", n as f64 / 8.0));
    host.playback.pause().unwrap();
    for i in 0..60 { host.playback.seek((i % 30) as f64 * 0.3).unwrap(); sleep(Duration::from_millis(30)); let _ = host.playback.frame(); }
    report("Nach Scrubben");
    sleep(Duration::from_secs(3));
    report("Pause 3s");
    host.shutdown();
}
