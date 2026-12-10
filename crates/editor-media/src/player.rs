//! Wiedergabe einer einzelnen Mediendatei (Phase 1). Später übernimmt die Timeline-Engine.
//!
//! - Video: ein Thread decodiert voraus in eine kleine Warteschlange.
//! - Audio: ein Thread füllt den Ringpuffer der Audio-Ausgabe.
//! - Uhr: läuft mit der Systemzeit und wird an die Audio-Position angeglichen, sobald
//!   beide mehr als [`MAX_DRIFT`] auseinanderliegen.
//!
//! Jede Suche erhöht eine Generationsnummer; Ergebnisse älterer Generationen werden verworfen.

use crate::decode::{AudioDecoder, VideoDecoder, VideoFrame};
use crate::probe::probe;
use crate::source::{AudioFactory, AudioSource, VideoFactory, VideoSource};
use editor_audio::AudioOutput;
use editor_core::time::{TICKS_PER_SECOND, Time};
use std::collections::VecDeque;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const VIDEO_QUEUE: usize = 8;
const MAX_DRIFT: Time = Time(TICKS_PER_SECOND / 25); // 40 ms

#[derive(Debug, thiserror::Error)]
pub enum PlayerError {
    #[error(transparent)]
    Probe(#[from] crate::probe::ProbeError),
    #[error(transparent)]
    Decode(#[from] crate::decode::DecodeError),
}

// ---------------------------------------------------------------- Uhr

#[derive(Default)]
struct Clock {
    base: Time,
    started: Option<Instant>,
}

impl Clock {
    fn now(&self) -> Time {
        match self.started {
            Some(s) => self.base + Time::from_seconds_f64(s.elapsed().as_secs_f64()),
            None => self.base,
        }
    }
    fn set(&mut self, t: Time) {
        self.base = t;
        if self.started.is_some() {
            self.started = Some(Instant::now());
        }
    }
}

// ---------------------------------------------------------------- Video-Thread

struct QueuedFrame {
    generation: u64,
    /// Ergebnis einer Suche: wird angezeigt, auch wenn sein pts knapp hinter der Uhr liegt.
    exact: bool,
    frame: VideoFrame,
}

#[derive(Default)]
struct VideoState {
    generation: u64,
    queue: VecDeque<QueuedFrame>,
    seek_to: Option<Time>,
    eof: bool,
    stop: bool,
    /// Nur beim Abspielen vorausrechnen; im Pausezustand reicht ein Bild Vorrat
    /// (jedes Bild ist bei voller Vorschau 8 MB groß).
    playing: bool,
}

struct VideoWorker {
    state: Arc<(Mutex<VideoState>, Condvar)>,
    thread: Option<JoinHandle<()>>,
}

impl VideoWorker {
    /// Öffnet den Decoder im Thread selbst (FFmpeg-Kontexte dürfen nicht zwischen Threads wandern).
    fn start(factory: VideoFactory) -> Result<Self, PlayerError> {
        let state = Arc::new((Mutex::new(VideoState::default()), Condvar::new()));
        let s = state.clone();
        let (tx, rx) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("video-decode".into())
            .spawn(move || {
                let mut dec = match factory() {
                    Ok(d) => {
                        let _ = tx.send(Ok(()));
                        d
                    }
                    Err(e) => return drop(tx.send(Err(e))),
                };
                let (lock, cv) = &*s;
                loop {
                    let mut st = lock.lock().unwrap();
                    if st.stop {
                        return;
                    }
                    let generation = st.generation;
                    if let Some(t) = st.seek_to.take() {
                        drop(st);
                        let f = dec.seek(t);
                        let mut st = lock.lock().unwrap();
                        match f {
                            Ok(Some(frame)) if st.generation == generation => {
                                st.queue.push_back(QueuedFrame { generation, exact: true, frame });
                            }
                            // Inzwischen kam die nächste Suche (z. B. beim Ziehen im Vorschaubild):
                            // das Bild trotzdem zeigen, bis das neuere fertig ist – sonst bleibt
                            // die Vorschau bei schnellen Änderungen stehen.
                            Ok(Some(frame)) if st.queue.is_empty() => {
                                let current = st.generation;
                                st.queue.push_back(QueuedFrame { generation: current, exact: true, frame });
                            }
                            Ok(None) => st.eof = true,
                            Err(e) => {
                                eprintln!("Video-Suche fehlgeschlagen: {e}");
                                st.eof = true;
                            }
                            _ => {}
                        }
                        cv.notify_all();
                        continue;
                    }
                    if st.eof || st.queue.len() >= if st.playing { VIDEO_QUEUE } else { 1 } {
                        drop(cv.wait(st).unwrap());
                        continue;
                    }
                    drop(st);
                    let f = dec.next_frame();
                    let mut st = lock.lock().unwrap();
                    if st.generation != generation {
                        continue;
                    }
                    match f {
                        Ok(Some(frame)) => st.queue.push_back(QueuedFrame { generation, exact: false, frame }),
                        Ok(None) => st.eof = true,
                        Err(e) => {
                            eprintln!("Video-Decoding fehlgeschlagen: {e}");
                            st.eof = true;
                        }
                    }
                    cv.notify_all();
                }
            })
            .expect("Thread konnte nicht starten");
        rx.recv().expect("Video-Thread beendet")?;
        Ok(Self { state, thread: Some(thread) })
    }

    fn set_playing(&self, playing: bool) {
        let (lock, cv) = &*self.state;
        lock.lock().unwrap().playing = playing;
        cv.notify_all();
    }

    fn seek(&self, t: Time) {
        let (lock, cv) = &*self.state;
        let mut st = lock.lock().unwrap();
        st.generation += 1;
        st.queue.clear();
        st.seek_to = Some(t);
        st.eof = false;
        cv.notify_all();
    }

    /// Nimmt das Bild, das zum Zeitpunkt `t` fällig ist (ältere werden übersprungen).
    fn take_due(&self, t: Time) -> Option<VideoFrame> {
        let (lock, cv) = &*self.state;
        let mut st = lock.lock().unwrap();
        let generation = st.generation;
        st.queue.retain(|q| q.generation == generation);
        while st.queue.len() >= 2 && st.queue[1].frame.pts <= t {
            st.queue.pop_front();
        }
        let due = st.queue.front().is_some_and(|q| q.exact || q.frame.pts <= t);
        let frame = if due { st.queue.pop_front().map(|q| q.frame) } else { None };
        cv.notify_all();
        frame
    }

    /// Wartet (für Tests/Standbild), bis das Suchergebnis da ist.
    fn wait_ready(&self, timeout: Duration) {
        let (lock, cv) = &*self.state;
        let st = lock.lock().unwrap();
        let _ = cv.wait_timeout_while(st, timeout, |s| s.queue.is_empty() && !s.eof);
    }
}

impl Drop for VideoWorker {
    fn drop(&mut self) {
        {
            let (lock, cv) = &*self.state;
            lock.lock().unwrap().stop = true;
            cv.notify_all();
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

// ---------------------------------------------------------------- Audio-Thread

#[derive(Default)]
struct AudioState {
    generation: u64,
    seek_to: Option<Time>,
    stop: bool,
}

struct AudioWorker {
    out: Arc<AudioOutput>,
    state: Arc<(Mutex<AudioState>, Condvar)>,
    /// Generation, für die der Ausgabepuffer bereits geleert und neu gefüllt wird.
    synced: Arc<AtomicU64>,
    thread: Option<JoinHandle<()>>,
}

impl AudioWorker {
    fn start(factory: AudioFactory, out: Arc<AudioOutput>) -> Result<Self, PlayerError> {
        let state = Arc::new((Mutex::new(AudioState::default()), Condvar::new()));
        let synced = Arc::new(AtomicU64::new(u64::MAX));
        let (s, o, sy) = (state.clone(), out.clone(), synced.clone());
        let (tx, rx) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("audio-decode".into())
            .spawn(move || {
                let mut dec = match factory(o.sample_rate()) {
                    Ok(d) => {
                        let _ = tx.send(Ok(()));
                        d
                    }
                    Err(e) => return drop(tx.send(Err(e))),
                };
                let (lock, cv) = &*s;
                let mut pending: Vec<f32> = Vec::new();
                let mut offset = 0;
                let mut eof = false;
                loop {
                    let mut st = lock.lock().unwrap();
                    if st.stop {
                        return;
                    }
                    if let Some(t) = st.seek_to.take() {
                        let generation = st.generation;
                        drop(st);
                        o.flush();
                        pending.clear();
                        offset = 0;
                        eof = dec.seek(t).is_err();
                        sy.store(generation, Ordering::Release);
                        continue;
                    }
                    if offset >= pending.len() && eof {
                        drop(cv.wait_timeout(st, Duration::from_millis(50)).unwrap());
                        continue;
                    }
                    drop(st);
                    if offset >= pending.len() {
                        match dec.next_chunk() {
                            Ok(Some(c)) => {
                                pending = c.samples;
                                offset = 0;
                            }
                            _ => eof = true,
                        }
                        continue;
                    }
                    offset += o.push(&pending[offset..]);
                    if offset < pending.len() {
                        // Puffer voll: kurz warten (oder bis eine Suche kommt).
                        let st = lock.lock().unwrap();
                        if st.seek_to.is_none() && !st.stop {
                            drop(cv.wait_timeout(st, Duration::from_millis(10)).unwrap());
                        }
                    }
                }
            })
            .expect("Thread konnte nicht starten");
        rx.recv().expect("Audio-Thread beendet")?;
        Ok(Self { out, state, synced, thread: Some(thread) })
    }

    fn seek(&self, t: Time) -> u64 {
        let (lock, cv) = &*self.state;
        let mut st = lock.lock().unwrap();
        st.generation += 1;
        st.seek_to = Some(t);
        cv.notify_all();
        st.generation
    }
}

impl Drop for AudioWorker {
    fn drop(&mut self) {
        {
            let (lock, cv) = &*self.state;
            lock.lock().unwrap().stop = true;
            cv.notify_all();
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        self.out.set_playing(false);
        self.out.flush();
    }
}

// ---------------------------------------------------------------- Player

pub struct Player {
    duration: std::sync::atomic::AtomicI64,
    clock: Mutex<Clock>,
    video: Option<VideoWorker>,
    audio: Option<AudioWorker>,
    /// (Startzeit der Audio-Position, Generation der letzten Suche)
    audio_base: Mutex<(Time, u64)>,
}

impl Player {
    /// Spielt eine einzelne Datei. Ohne `audio_out` läuft die Wiedergabe stumm (z. B. in Tests).
    pub fn open(path: &Path, audio_out: Option<Arc<AudioOutput>>, max_w: u32, max_h: u32) -> Result<Self, PlayerError> {
        let info = probe(path)?;
        let video: Option<VideoFactory> = info.video.as_ref().map(|_| {
            let path = path.to_path_buf();
            Box::new(move || Ok(Box::new(VideoDecoder::open_with_threads(&path, max_w, max_h, crate::decode::PREVIEW_THREADS)?) as Box<dyn VideoSource>)) as VideoFactory
        });
        let audio: Option<AudioFactory> = info.audio.as_ref().map(|_| {
            let path = path.to_path_buf();
            Box::new(move |rate| Ok(Box::new(AudioDecoder::open(&path, rate)?) as Box<dyn AudioSource>)) as AudioFactory
        });
        Self::from_sources(info.duration, video, audio, audio_out, Time::ZERO)
    }

    /// Spielt beliebige Quellen (z. B. die Timeline) ab Position `start`.
    pub fn from_sources(
        duration: Time,
        video: Option<VideoFactory>,
        audio: Option<AudioFactory>,
        audio_out: Option<Arc<AudioOutput>>,
        start: Time,
    ) -> Result<Self, PlayerError> {
        let video = video.map(VideoWorker::start).transpose()?;
        let audio = match (audio, audio_out) {
            (Some(f), Some(out)) => Some(AudioWorker::start(f, out)?),
            _ => None,
        };
        let player = Self { duration: std::sync::atomic::AtomicI64::new(duration.0), clock: Mutex::new(Clock::default()), video, audio, audio_base: Mutex::new((Time::ZERO, 0)) };
        player.seek(start);
        Ok(player)
    }

    pub fn duration(&self) -> Time {
        Time(self.duration.load(Ordering::Relaxed))
    }

    /// Neue Gesamtlänge (z. B. nach einer Bearbeitung der Timeline).
    pub fn set_duration(&self, d: Time) {
        self.duration.store(d.0, Ordering::Relaxed);
    }

    pub fn is_playing(&self) -> bool {
        self.clock.lock().unwrap().started.is_some()
    }

    pub fn play(&self) {
        if self.position() >= self.duration() {
            self.seek(Time::ZERO);
        }
        let mut c = self.clock.lock().unwrap();
        if c.started.is_none() {
            c.started = Some(Instant::now());
        }
        if let Some(a) = &self.audio {
            a.out.set_playing(true);
        }
        if let Some(v) = &self.video {
            v.set_playing(true);
        }
    }

    pub fn pause(&self) {
        let mut c = self.clock.lock().unwrap();
        c.base = c.now();
        c.started = None;
        if let Some(a) = &self.audio {
            a.out.set_playing(false);
        }
        if let Some(v) = &self.video {
            v.set_playing(false);
        }
    }

    pub fn seek(&self, t: Time) {
        let t = t.max(Time::ZERO).min(self.duration());
        self.clock.lock().unwrap().set(t);
        if let Some(v) = &self.video {
            v.seek(t);
        }
        if let Some(a) = &self.audio {
            let generation = a.seek(t);
            *self.audio_base.lock().unwrap() = (t, generation);
        }
    }

    /// Aktuelle Wiedergabeposition. Hält am Ende an.
    pub fn position(&self) -> Time {
        let mut c = self.clock.lock().unwrap();
        self.correct_drift(&mut c);
        let t = c.now();
        if t >= self.duration() && c.started.is_some() {
            c.base = self.duration();
            c.started = None;
            if let Some(a) = &self.audio {
                a.out.set_playing(false);
            }
        }
        c.now().min(self.duration())
    }

    fn correct_drift(&self, c: &mut Clock) {
        let (Some(a), Some(_)) = (&self.audio, c.started) else { return };
        let (base, generation) = *self.audio_base.lock().unwrap();
        let played = a.out.played_frames();
        if a.synced.load(Ordering::Acquire) != generation || played == 0 {
            return;
        }
        let audio_pos = base + Time(played as i64 * TICKS_PER_SECOND / a.out.sample_rate() as i64);
        let wall = c.now();
        if (audio_pos - wall).0.abs() > MAX_DRIFT.0 {
            c.set(audio_pos);
        }
    }

    /// Neues Bild, falls eines fällig ist (sonst bleibt das zuletzt gezeigte stehen).
    pub fn current_frame(&self) -> Option<VideoFrame> {
        let t = self.position();
        self.video.as_ref()?.take_due(t)
    }

    /// Wartet, bis nach einer Suche das Standbild bereitliegt (höchstens `timeout`).
    pub fn wait_frame_ready(&self, timeout: Duration) {
        if let Some(v) = &self.video {
            v.wait_ready(timeout);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_media;
    use editor_core::time::FrameRate;

    const H264: &str = "h264_1080p30_aac.mp4";

    #[test]
    fn plays_frames_in_order_in_real_time() {
        let p = Player::open(&test_media(H264), None, 960, 540).unwrap();
        p.wait_frame_ready(Duration::from_secs(2));
        let first = p.current_frame().expect("Standbild nach dem Öffnen");
        assert_eq!(first.pts, Time::ZERO);
        p.play();
        let start = Instant::now();
        let mut frames = vec![];
        while start.elapsed() < Duration::from_millis(500) {
            if let Some(f) = p.current_frame() {
                frames.push(f.pts);
            }
            std::thread::sleep(Duration::from_millis(4));
        }
        p.pause();
        assert!(frames.windows(2).all(|w| w[0] < w[1]), "Reihenfolge: {frames:?}");
        // 0,5 s bei 30 fps ≈ 15 Bilder; Debug-Build darf ein paar auslassen.
        assert!((10..=16).contains(&frames.len()), "{} Bilder", frames.len());
        let pos = p.position().as_seconds_f64();
        assert!((0.45..0.6).contains(&pos), "Position {pos}");
    }

    #[test]
    fn pause_freezes_position() {
        let p = Player::open(&test_media(H264), None, 480, 270).unwrap();
        p.play();
        std::thread::sleep(Duration::from_millis(100));
        p.pause();
        let a = p.position();
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(p.position(), a);
        assert!(!p.is_playing());
    }

    #[test]
    fn seek_while_paused_shows_exact_frame() {
        let rate = FrameRate::new(30, 1);
        let p = Player::open(&test_media(H264), None, 480, 270).unwrap();
        for target in [4.5, 8.01, 0.5] {
            let t = Time::from_seconds_f64(target);
            p.seek(t);
            p.wait_frame_ready(Duration::from_secs(2));
            let f = p.current_frame().expect("Bild nach Suche");
            assert_eq!(rate.time_to_frame(f.pts), rate.time_to_frame(t));
            assert!(p.current_frame().is_none(), "kein zweites Bild im Stillstand");
        }
    }

    #[test]
    fn stops_at_end() {
        let p = Player::open(&test_media("vp9_720p2997_noaudio.webm"), None, 480, 270).unwrap();
        p.seek(Time::from_seconds_f64(4.9));
        p.play();
        std::thread::sleep(Duration::from_millis(300));
        assert!(!p.is_playing() || p.position() >= p.duration());
        assert_eq!(p.position(), p.duration());
    }

    /// Nur lokal mit Soundkarte: Ton und Bild bleiben synchron.
    #[test]
    #[ignore]
    fn audio_keeps_clock_in_sync() {
        let out = Arc::new(AudioOutput::open().unwrap());
        let p = Player::open(&test_media(H264), Some(out.clone()), 480, 270).unwrap();
        p.play();
        std::thread::sleep(Duration::from_millis(1500));
        let pos = p.position().as_seconds_f64();
        let audio = out.played_frames() as f64 / out.sample_rate() as f64;
        assert!((pos - audio).abs() < 0.1, "Uhr {pos} s, Audio {audio} s");
    }
}
