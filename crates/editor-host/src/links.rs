//! Video-Links (YouTube u. a.) über das mitgelieferte yt-dlp: Bild und Ton getrennt laden
//! (höchstens 1080p), ohne Neukodieren zusammenführen und als Medium aufnehmen.
//! yt-dlp aktualisiert sich höchstens einmal am Tag selbst; Deno (JavaScript-Laufzeit, für YouTube
//! nötig) liegt daneben. Nur eigene oder freigegebene Videos laden.

use crate::Host;
use serde::Serialize;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

#[derive(Default)]
pub struct Links {
    cancel: Mutex<Option<Arc<AtomicBool>>>,
}

/// Ordner mit yt-dlp.exe (und deno.exe): neben dem Programm unter `tools`, beim Entwickeln third_party.
pub fn tools_dir() -> Option<PathBuf> {
    let beside = std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.join("tools")));
    let dev = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../third_party/yt-dlp");
    [beside, Some(dev)].into_iter().flatten().find(|d| d.join("yt-dlp.exe").exists())
}

/// Zielordner für geladene Videos: Videos\Meldori
pub fn download_dir() -> PathBuf {
    let home = std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    home.join("Videos").join("Meldori")
}

fn command(tools: &Path) -> Command {
    let mut c = Command::new(tools.join("yt-dlp.exe"));
    // Deno für YouTube im Suchpfad, kein Konsolenfenster
    let path = std::env::var_os("PATH").unwrap_or_default();
    let mut paths = vec![tools.to_path_buf()];
    paths.extend(std::env::split_paths(&path));
    c.env("PATH", std::env::join_paths(paths).unwrap_or(path));
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000);
    }
    c
}

/// Höchstens einmal am Tag `yt-dlp -U` (Seiten ändern sich oft); Fehler werden ignoriert.
fn self_update(host: &Host, tools: &Path) {
    let stamp = host.paths.data.join("yt-dlp-updated");
    let fresh = std::fs::metadata(&stamp).and_then(|m| m.modified()).is_ok_and(|t| SystemTime::now().duration_since(t).unwrap_or_default() < Duration::from_secs(24 * 3600));
    if fresh {
        return;
    }
    let ok = command(tools).arg("-U").stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success());
    if ok {
        let _ = std::fs::write(stamp, b"1");
    }
}

/// Fehlermeldung von yt-dlp verständlich machen
fn friendly(stderr: &str) -> String {
    let last = stderr.lines().rev().find(|l| l.contains("ERROR")).unwrap_or(stderr.lines().last().unwrap_or("")).trim();
    let l = last.to_lowercase();
    let reason = if l.contains("private") {
        "Das Video ist privat."
    } else if l.contains("country") || l.contains("geo") {
        "Das Video ist in diesem Land nicht verfügbar."
    } else if l.contains("sign in") || l.contains("age") {
        "Das Video verlangt eine Anmeldung (z. B. Altersfreigabe)."
    } else if l.contains("unable to download") || l.contains("getaddrinfo") || l.contains("timed out") {
        "Keine Verbindung – bitte Internet prüfen."
    } else if l.contains("unsupported url") {
        "Dieser Link wird nicht unterstützt."
    } else {
        ""
    };
    if reason.is_empty() { last.trim_start_matches("ERROR:").trim().to_string() } else { reason.to_string() }
}

/// Ein Format laden. Rückgabe: Pfad der Datei. `progress` bekommt 0–1.
fn fetch(tools: &Path, url: &str, format: &str, out: &str, cancel: &AtomicBool, mut progress: impl FnMut(f32)) -> Result<PathBuf, String> {
    let mut child = command(tools)
        .args(["--no-playlist", "--newline", "--windows-filenames", "--no-mtime", "--progress-template", "download:P %(progress._percent_str)s", "--print", "after_move:filepath", "-f", format, "-o", out, url])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("yt-dlp startet nicht: {e}"))?;
    let stderr = child.stderr.take().unwrap();
    let err_thread = std::thread::spawn(move || {
        let mut s = String::new();
        for l in BufReader::new(stderr).lines().map_while(Result::ok) {
            s.push_str(&l);
            s.push('\n');
        }
        s
    });
    let mut file = None;
    for line in BufReader::new(child.stdout.take().unwrap()).lines().map_while(Result::ok) {
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            return Err("abgebrochen".into());
        }
        if let Some(p) = line.strip_prefix("P ") {
            if let Ok(v) = p.trim().trim_end_matches('%').parse::<f32>() {
                progress(v / 100.0);
            }
        } else if !line.trim().is_empty() {
            file = Some(PathBuf::from(line.trim()));
        }
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    let stderr = err_thread.join().unwrap_or_default();
    if !status.success() {
        return Err(friendly(&stderr));
    }
    file.filter(|f| f.exists()).ok_or_else(|| "yt-dlp hat keine Datei geliefert".into())
}

/// Video laden (blockiert). Gibt die fertige Datei zurück.
pub fn download(host: &Host, url: &str, cancel: &AtomicBool, mut progress: impl FnMut(f32)) -> Result<PathBuf, String> {
    let url = url.trim();
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err("Bitte einen Link (https://…) angeben".into());
    }
    let tools = tools_dir().ok_or("yt-dlp fehlt in der Meldori-Installation")?;
    self_update(host, &tools);
    let dir = download_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let base = dir.join("%(title).80B [%(id)s]").display().to_string();
    // Bild (bevorzugt H.264) und Ton getrennt; Seiten ohne getrennte Spuren: eine Datei
    let video = fetch(&tools, url, "bv*[height<=1080][vcodec^=avc1]/bv*[height<=1080]/bv*", &format!("{base}.video.%(ext)s"), cancel, |p| progress(p * 0.8));
    let video = match video {
        Ok(v) => v,
        Err(e) if e.to_lowercase().contains("format") => return fetch(&tools, url, "b", &format!("{base}.%(ext)s"), cancel, &mut progress),
        Err(e) => return Err(e),
    };
    let audio = match fetch(&tools, url, "ba[ext=m4a]/ba", &format!("{base}.audio.%(ext)s"), cancel, |p| progress(0.8 + p * 0.15)) {
        Ok(a) => a,
        // kein eigener Ton: Bilddatei so übernehmen
        Err(e) if e.to_lowercase().contains("format") => return Ok(video),
        Err(e) => {
            let _ = std::fs::remove_file(&video);
            return Err(e);
        }
    };
    let name = video.file_name().and_then(|n| n.to_str()).unwrap_or("Video").split(".video.").next().unwrap_or("Video").to_string();
    let out = dir.join(format!("{name}.mkv"));
    let merged = editor_media::remux::merge(&video, &audio, &out).map_err(|e| e.to_string());
    let _ = std::fs::remove_file(&video);
    let _ = std::fs::remove_file(&audio);
    merged?;
    progress(1.0);
    Ok(out)
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct LinkDone {
    imported: Vec<String>,
    error: Option<String>,
}

impl Host {
    /// Link im Hintergrund laden und aufnehmen. Ereignisse: `link-progress` (0–1), `link-done`.
    pub fn link_start(self: &Arc<Self>, url: String) {
        let cancel = Arc::new(AtomicBool::new(false));
        *self.links.cancel.lock().unwrap() = Some(cancel.clone());
        let host = self.clone();
        std::thread::spawn(move || {
            let h2 = host.clone();
            let mut last = -1.0f32;
            let r = download(&host, &url, &cancel, |p| {
                if p - last >= 0.01 || p >= 1.0 {
                    last = p;
                    h2.emit("link-progress", p);
                }
            });
            let done = match r {
                Ok(path) => {
                    let r = host.import_media(vec![path]);
                    LinkDone { imported: r.imported, error: r.failed.first().map(|f| f.error.clone()) }
                }
                Err(e) => LinkDone { imported: vec![], error: Some(e) },
            };
            host.emit("link-done", done);
        });
    }

    pub fn link_cancel(&self) {
        if let Some(c) = self.links.cancel.lock().unwrap().as_ref() {
            c.store(true, Ordering::Relaxed);
        }
    }
}
