//! Audio-Ausgabe über cpal.
//!
//! Decoder schieben Stereo-Samples (f32, verschachtelt L R L R …) in einen Ringpuffer,
//! der Audio-Callback holt sie heraus. Gezählt wird, wie viele Sample-Paare wirklich
//! abgespielt wurden – daraus ergibt sich die Audio-Position für die Synchronisation.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SizedSample};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

#[derive(Debug, thiserror::Error)]
pub enum AudioError {
    #[error("Kein Audio-Ausgabegerät gefunden")]
    NoDevice,
    #[error("Audio-Gerät: {0}")]
    Device(String),
}

struct Shared {
    playing: AtomicBool,
    flush: AtomicBool,
    /// Abgespielte Sample-Paare seit dem letzten `reset_played`.
    played: AtomicU64,
    shutdown: AtomicBool,
}

pub struct AudioOutput {
    shared: Arc<Shared>,
    producer: Mutex<rtrb::Producer<f32>>,
    sample_rate: u32,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl AudioOutput {
    /// Öffnet das Standard-Ausgabegerät. Der cpal-Stream lebt in einem eigenen Thread,
    /// weil er unter Windows nicht zwischen Threads verschoben werden darf.
    pub fn open() -> Result<Self, AudioError> {
        let shared = Arc::new(Shared {
            playing: AtomicBool::new(false),
            flush: AtomicBool::new(false),
            played: AtomicU64::new(0),
            shutdown: AtomicBool::new(false),
        });
        let (tx, rx) = mpsc::channel();
        let thread_shared = shared.clone();
        let thread = std::thread::Builder::new()
            .name("audio-output".into())
            .spawn(move || {
                let stream = match build_stream(thread_shared.clone()) {
                    Ok((stream, rate, producer)) => {
                        let _ = tx.send(Ok((rate, producer)));
                        stream
                    }
                    Err(e) => {
                        let _ = tx.send(Err(e));
                        return;
                    }
                };
                while !thread_shared.shutdown.load(Ordering::Relaxed) {
                    std::thread::park_timeout(Duration::from_millis(200));
                }
                drop(stream);
            })
            .map_err(|e| AudioError::Device(e.to_string()))?;
        let (sample_rate, producer) = rx.recv().map_err(|e| AudioError::Device(e.to_string()))??;
        Ok(Self { shared, producer: Mutex::new(producer), sample_rate, thread: Some(thread) })
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Schiebt so viele Samples wie Platz ist; gibt die Anzahl zurück (immer gerade).
    pub fn push(&self, samples: &[f32]) -> usize {
        let mut p = self.producer.lock().unwrap();
        let n = p.slots().min(samples.len()) & !1;
        if n == 0 {
            return 0;
        }
        let mut chunk = p.write_chunk_uninit(n).expect("Platz wurde geprüft");
        let (a, b) = chunk.as_mut_slices();
        for (dst, src) in a.iter_mut().chain(b.iter_mut()).zip(samples) {
            dst.write(*src);
        }
        unsafe { chunk.commit_all() };
        n
    }

    /// Freier Platz im Puffer (in Samples).
    pub fn free(&self) -> usize {
        self.producer.lock().unwrap().slots()
    }

    pub fn set_playing(&self, playing: bool) {
        self.shared.playing.store(playing, Ordering::Relaxed);
    }

    /// Leert den Puffer (z. B. beim Suchen). Wartet, bis der Callback ihn geleert hat.
    pub fn flush(&self) {
        self.shared.flush.store(true, Ordering::Release);
        let start = Instant::now();
        while self.shared.flush.load(Ordering::Acquire) && start.elapsed() < Duration::from_millis(250) {
            std::thread::sleep(Duration::from_millis(2));
        }
        self.shared.played.store(0, Ordering::Relaxed);
    }

    /// Abgespielte Sample-Paare seit dem letzten `flush`.
    pub fn played_frames(&self) -> u64 {
        self.shared.played.load(Ordering::Relaxed)
    }
}

impl Drop for AudioOutput {
    fn drop(&mut self) {
        self.shared.shutdown.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            t.thread().unpark();
            let _ = t.join();
        }
    }
}

type Built = (cpal::Stream, u32, rtrb::Producer<f32>);

fn build_stream(shared: Arc<Shared>) -> Result<Built, AudioError> {
    let host = cpal::default_host();
    let device = host.default_output_device().ok_or(AudioError::NoDevice)?;
    let supported = device.default_output_config().map_err(|e| AudioError::Device(e.to_string()))?;
    let config = supported.config();
    let rate = config.sample_rate;
    // 1 Sekunde Puffer (Stereo)
    let (producer, consumer) = rtrb::RingBuffer::new(rate as usize * 2);
    let stream = match supported.sample_format() {
        cpal::SampleFormat::F32 => make_stream::<f32>(&device, config, shared, consumer),
        cpal::SampleFormat::I16 => make_stream::<i16>(&device, config, shared, consumer),
        cpal::SampleFormat::U16 => make_stream::<u16>(&device, config, shared, consumer),
        cpal::SampleFormat::I32 => make_stream::<i32>(&device, config, shared, consumer),
        other => return Err(AudioError::Device(format!("Sample-Format {other:?} nicht unterstützt"))),
    }?;
    stream.play().map_err(|e| AudioError::Device(e.to_string()))?;
    Ok((stream, rate, producer))
}

fn make_stream<T>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    shared: Arc<Shared>,
    mut consumer: rtrb::Consumer<f32>,
) -> Result<cpal::Stream, AudioError>
where
    T: SizedSample + FromSample<f32>,
{
    let channels = config.channels as usize;
    device
        .build_output_stream::<T, _, _>(
            config,
            move |out: &mut [T], _| {
                if shared.flush.load(Ordering::Acquire) {
                    let n = consumer.slots();
                    if let Ok(c) = consumer.read_chunk(n) {
                        c.commit_all();
                    }
                    shared.flush.store(false, Ordering::Release);
                }
                let playing = shared.playing.load(Ordering::Relaxed);
                let mut played = 0u64;
                for frame in out.chunks_mut(channels) {
                    let (l, r) = if playing && consumer.slots() >= 2 {
                        played += 1;
                        (consumer.pop().unwrap_or(0.0), consumer.pop().unwrap_or(0.0))
                    } else {
                        (0.0, 0.0)
                    };
                    map_stereo(l, r, frame);
                }
                shared.played.fetch_add(played, Ordering::Relaxed);
            },
            |e| eprintln!("Audio-Fehler: {e}"),
            None,
        )
        .map_err(|e| AudioError::Device(e.to_string()))
}

/// Verteilt ein Stereo-Paar auf die Kanäle des Geräts (Mono: Mittelwert, weitere Kanäle: still).
fn map_stereo<T: SizedSample + FromSample<f32>>(l: f32, r: f32, frame: &mut [T]) {
    match frame.len() {
        1 => frame[0] = T::from_sample((l + r) * 0.5),
        _ => {
            for (i, s) in frame.iter_mut().enumerate() {
                *s = T::from_sample(match i {
                    0 => l,
                    1 => r,
                    _ => 0.0,
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_stereo_to_device_channels() {
        let mut mono = [0.0f32];
        map_stereo(1.0, 0.0, &mut mono);
        assert_eq!(mono, [0.5]);
        let mut surround = [9.0f32; 6];
        map_stereo(0.25, -0.25, &mut surround);
        assert_eq!(surround, [0.25, -0.25, 0.0, 0.0, 0.0, 0.0]);
        let mut pcm = [0i16; 2];
        map_stereo(1.0, -1.0, &mut pcm);
        assert_eq!(pcm, [i16::MAX, i16::MIN]);
    }

    /// Nur lokal: braucht ein echtes Ausgabegerät (`cargo test -- --ignored`).
    #[test]
    #[ignore]
    fn plays_and_counts_frames() {
        let out = AudioOutput::open().unwrap();
        let rate = out.sample_rate();
        let silence = vec![0.0f32; rate as usize]; // 0,5 s
        assert_eq!(out.push(&silence), silence.len());
        out.set_playing(true);
        std::thread::sleep(Duration::from_millis(300));
        let played = out.played_frames();
        assert!(played > rate as u64 / 10 && played <= rate as u64 / 2, "{played}");
        out.flush();
        assert_eq!(out.played_frames(), 0);
    }
}
