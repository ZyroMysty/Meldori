//! Spracherkennung für automatische Untertitel (whisper.cpp, läuft lokal).
//!
//! Die Engine steckt in der App; die großen Modelle kommen als Plugin aus dem Katalog
//! (siehe PLAN-AUSBAU.md 4.4). Ohne Modell passiert hier nichts.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};

/// Abtastrate, die das Modell erwartet (mono).
pub const SAMPLE_RATE: u32 = 16_000;

#[derive(Debug, thiserror::Error)]
pub enum SpeechError {
    #[error("Modell konnte nicht geladen werden: {0}")]
    Model(String),
    #[error("Erkennung fehlgeschlagen: {0}")]
    Run(String),
    #[error("Abgebrochen")]
    Cancelled,
}

/// Ein erkannter Abschnitt (Sekunden relativ zum Anfang des Tons).
#[derive(Debug, Clone, PartialEq)]
pub struct Segment {
    pub start: f64,
    pub end: f64,
    pub text: String,
}

/// Ergebnis mit erkannter Sprache (z. B. „de“).
pub struct Transcript {
    pub language: String,
    pub segments: Vec<Segment>,
}

/// Erkennt Sprache in `audio` (mono, [`SAMPLE_RATE`]).
/// `language`: z. B. „de“; `None` = automatisch erkennen.
pub fn transcribe(model: &Path, audio: &[f32], language: Option<&str>, cancel: Arc<AtomicBool>, progress: impl FnMut(i32) + 'static) -> Result<Transcript, SpeechError> {
    // whisper.cpp schreibt sonst viele Zeilen auf die Konsole
    whisper_rs::install_logging_hooks();
    let ctx = WhisperContext::new_with_params(model, WhisperContextParameters::default()).map_err(|e| SpeechError::Model(e.to_string()))?;
    let mut state = ctx.create_state().map_err(|e| SpeechError::Model(e.to_string()))?;
    let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
    params.set_language(Some(language.unwrap_or("auto")));
    params.set_n_threads(std::thread::available_parallelism().map(|n| n.get().min(8) as i32).unwrap_or(4));
    params.set_print_progress(false);
    params.set_print_realtime(false);
    params.set_print_special(false);
    params.set_print_timestamps(false);
    params.set_suppress_blank(true);
    // Kurze Abschnitte passen besser als Untertitel-Zeilen
    params.set_token_timestamps(true);
    params.set_max_len(60);
    params.set_split_on_word(true);
    params.set_progress_callback_safe(progress);
    // Abbruch: eigener Rückruf. `set_abort_callback_safe` in whisper-rs 0.16 liest den
    // Rückruf mit falschem Typ zurück (doppelt verpackt) und meldet dann zufällig „abbrechen“.
    unsafe extern "C" fn should_abort(user_data: *mut std::ffi::c_void) -> bool {
        // SAFETY: zeigt auf das AtomicBool in `cancel`, das bis zum Ende von `full` lebt
        unsafe { (*(user_data as *const AtomicBool)).load(Ordering::Relaxed) }
    }
    // SAFETY: Zeiger bleibt gültig, solange `cancel` (Arc) in dieser Funktion lebt
    unsafe {
        params.set_abort_callback(Some(should_abort));
        params.set_abort_callback_user_data(Arc::as_ptr(&cancel) as *mut std::ffi::c_void);
    }
    state.full(params, audio).map_err(|e| SpeechError::Run(e.to_string()))?;
    if cancel.load(Ordering::Relaxed) {
        return Err(SpeechError::Cancelled);
    }
    let lang_id = state.full_lang_id_from_state();
    let language = whisper_rs::get_lang_str(lang_id).unwrap_or("?").to_string();
    let mut segments = vec![];
    for s in state.as_iter() {
        let text = s.to_str_lossy().map(|t| t.trim().to_string()).unwrap_or_default();
        if text.is_empty() || text.starts_with('[') || text.starts_with('(') {
            continue; // „[Musik]“, „(Lachen)“ usw.
        }
        segments.push(Segment { start: s.start_timestamp() as f64 / 100.0, end: s.end_timestamp() as f64 / 100.0, text });
    }
    Ok(Transcript { language, segments })
}

/// Zeilen für Untertitel: höchstens `max` Zeichen pro Zeile, höchstens zwei Zeilen.
pub fn wrap_lines(text: &str, max: usize) -> String {
    let mut lines: Vec<String> = vec![String::new()];
    for w in text.split_whitespace() {
        let n = lines.len();
        let cur = lines.last_mut().unwrap();
        if !cur.is_empty() && cur.chars().count() + 1 + w.chars().count() > max && n < 2 {
            lines.push(w.to_string());
        } else {
            if !cur.is_empty() {
                cur.push(' ');
            }
            cur.push_str(w);
        }
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wraps_into_two_lines() {
        assert_eq!(wrap_lines("Hallo Welt", 42), "Hallo Welt");
        let t = wrap_lines("Das ist ein etwas längerer Satz, der auf zwei Zeilen verteilt werden muss", 30);
        assert_eq!(t.lines().count(), 2);
        assert!(t.lines().next().unwrap().chars().count() <= 30);
    }
}

/// Prüfung mit echtem Modell und deutscher Sprache. Läuft nur auf Wunsch, weil das Modell groß ist:
/// `MELDORI_WHISPER_MODEL=…\ggml-small.bin cargo test -p editor-speech -- --ignored --nocapture`
#[cfg(test)]
mod real_model {
    use super::*;
    use std::path::PathBuf;

    #[test]
    #[ignore]
    fn transcribes_german_speech() {
        let model = PathBuf::from(std::env::var("MELDORI_WHISPER_MODEL").expect("MELDORI_WHISPER_MODEL setzen"));
        let wav = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../test-media/sprache_de.wav");
        let mut dec = editor_media::decode::AudioDecoder::open(&wav, SAMPLE_RATE).unwrap();
        let mut mono = vec![];
        while let Some(c) = dec.next_chunk().unwrap() {
            mono.extend(c.samples.chunks_exact(2).map(|p| (p[0] + p[1]) / 2.0));
        }
        let secs = mono.len() as f64 / SAMPLE_RATE as f64;
        let t = std::time::Instant::now();
        let r = transcribe(&model, &mono, None, Arc::new(AtomicBool::new(false)), |_| {}).unwrap();
        let took = t.elapsed().as_secs_f64();
        let text: String = r.segments.iter().map(|s| s.text.as_str()).collect::<Vec<_>>().join(" ");
        eprintln!("{secs:.0} s Ton in {took:.1} s erkannt, Sprache {}, {} Abschnitte", r.language, r.segments.len());
        for s in r.segments.iter().take(6) {
            eprintln!("  {:6.2}–{:6.2}  {}", s.start, s.end, s.text);
        }
        assert_eq!(r.language, "de");
        for word in ["Berge", "Zug", "Hütte", "Wasser", "Untertitel"] {
            assert!(text.contains(word), "„{word}“ fehlt: {text}");
        }
        assert!(r.segments.windows(2).all(|w| w[0].start <= w[1].start));
        assert!(r.segments.last().unwrap().end <= secs + 1.0);

        // Abbrechen: nach 10 % Fortschritt
        let cancel = Arc::new(AtomicBool::new(false));
        let c = cancel.clone();
        let t = std::time::Instant::now();
        let res = transcribe(&model, &mono, Some("de"), cancel, move |p| {
            if p >= 10 {
                c.store(true, Ordering::Relaxed);
            }
        });
        eprintln!("abgebrochen nach {:.1} s", t.elapsed().as_secs_f64());
        assert!(matches!(res, Err(SpeechError::Cancelled) | Err(SpeechError::Run(_))));
        assert!(t.elapsed().as_secs_f64() < took * 0.8);
    }
}
