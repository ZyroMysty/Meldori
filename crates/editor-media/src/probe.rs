//! Medien einlesen: Dauer, Video- und Audio-Eigenschaften einer Datei.

pub use editor_core::media::{AudioInfo, MediaInfo, VideoInfo};
use editor_core::time::{FrameRate, Time};
use ffmpeg_next as ffmpeg;
use std::path::Path;

#[derive(Debug, thiserror::Error)]
pub enum ProbeError {
    #[error("Datei konnte nicht geöffnet werden: {0}")]
    Open(ffmpeg::Error),
    #[error("Datei enthält weder Video noch Ton")]
    NoStreams,
}

/// Bilder (PNG/JPG) haben eine „Dauer“ von 0 oder 1 Bild; die Timeline gibt ihnen später
/// eine Standarddauer. Hier wird nur gemeldet, was die Datei selbst enthält.
pub fn probe(path: &Path) -> Result<MediaInfo, ProbeError> {
    crate::init();
    let ictx = ffmpeg::format::input(path).map_err(ProbeError::Open)?;
    // Einzelbilder kommen über die Bild-Demuxer (image2, png_pipe, jpeg_pipe …).
    let format_name = ictx.format().name().to_string();
    let still = format_name.contains("image2") || format_name.ends_with("_pipe");

    let video = ictx.streams().best(ffmpeg::media::Type::Video).and_then(|s| {
        let ctx = ffmpeg::codec::context::Context::from_parameters(s.parameters()).ok()?;
        let codec = ctx.id().name().to_string();
        let dec = ctx.decoder().video().ok()?;
        let r = s.avg_frame_rate();
        let frame_rate = if r.numerator() > 0 && r.denominator() > 0 {
            FrameRate::new(r.numerator() as u32, r.denominator() as u32)
        } else {
            FrameRate::new(30, 1)
        };
        Some(VideoInfo { width: dec.width(), height: dec.height(), frame_rate, codec, still })
    });

    let audio = ictx.streams().best(ffmpeg::media::Type::Audio).and_then(|s| {
        let ctx = ffmpeg::codec::context::Context::from_parameters(s.parameters()).ok()?;
        let codec = ctx.id().name().to_string();
        let dec = ctx.decoder().audio().ok()?;
        Some(AudioInfo { sample_rate: dec.rate(), channels: dec.channels(), codec })
    });

    if video.is_none() && audio.is_none() {
        return Err(ProbeError::NoStreams);
    }
    let duration = if ictx.duration() > 0 {
        Time::from_timebase(ictx.duration(), 1, ffmpeg::ffi::AV_TIME_BASE)
    } else {
        Time::ZERO
    };
    Ok(MediaInfo { duration, video, audio })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_media;

    #[test]
    fn probes_h264_with_audio() {
        let info = probe(&test_media("h264_1080p30_aac.mp4")).unwrap();
        let v = info.video.unwrap();
        assert_eq!((v.width, v.height), (1920, 1080));
        assert_eq!(v.frame_rate, FrameRate::new(30, 1));
        assert_eq!(v.codec, "h264");
        let a = info.audio.unwrap();
        assert_eq!((a.sample_rate, a.channels), (44_100, 2));
        assert!((info.duration.as_seconds_f64() - 10.0).abs() < 0.1, "{:?}", info.duration);
    }

    #[test]
    fn probes_ntsc_rate_without_audio() {
        let info = probe(&test_media("vp9_720p2997_noaudio.webm")).unwrap();
        assert_eq!(info.video.unwrap().frame_rate, FrameRate::new(30000, 1001));
        assert!(info.audio.is_none());
    }

    #[test]
    fn probes_audio_only() {
        let info = probe(&test_media("tone_48k_mono.wav")).unwrap();
        assert!(info.video.is_none());
        assert_eq!(info.audio.unwrap().channels, 1);
    }

    #[test]
    fn detects_still_image() {
        let info = probe(&test_media("still_640x360.png")).unwrap();
        let v = info.video.unwrap();
        assert!(v.still);
        assert_eq!((v.width, v.height), (640, 360));
        assert!(!probe(&test_media("h264_1080p30_aac.mp4")).unwrap().video.unwrap().still);
    }

    #[test]
    fn rejects_non_media() {
        let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
        assert!(probe(&path).is_err());
    }
}
