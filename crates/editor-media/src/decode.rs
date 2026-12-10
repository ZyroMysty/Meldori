//! Video- und Audio-Decoder mit bildgenauem Suchen.
//!
//! Suchen: Der Demuxer springt zum Keyframe vor dem Ziel, dann wird vorwärts decodiert,
//! bis das Bild erreicht ist, das zum Zielzeitpunkt zu sehen ist.

use editor_core::time::Time;
use ffmpeg_next as ffmpeg;
use ffmpeg::format::{Pixel, Sample, sample::Type as SampleType};
use ffmpeg::util::channel_layout::ChannelLayout;
use ffmpeg::{Rational, frame, media, software};
use std::path::Path;

#[derive(Debug, thiserror::Error)]
pub enum DecodeError {
    #[error("FFmpeg: {0}")]
    Ffmpeg(#[from] ffmpeg::Error),
    #[error("Datei hat keinen {0}-Stream")]
    NoStream(&'static str),
    #[error("Bild: {0}")]
    Image(String),
}

pub type Result<T> = std::result::Result<T, DecodeError>;

/// Ein fertiges Bild als RGBA8 (ohne Zeilen-Padding).
#[derive(Clone)]
pub struct VideoFrame {
    pub pts: Time,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl std::fmt::Debug for VideoFrame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "VideoFrame({:?}, {}x{})", self.pts, self.width, self.height)
    }
}

fn ts_to_time(ts: i64, tb: Rational) -> Time {
    Time::from_timebase(ts, tb.numerator(), tb.denominator())
}

fn seek_input(ictx: &mut ffmpeg::format::context::Input, t: Time) -> Result<()> {
    // Zeitbasis von seek() ist AV_TIME_BASE (Mikrosekunden).
    let us = (t.as_seconds_f64().max(0.0) * ffmpeg::ffi::AV_TIME_BASE as f64) as i64;
    ictx.seek(us, ..us + 1)?;
    Ok(())
}

/// Liest Pakete eines Streams und füttert einen Decoder. Gemeinsam für Video und Audio.
struct PacketPump {
    ictx: ffmpeg::format::context::Input,
    stream_index: usize,
    time_base: Rational,
    eof_sent: bool,
}

impl PacketPump {
    /// Gibt `false` zurück, wenn die Datei zu Ende ist (EOF wurde an den Decoder gesendet).
    fn feed(&mut self, decoder: &mut ffmpeg::decoder::Opened) -> Result<bool> {
        if self.eof_sent {
            return Ok(false);
        }
        loop {
            let mut packet = ffmpeg::Packet::empty();
            match packet.read(&mut self.ictx) {
                Ok(()) if packet.stream() == self.stream_index => {
                    decoder.send_packet(&packet)?;
                    return Ok(true);
                }
                Ok(()) => continue,
                Err(ffmpeg::Error::Eof) => {
                    decoder.send_eof()?;
                    self.eof_sent = true;
                    return Ok(false);
                }
                Err(e) => return Err(e.into()),
            }
        }
    }
}

pub struct VideoDecoder {
    pump: PacketPump,
    decoder: ffmpeg::decoder::Video,
    scaler: Option<(software::scaling::Context, Pixel, u32, u32)>,
    max_w: u32,
    max_h: u32,
    /// Bereits decodiertes Bild, das beim nächsten `next_frame` zurückgegeben wird.
    pending: Option<frame::Video>,
}

/// Decoder-Threads für Vorschau, Vorschaubilder und Überblick: reicht für 4K mit 30 B/s
/// und spart gegenüber „alle Kerne“ mehrere hundert MB Arbeitsspeicher.
pub const PREVIEW_THREADS: usize = 4;

impl VideoDecoder {
    /// Öffnet die Datei. Bilder werden (seitenverhältnistreu) auf höchstens `max_w`×`max_h`
    /// verkleinert, nie vergrößert.
    pub fn open(path: &Path, max_w: u32, max_h: u32) -> Result<Self> {
        Self::open_with_threads(path, max_w, max_h, 0)
    }

    /// Wie `open`, mit höchstens `threads` Decoder-Threads (0 = so viele wie Kerne).
    /// Jeder Thread hält eigene Bilder in Originalgröße: für die Vorschau wenige nehmen.
    pub fn open_with_threads(path: &Path, max_w: u32, max_h: u32, threads: usize) -> Result<Self> {
        crate::init();
        let ictx = ffmpeg::format::input(path)?;
        let stream = ictx.streams().best(media::Type::Video).ok_or(DecodeError::NoStream("Video"))?;
        let stream_index = stream.index();
        let time_base = stream.time_base();
        let mut ctx = ffmpeg::codec::context::Context::from_parameters(stream.parameters())?;
        ctx.set_threading(ffmpeg::threading::Config { kind: ffmpeg::threading::Type::Frame, count: threads });
        let decoder = ctx.decoder().video()?;
        Ok(Self {
            pump: PacketPump { ictx, stream_index, time_base, eof_sent: false },
            decoder,
            scaler: None,
            max_w,
            max_h,
            pending: None,
        })
    }

    /// Nur Schlüsselbilder dekodieren (für Übersichten wie den Filmstreifen: viel schneller).
    pub fn keyframes_only(&mut self) {
        // SAFETY: Zeiger auf den eigenen, geöffneten Codec-Kontext; skip_frame ist ein einfaches Feld.
        unsafe {
            (*self.decoder.as_mut_ptr()).skip_frame = ffmpeg::ffi::AVDiscard::AVDISCARD_NONKEY;
        }
    }

    /// Größe der ausgegebenen Bilder.
    pub fn output_size(&self) -> (u32, u32) {
        fit(self.decoder.width(), self.decoder.height(), self.max_w, self.max_h)
    }

    fn decode_raw(&mut self) -> Result<Option<frame::Video>> {
        if let Some(f) = self.pending.take() {
            return Ok(Some(f));
        }
        let mut f = frame::Video::empty();
        loop {
            match self.decoder.receive_frame(&mut f) {
                Ok(()) => return Ok(Some(f)),
                Err(ffmpeg::Error::Eof) => return Ok(None),
                Err(ffmpeg::Error::Other { errno }) if errno == ffmpeg::util::error::EAGAIN => {
                    if !self.pump.feed(&mut self.decoder)? && self.pump.eof_sent {
                        // EOF gesendet: weiter receive_frame, bis der Decoder leer ist.
                        continue;
                    }
                }
                Err(e) => return Err(e.into()),
            }
        }
    }

    fn frame_time(&self, f: &frame::Video) -> Time {
        ts_to_time(f.timestamp().or(f.pts()).unwrap_or(0), self.pump.time_base)
    }

    /// Nächstes Bild in Abspielreihenfolge.
    pub fn next_frame(&mut self) -> Result<Option<VideoFrame>> {
        match self.decode_raw()? {
            Some(f) => Ok(Some(self.convert(&f)?)),
            None => Ok(None),
        }
    }

    /// Springt zu `t` und liefert das Bild, das zu diesem Zeitpunkt zu sehen ist.
    pub fn seek(&mut self, t: Time) -> Result<Option<VideoFrame>> {
        seek_input(&mut self.pump.ictx, t)?;
        self.decoder.flush();
        self.pump.eof_sent = false;
        self.pending = None;
        let mut shown: Option<frame::Video> = None;
        while let Some(f) = self.decode_raw()? {
            if self.frame_time(&f) > t && shown.is_some() {
                self.pending = Some(f);
                break;
            }
            shown = Some(f);
        }
        match shown {
            Some(f) => Ok(Some(self.convert(&f)?)),
            None => Ok(None),
        }
    }

    fn convert(&mut self, f: &frame::Video) -> Result<VideoFrame> {
        let (w, h) = fit(f.width(), f.height(), self.max_w, self.max_h);
        let needs_new = !matches!(&self.scaler, Some((_, fmt, sw, sh)) if *fmt == f.format() && *sw == f.width() && *sh == f.height());
        if needs_new {
            let ctx = software::scaling::Context::get(
                f.format(), f.width(), f.height(), Pixel::RGBA, w, h,
                software::scaling::Flags::BILINEAR,
            )?;
            self.scaler = Some((ctx, f.format(), f.width(), f.height()));
        }
        let mut out = frame::Video::empty();
        self.scaler.as_mut().unwrap().0.run(f, &mut out)?;
        let stride = out.stride(0);
        let row = w as usize * 4;
        let data = out.data(0);
        let mut rgba = Vec::with_capacity(row * h as usize);
        for y in 0..h as usize {
            rgba.extend_from_slice(&data[y * stride..y * stride + row]);
        }
        Ok(VideoFrame { pts: self.frame_time(f), width: w, height: h, rgba })
    }
}

/// Seitenverhältnistreu einpassen, nie vergrößern. Gerade Maße (für YUV-Formate).
fn fit(w: u32, h: u32, max_w: u32, max_h: u32) -> (u32, u32) {
    let scale = (max_w as f64 / w as f64).min(max_h as f64 / h as f64).min(1.0);
    let ew = ((w as f64 * scale).round() as u32).max(2) & !1;
    let eh = ((h as f64 * scale).round() as u32).max(2) & !1;
    (ew, eh)
}

/// Decodiert Audio und wandelt es in f32-Stereo (verschachtelt: L R L R …) mit fester Rate.
pub struct AudioDecoder {
    pump: PacketPump,
    decoder: ffmpeg::decoder::Audio,
    resampler: Option<software::resampling::Context>,
    out_rate: u32,
    /// Ab diesem Zeitpunkt werden Samples ausgegeben (nach dem Suchen).
    skip_until: Option<Time>,
}

fn packed_samples(out: &frame::Audio) -> Vec<f32> {
    let n = out.samples() * 2;
    out.data(0)[..n * 4]
        .chunks_exact(4)
        .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .collect()
}

/// Ein Block Audio-Samples (Stereo, verschachtelt).
#[derive(Debug, Clone)]
pub struct AudioChunk {
    pub pts: Time,
    pub samples: Vec<f32>,
}

impl AudioDecoder {
    pub fn open(path: &Path, out_rate: u32) -> Result<Self> {
        crate::init();
        let ictx = ffmpeg::format::input(path)?;
        let stream = ictx.streams().best(media::Type::Audio).ok_or(DecodeError::NoStream("Audio"))?;
        let stream_index = stream.index();
        let time_base = stream.time_base();
        let ctx = ffmpeg::codec::context::Context::from_parameters(stream.parameters())?;
        let decoder = ctx.decoder().audio()?;
        Ok(Self {
            pump: PacketPump { ictx, stream_index, time_base, eof_sent: false },
            decoder,
            resampler: None,
            out_rate,
            skip_until: None,
        })
    }

    /// Am Dateiende: Rest aus dem Resampler holen (einmalig).
    fn drain_resampler(&mut self) -> Result<Option<AudioChunk>> {
        let Some(mut r) = self.resampler.take() else { return Ok(None) };
        let mut out = frame::Audio::new(Sample::F32(SampleType::Packed), 4096, ChannelLayout::STEREO);
        out.set_rate(self.out_rate);
        r.flush(&mut out)?;
        let samples = packed_samples(&out);
        // pts ist hier nur informativ; die Wiedergabe zählt Samples.
        Ok((!samples.is_empty()).then_some(AudioChunk { pts: Time::ZERO, samples }))
    }

    pub fn seek(&mut self, t: Time) -> Result<()> {
        seek_input(&mut self.pump.ictx, t)?;
        self.decoder.flush();
        self.pump.eof_sent = false;
        self.resampler = None;
        self.skip_until = Some(t);
        Ok(())
    }

    /// Nächster Block Audio oder `None` am Dateiende.
    pub fn next_chunk(&mut self) -> Result<Option<AudioChunk>> {
        let mut f = frame::Audio::empty();
        loop {
            match self.decoder.receive_frame(&mut f) {
                Ok(()) => {
                    if let Some(chunk) = self.convert(&f)? {
                        return Ok(Some(chunk));
                    }
                }
                Err(ffmpeg::Error::Eof) => return self.drain_resampler(),
                Err(ffmpeg::Error::Other { errno }) if errno == ffmpeg::util::error::EAGAIN => {
                    self.pump.feed(&mut self.decoder)?;
                }
                Err(e) => return Err(e.into()),
            }
        }
    }

    fn convert(&mut self, f: &frame::Audio) -> Result<Option<AudioChunk>> {
        // Layout fest setzen, damit Resampler und Frame immer übereinstimmen
        // (WAV-Mono liefert z. B. ein „unspezifiziertes“ Layout).
        let mut input = f.clone();
        input.set_channel_layout(ChannelLayout::default(f.channels() as i32));
        if self.resampler.is_none() {
            self.resampler = Some(software::resampling::Context::get(
                input.format(), input.channel_layout(), input.rate(),
                Sample::F32(SampleType::Packed), ChannelLayout::STEREO, self.out_rate,
            )?);
        }
        // Ausgabe groß genug für die höhere Rate anlegen (sonst gehen Samples verloren).
        let capacity = input.samples() * self.out_rate as usize / input.rate().max(1) as usize + 256;
        let mut out = frame::Audio::new(Sample::F32(SampleType::Packed), capacity, ChannelLayout::STEREO);
        out.set_rate(self.out_rate);
        self.resampler.as_mut().unwrap().run(&input, &mut out)?;
        let mut samples = packed_samples(&out);
        let mut pts = ts_to_time(f.timestamp().or(f.pts()).unwrap_or(0), self.pump.time_base);

        if let Some(until) = self.skip_until {
            let per_sample = editor_core::time::TICKS_PER_SECOND / self.out_rate as i64;
            let end = pts + Time(per_sample * (samples.len() / 2) as i64);
            if end <= until {
                return Ok(None);
            }
            if pts < until {
                let drop = ((until.0 - pts.0) / per_sample) as usize * 2;
                samples.drain(..drop.min(samples.len()));
                pts = until;
            }
            self.skip_until = None;
        }
        Ok(Some(AudioChunk { pts, samples }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_media;
    use editor_core::time::FrameRate;
    use std::time::Instant;

    const H264: &str = "h264_1080p30_aac.mp4";

    #[test]
    fn decodes_scaled_frames_in_order() {
        let mut d = VideoDecoder::open(&test_media(H264), 960, 540).unwrap();
        assert_eq!(d.output_size(), (960, 540));
        let mut last = Time(-1);
        for _ in 0..10 {
            let f = d.next_frame().unwrap().unwrap();
            assert_eq!((f.width, f.height), (960, 540));
            assert_eq!(f.rgba.len(), 960 * 540 * 4);
            assert!(f.pts > last);
            last = f.pts;
        }
    }

    #[test]
    fn seek_is_frame_accurate_and_fast() {
        let rate = FrameRate::new(30, 1);
        let mut d = VideoDecoder::open(&test_media(H264), 960, 540).unwrap();
        // 7,95 s liegt in Bild 238 (Keyframes alle 60 Bilder → bis zu 59 Bilder vorwärts)
        for target in [7.95, 1.0, 3.99, 0.0, 9.9] {
            let t = Time::from_seconds_f64(target);
            let start = Instant::now();
            let f = d.seek(t).unwrap().unwrap();
            let ms = start.elapsed().as_millis();
            assert_eq!(rate.time_to_frame(f.pts), rate.time_to_frame(t), "Ziel {target}s");
            // Debug-Build ist langsamer; das Release-Ziel ist < 200 ms.
            assert!(ms < 1500, "Suchen nach {target}s dauerte {ms} ms");
            // Das nächste Bild folgt direkt.
            let next = d.next_frame().unwrap().unwrap();
            assert_eq!(rate.time_to_frame(next.pts), rate.time_to_frame(t) + 1);
        }
    }

    #[test]
    fn small_video_is_not_upscaled() {
        let d = VideoDecoder::open(&test_media("vp9_720p2997_noaudio.webm"), 1920, 1080).unwrap();
        assert_eq!(d.output_size(), (1280, 720));
    }

    #[test]
    fn audio_is_resampled_to_stereo_48k() {
        let mut d = AudioDecoder::open(&test_media(H264), 48_000).unwrap();
        let mut total = 0;
        while let Some(c) = d.next_chunk().unwrap() {
            total += c.samples.len() / 2;
        }
        let secs = total as f64 / 48_000.0;
        assert!((secs - 10.0).abs() < 0.1, "{secs} s");
    }

    #[test]
    fn audio_seek_starts_at_target() {
        let mut d = AudioDecoder::open(&test_media("tone_48k_mono.wav"), 48_000).unwrap();
        let t = Time::from_seconds_f64(1.5);
        d.seek(t).unwrap();
        let c = d.next_chunk().unwrap().unwrap();
        assert!((c.pts.as_seconds_f64() - 1.5).abs() < 0.001, "{:?}", c.pts);
        let mut total = c.samples.len() / 2;
        while let Some(c) = d.next_chunk().unwrap() {
            total += c.samples.len() / 2;
        }
        assert!((total as f64 / 48_000.0 - 1.5).abs() < 0.02);
    }

    #[test]
    fn fit_keeps_aspect_and_even_sizes() {
        assert_eq!(fit(1920, 1080, 960, 540), (960, 540));
        assert_eq!(fit(1080, 1920, 960, 540), (304, 540));
        assert_eq!(fit(640, 480, 960, 540), (640, 480));
    }
}
