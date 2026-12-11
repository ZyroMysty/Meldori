//! Export: Timeline in eine Datei rendern und kodieren.
//!
//! Bild und Ton kommen aus denselben Quellen wie die Vorschau ([`TimelineVideo`], [`TimelineAudio`]),
//! nur in Zielauflösung. Encoder werden der Reihe nach versucht (Hardware zuerst); einer, der sich
//! nicht öffnen lässt, wird übersprungen. Es werden nur LGPL-/BSD-Encoder verwendet (PLAN.md Abschnitt 2).

pub mod loudness;
pub mod proxy;
pub mod reverse;

use editor_core::project::Project;
use editor_core::time::{TICKS_PER_SECOND, Time};
use editor_media::decode::AudioChunk;
use editor_media::source::{AudioSource, VideoSource};
use editor_media::timeline::{SharedPlugins, TimelineAudio, TimelineVideo};
use ffmpeg_next as ffmpeg;
use ffmpeg::format::{Pixel, Sample, sample::Type as SampleType};
use ffmpeg::util::channel_layout::ChannelLayout;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};
use std::time::Instant;

pub const SAMPLE_RATE: u32 = 48_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Container {
    Mp4,
    Mov,
    Webm,
    Mp3,
    Wav,
}

impl Container {
    pub fn has_video(self) -> bool {
        matches!(self, Container::Mp4 | Container::Mov | Container::Webm)
    }
    pub fn extension(self) -> &'static str {
        match self {
            Container::Mp4 => "mp4",
            Container::Mov => "mov",
            Container::Webm => "webm",
            Container::Mp3 => "mp3",
            Container::Wav => "wav",
        }
    }
    fn audio_encoders(self) -> &'static [&'static str] {
        match self {
            Container::Mp4 | Container::Mov => &["aac"],
            Container::Webm => &["libopus"],
            Container::Mp3 => &["libmp3lame"],
            Container::Wav => &["pcm_s16le"],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum VideoCodec {
    H264,
    Hevc,
    Av1,
    Vp9,
    /// Apple ProRes (nur MOV); mit Alphakanal als ProRes 4444.
    ProRes,
}

impl VideoCodec {
    /// Encoder in Reihenfolge: Hardware (NVIDIA, Intel, AMD, Windows) zuerst, dann Software.
    fn encoders(self, hardware: bool) -> Vec<&'static str> {
        let (hw, sw): (&[&str], &[&str]) = match self {
            VideoCodec::H264 => (&["h264_nvenc", "h264_qsv", "h264_amf", "h264_mf"], &["libopenh264"]),
            VideoCodec::Hevc => (&["hevc_nvenc", "hevc_qsv", "hevc_amf", "hevc_mf"], &["libkvazaar"]),
            VideoCodec::Av1 => (&["av1_nvenc", "av1_qsv", "av1_amf"], &["libsvtav1", "librav1e", "libaom-av1"]),
            VideoCodec::Vp9 => (&["vp9_qsv"], &["libvpx-vp9"]),
            VideoCodec::ProRes => (&[], &["prores_ks"]),
        };
        if hardware { hw.iter().chain(sw).copied().collect() } else { sw.to_vec() }
    }
    /// Bitrate-Faktor gegenüber H.264 bei gleicher Qualität.
    fn efficiency(self) -> f64 {
        if self == VideoCodec::H264 { 1.0 } else { 0.6 }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Quality {
    Low,
    Medium,
    High,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportSettings {
    pub path: PathBuf,
    pub container: Container,
    pub video_codec: VideoCodec,
    pub width: u32,
    pub height: u32,
    pub quality: Quality,
    /// Hardware-Encoder versuchen
    pub hardware: bool,
    /// Nur dieser Bereich der Timeline (Start, Ende)
    #[serde(default)]
    pub range: Option<(Time, Time)>,
    /// Zum Testen: genau diese Encoder in dieser Reihenfolge versuchen
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub encoder_override: Option<Vec<String>>,
    /// Lautheit angleichen auf diesen Wert (LUFS), z. B. −14; `None` = unverändert
    #[serde(default)]
    pub loudness_target: Option<f64>,
    /// Durchsichtiger Hintergrund (nur WebM/VP9 und MOV/ProRes).
    #[serde(default)]
    pub alpha: bool,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub done: u64,
    pub total: u64,
    pub elapsed_secs: f64,
    pub eta_secs: f64,
    pub encoder: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportReport {
    pub path: PathBuf,
    pub video_encoder: Option<String>,
    pub audio_encoder: Option<String>,
    pub seconds: f64,
    pub elapsed_secs: f64,
}

#[derive(Debug, thiserror::Error)]
pub enum ExportError {
    #[error("FFmpeg: {0}")]
    Ffmpeg(#[from] ffmpeg::Error),
    #[error("Kein passender Encoder verfügbar ({0})")]
    NoEncoder(String),
    #[error("{0} passt nicht in eine {1}-Datei")]
    Incompatible(String, String),
    #[error("Die Timeline ist leer")]
    Empty,
    #[error("Export abgebrochen")]
    Cancelled,
    #[error("Bild: {0}")]
    Render(String),
}

/// Zielbitrate in Bit/s, abhängig von Auflösung, Bildrate, Codec und Qualität.
fn video_bitrate(s: &ExportSettings, fps: f64) -> usize {
    let base = match s.quality {
        Quality::Low => 4.0e6,
        Quality::Medium => 8.0e6,
        Quality::High => 16.0e6,
    };
    let pixels = (s.width * s.height) as f64 / (1920.0 * 1080.0);
    (base * pixels.max(0.1) * (fps / 30.0).clamp(0.5, 2.0) * s.video_codec.efficiency()) as usize
}

struct Output {
    octx: ffmpeg::format::context::Output,
}

enum Enc {
    Video(ffmpeg::encoder::video::Encoder),
    Audio(ffmpeg::encoder::audio::Encoder),
}

impl Enc {
    fn get(&mut self) -> &mut ffmpeg::encoder::Encoder {
        match self {
            Enc::Video(e) => &mut **e,
            Enc::Audio(e) => &mut **e,
        }
    }
}

struct Stream {
    encoder: Enc,
    index: usize,
    enc_tb: ffmpeg::Rational,
}

impl Output {
    /// Alle fertigen Pakete eines Encoders in die Datei schreiben.
    fn drain(&mut self, s: &mut Stream) -> Result<(), ExportError> {
        let st_tb = self.octx.stream(s.index).unwrap().time_base();
        let mut packet = ffmpeg::Packet::empty();
        while s.encoder.get().receive_packet(&mut packet).is_ok() {
            packet.set_stream(s.index);
            packet.rescale_ts(s.enc_tb, st_tb);
            packet.write_interleaved(&mut self.octx)?;
        }
        Ok(())
    }
}

fn global_header(octx: &ffmpeg::format::context::Output) -> bool {
    octx.format().flags().contains(ffmpeg::format::Flags::GLOBAL_HEADER)
}

fn open_video(octx: &mut ffmpeg::format::context::Output, s: &ExportSettings, fps: (i32, i32)) -> Result<(Stream, String, Pixel), ExportError> {
    let names: Vec<String> = match &s.encoder_override {
        Some(v) => v.clone(),
        None => s.video_codec.encoders(s.hardware).into_iter().map(String::from).collect(),
    };
    let fps_f = fps.0 as f64 / fps.1 as f64;
    let gh = global_header(octx);
    for name in &names {
        let Some(codec) = ffmpeg::encoder::find_by_name(name) else { continue };
        let formats: Vec<Pixel> = codec.video().ok().and_then(|v| v.formats()).map(|f| f.collect()).unwrap_or_default();
        let format = if s.alpha {
            // Nur Encoder mit Alphakanal
            match [Pixel::YUVA420P, Pixel::YUVA444P10LE].into_iter().find(|f| formats.contains(f)) {
                Some(f) => f,
                None => continue,
            }
        } else if name == "prores_ks" {
            Pixel::YUV422P10LE
        } else {
            [Pixel::YUV420P, Pixel::NV12].into_iter().find(|f| formats.contains(f)).or(formats.first().copied()).unwrap_or(Pixel::YUV420P)
        };
        let ctx = ffmpeg::codec::context::Context::new_with_codec(codec);
        let Ok(mut enc) = ctx.encoder().video() else { continue };
        let tb = ffmpeg::Rational::new(fps.1, fps.0);
        enc.set_width(s.width);
        enc.set_height(s.height);
        enc.set_format(format);
        enc.set_time_base(tb);
        enc.set_frame_rate(Some(ffmpeg::Rational::new(fps.0, fps.1)));
        enc.set_bit_rate(video_bitrate(s, fps_f));
        enc.set_max_bit_rate(video_bitrate(s, fps_f) * 2);
        enc.set_gop((fps_f * 2.0).round() as u32);
        enc.set_max_b_frames(0);
        enc.set_colorspace(ffmpeg::color::Space::SMPTE170M);
        enc.set_color_range(ffmpeg::color::Range::MPEG);
        if gh {
            enc.set_flags(ffmpeg::codec::Flags::GLOBAL_HEADER);
        }
        let mut opts = ffmpeg::Dictionary::new();
        match name.as_str() {
            n if n.ends_with("_nvenc") => opts.set("preset", "p5"),
            "libsvtav1" => opts.set("preset", "8"),
            "libvpx-vp9" => {
                opts.set("deadline", "good");
                opts.set("cpu-used", "4");
                opts.set("row-mt", "1");
            }
            "libkvazaar" => opts.set("kvazaar-params", "preset=fast"),
            "prores_ks" => opts.set("profile", if s.alpha { "4444" } else { "hq" }),
            _ => {}
        }
        match enc.open_as_with(codec, opts) {
            Ok(opened) => {
                let mut ost = octx.add_stream(codec)?;
                ost.set_parameters(&opened);
                ost.set_time_base(tb);
                let index = ost.index();
                return Ok((Stream { encoder: Enc::Video(opened), index, enc_tb: tb }, name.clone(), format));
            }
            Err(e) => eprintln!("Encoder {name} nicht verfügbar: {e}"),
        }
    }
    Err(ExportError::NoEncoder(names.join(", ")))
}

fn open_audio(octx: &mut ffmpeg::format::context::Output, container: Container) -> Result<(Stream, String, Sample, usize), ExportError> {
    let gh = global_header(octx);
    for name in container.audio_encoders() {
        let Some(codec) = ffmpeg::encoder::find_by_name(name) else { continue };
        let formats: Vec<Sample> = codec.audio().ok().and_then(|a| a.formats()).map(|f| f.collect()).unwrap_or_default();
        let preferred = [Sample::F32(SampleType::Planar), Sample::F32(SampleType::Packed), Sample::I16(SampleType::Packed), Sample::I16(SampleType::Planar)];
        let Some(format) = preferred.into_iter().find(|f| formats.contains(f)) else { continue };
        let ctx = ffmpeg::codec::context::Context::new_with_codec(codec);
        let Ok(mut enc) = ctx.encoder().audio() else { continue };
        let tb = ffmpeg::Rational::new(1, SAMPLE_RATE as i32);
        enc.set_rate(SAMPLE_RATE as i32);
        enc.set_channel_layout(ChannelLayout::STEREO);
        enc.set_format(format);
        enc.set_time_base(tb);
        enc.set_bit_rate(if container == Container::Webm { 160_000 } else { 192_000 });
        if gh {
            enc.set_flags(ffmpeg::codec::Flags::GLOBAL_HEADER);
        }
        match enc.open_as(codec) {
            Ok(opened) => {
                let frame_size = match opened.frame_size() {
                    0 => 1024,
                    n => n as usize,
                };
                let mut ost = octx.add_stream(codec)?;
                ost.set_parameters(&opened);
                ost.set_time_base(tb);
                let index = ost.index();
                return Ok((Stream { encoder: Enc::Audio(opened), index, enc_tb: tb }, name.to_string(), format, frame_size));
            }
            Err(e) => eprintln!("Audio-Encoder {name} nicht verfügbar: {e}"),
        }
    }
    Err(ExportError::NoEncoder(container.audio_encoders().join(", ")))
}

/// Füllt einen Audio-Frame aus verschachtelten Stereo-Samples im Format des Encoders.
fn audio_frame(samples: &[f32], format: Sample, pts: i64) -> ffmpeg::frame::Audio {
    let n = samples.len() / 2;
    let mut f = ffmpeg::frame::Audio::new(format, n, ChannelLayout::STEREO);
    f.set_rate(SAMPLE_RATE);
    f.set_pts(Some(pts));
    let to_i16 = |v: f32| (v.clamp(-1.0, 1.0) * 32767.0) as i16;
    match format {
        Sample::F32(SampleType::Planar) => {
            for ch in 0..2 {
                let plane = f.data_mut(ch);
                for i in 0..n {
                    plane[i * 4..i * 4 + 4].copy_from_slice(&samples[i * 2 + ch].to_le_bytes());
                }
            }
        }
        Sample::F32(SampleType::Packed) => {
            let plane = f.data_mut(0);
            for (i, v) in samples.iter().enumerate() {
                plane[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
            }
        }
        Sample::I16(SampleType::Planar) => {
            for ch in 0..2 {
                let plane = f.data_mut(ch);
                for i in 0..n {
                    plane[i * 2..i * 2 + 2].copy_from_slice(&to_i16(samples[i * 2 + ch]).to_le_bytes());
                }
            }
        }
        _ => {
            let plane = f.data_mut(0);
            for (i, v) in samples.iter().enumerate() {
                plane[i * 2..i * 2 + 2].copy_from_slice(&to_i16(*v).to_le_bytes());
            }
        }
    }
    f
}

/// Exportiert das Projekt. `progress` wird nach jedem Bild (bzw. Audioblock) aufgerufen;
/// `cancel` bricht ab und löscht die halbfertige Datei.
pub fn export(project: Arc<Project>, plugins: SharedPlugins, s: &ExportSettings, cancel: &AtomicBool, mut progress: impl FnMut(&Progress)) -> Result<ExportReport, ExportError> {
    let started = Instant::now();
    let (from, to) = s.range.unwrap_or((Time::ZERO, project.timeline.duration()));
    if to <= from {
        return Err(ExportError::Empty);
    }
    if s.container == Container::Webm && !matches!(s.video_codec, VideoCodec::Vp9 | VideoCodec::Av1) {
        return Err(ExportError::Incompatible(format!("{:?}", s.video_codec), "WebM".into()));
    }
    if s.video_codec == VideoCodec::ProRes && s.container != Container::Mov {
        return Err(ExportError::Incompatible("ProRes".into(), format!("{:?}", s.container)));
    }
    if s.alpha && !matches!((s.container, s.video_codec), (Container::Webm, VideoCodec::Vp9) | (Container::Mov, VideoCodec::ProRes)) {
        return Err(ExportError::Incompatible("Alphakanal".into(), format!("{:?}/{:?}", s.container, s.video_codec)));
    }
    if s.container == Container::Mov && s.video_codec == VideoCodec::Av1 {
        return Err(ExportError::Incompatible("AV1".into(), "MOV".into()));
    }
    let _ = editor_media::ffmpeg_info(); // FFmpeg initialisieren
    let rate = project.settings.frame_rate;
    let shared = Arc::new(RwLock::new(project.clone()));
    let mut audio_src: Box<dyn AudioSource> = Box::new(TimelineAudio::new(shared.clone(), plugins.clone(), SAMPLE_RATE));
    if let Some(target) = s.loudness_target {
        // Erster Durchgang: nur den Ton messen (schnell), dann mit passender Verstärkung kodieren
        progress(&Progress { done: 0, total: 1, elapsed_secs: 0.0, eta_secs: 0.0, encoder: "Lautstärke messen".into() });
        let mut probe = TimelineAudio::new(shared.clone(), plugins.clone(), SAMPLE_RATE);
        let measured = loudness::measure(&mut probe, from, to).map_err(|e| ExportError::Render(e.to_string()))?;
        audio_src = Box::new(loudness::Normalized::new(audio_src, loudness::gain_db(measured, target)));
    }
    let video_src: Option<Box<dyn VideoSource>> =
        s.container.has_video().then(|| {
            let mut v = TimelineVideo::with_size(shared, plugins, s.width, s.height);
            v.set_transparent(s.alpha);
            Box::new(v) as Box<dyn VideoSource>
        });
    let result = encode(video_src, audio_src, rate, s, from, to, cancel, &mut progress, started);
    if result.is_err() {
        let _ = std::fs::remove_file(&s.path);
    }
    result
}

/// Kodiert Bild- und Tonquelle von `from` bis `to` (Quellzeit) in die Zieldatei.
/// Die Quellen liefern Bilder in `s.width`×`s.height` bzw. Stereo mit [`SAMPLE_RATE`].
#[allow(clippy::too_many_arguments)]
pub(crate) fn encode(
    video_src: Option<Box<dyn VideoSource>>,
    mut audio_src: Box<dyn AudioSource>,
    rate: editor_core::time::FrameRate,
    s: &ExportSettings,
    from: Time,
    to: Time,
    cancel: &AtomicBool,
    progress: &mut impl FnMut(&Progress),
    started: Instant,
) -> Result<ExportReport, ExportError> {
    let fps = (rate.num as i32, rate.den as i32);
    let mut out = Output { octx: ffmpeg::format::output(&s.path)? };

    let video = if s.container.has_video() && video_src.is_some() { Some(open_video(&mut out.octx, s, fps)?) } else { None };
    let (mut astream, audio_name, sample_fmt, frame_size) = open_audio(&mut out.octx, s.container)?;
    out.octx.write_header()?;

    audio_src.seek(from).map_err(|e| ExportError::Render(e.to_string()))?;
    let total_samples = ((to - from).0 as i128 * SAMPLE_RATE as i128 / TICKS_PER_SECOND as i128) as i64;
    let mut audio_buf: VecDeque<f32> = VecDeque::new();
    let mut samples_sent: i64 = 0;

    // Audio bis zur Quellzeit `until` (in Samples) kodieren
    let mut pump_audio = |out: &mut Output, astream: &mut Stream, until: i64, flush: bool| -> Result<(), ExportError> {
        while samples_sent < until.min(total_samples) {
            while audio_buf.len() < frame_size * 2 {
                match audio_src.next_chunk().map_err(|e| ExportError::Render(e.to_string()))? {
                    Some(AudioChunk { samples, .. }) => audio_buf.extend(samples),
                    None => audio_buf.extend(std::iter::repeat_n(0.0, frame_size * 2)),
                }
            }
            let n = frame_size.min((total_samples - samples_sent) as usize);
            let mut chunk: Vec<f32> = audio_buf.drain(..n * 2).collect();
            // Letzter Block: auf volle Framegröße auffüllen (Encoder mit fester Größe)
            chunk.resize(frame_size * 2, 0.0);
            let frame = audio_frame(&chunk, sample_fmt, samples_sent);
            astream.encoder.get().send_frame(&frame)?;
            out.drain(astream)?;
            samples_sent += n as i64;
        }
        if flush {
            astream.encoder.get().send_eof()?;
            out.drain(astream)?;
        }
        Ok(())
    };

    let mut report = ExportReport { path: s.path.clone(), video_encoder: None, audio_encoder: Some(audio_name.clone()), seconds: (to - from).as_seconds_f64(), elapsed_secs: 0.0 };

    if let (Some((mut vstream, vname, pix)), Some(mut src)) = (video, video_src) {
        report.video_encoder = Some(vname.clone());
        let first = rate.time_to_frame(from);
        let last = rate.time_to_frame(to - Time(1)); // letztes Bild, das noch vor `to` beginnt
        let total = (last - first + 1).max(1) as u64;
        let mut scaler = ffmpeg::software::scaling::Context::get(Pixel::RGBA, s.width, s.height, pix, s.width, s.height, ffmpeg::software::scaling::Flags::BILINEAR)?;
        for (n, index) in (first..=last).enumerate() {
            if cancel.load(Ordering::Relaxed) {
                return Err(ExportError::Cancelled);
            }
            let t = rate.frame_to_time(index);
            let img = if n == 0 { src.seek(t) } else { src.next_frame() }.map_err(|e| ExportError::Render(e.to_string()))?;
            let Some(img) = img else { break };
            let mut rgba = ffmpeg::frame::Video::new(Pixel::RGBA, s.width, s.height);
            let stride = rgba.stride(0);
            let row = s.width as usize * 4;
            let data = rgba.data_mut(0);
            for y in 0..s.height as usize {
                data[y * stride..y * stride + row].copy_from_slice(&img.rgba[y * row..(y + 1) * row]);
            }
            let mut yuv = ffmpeg::frame::Video::empty();
            scaler.run(&rgba, &mut yuv)?;
            yuv.set_pts(Some(n as i64));
            vstream.encoder.get().send_frame(&yuv)?;
            out.drain(&mut vstream)?;
            // Ton bis zum Ende dieses Bildes
            let until = ((t + rate.frame_duration().unwrap_or(Time(0)) - from).0 as i128 * SAMPLE_RATE as i128 / TICKS_PER_SECOND as i128) as i64;
            pump_audio(&mut out, &mut astream, until, false)?;

            let done = n as u64 + 1;
            let elapsed = started.elapsed().as_secs_f64();
            progress(&Progress { done, total, elapsed_secs: elapsed, eta_secs: elapsed / done as f64 * (total - done) as f64, encoder: vname.clone() });
        }
        vstream.encoder.get().send_eof()?;
        out.drain(&mut vstream)?;
        pump_audio(&mut out, &mut astream, total_samples, true)?;
    } else {
        // Nur Ton: in Blöcken von 0,1 s
        let step = SAMPLE_RATE as i64 / 10;
        let mut until = 0;
        while until < total_samples {
            if cancel.load(Ordering::Relaxed) {
                return Err(ExportError::Cancelled);
            }
            until = (until + step).min(total_samples);
            pump_audio(&mut out, &mut astream, until, false)?;
            let elapsed = started.elapsed().as_secs_f64();
            progress(&Progress { done: until as u64, total: total_samples as u64, elapsed_secs: elapsed, eta_secs: elapsed / until as f64 * (total_samples - until) as f64, encoder: audio_name.clone() });
        }
        pump_audio(&mut out, &mut astream, total_samples, true)?;
    }
    out.octx.write_trailer()?;
    report.elapsed_secs = started.elapsed().as_secs_f64();
    Ok(report)
}

/// Einzelbild in Zielgröße als PNG speichern.
pub fn export_frame(project: Arc<Project>, plugins: SharedPlugins, at: Time, width: u32, height: u32, path: &Path) -> Result<(), ExportError> {
    let (rgba, w, h) = render_frame(project, plugins, at, width, height)?;
    image::save_buffer(path, &rgba, w, h, image::ExtendedColorType::Rgba8).map_err(|e| ExportError::Render(e.to_string()))
}

/// Ein Bild der Timeline als RGBA (Breite, Höhe).
pub fn render_frame(project: Arc<Project>, plugins: SharedPlugins, at: Time, width: u32, height: u32) -> Result<(Vec<u8>, u32, u32), ExportError> {
    let shared = Arc::new(RwLock::new(project));
    let mut src = TimelineVideo::with_size(shared, plugins, width, height);
    let img = src.seek(at).map_err(|e| ExportError::Render(e.to_string()))?.ok_or(ExportError::Empty)?;
    Ok((img.rgba, img.width, img.height))
}

/// RGBA als PNG-Datei im Speicher.
pub fn png_bytes(rgba: &[u8], width: u32, height: u32) -> Result<Vec<u8>, ExportError> {
    let mut out = std::io::Cursor::new(Vec::new());
    image::write_buffer_with_format(&mut out, rgba, width, height, image::ExtendedColorType::Rgba8, image::ImageFormat::Png).map_err(|e| ExportError::Render(e.to_string()))?;
    Ok(out.into_inner())
}

/// Ausgabegröße für eine kurze Seite (z. B. 1080) im Projektformat; gerade Zahlen.
pub fn size_for(project: &Project, short_side: u32) -> (u32, u32) {
    let (w, h) = (project.settings.width as f64, project.settings.height as f64);
    let k = short_side as f64 / w.min(h);
    (((w * k).round() as u32) & !1, ((h * k).round() as u32) & !1)
}

#[cfg(test)]
mod tests;
