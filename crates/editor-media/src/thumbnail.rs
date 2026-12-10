//! Vorschaubilder für den Medienpool.

use crate::decode::{DecodeError, VideoDecoder};
use editor_core::time::Time;
use image::codecs::jpeg::JpegEncoder;
use std::path::Path;

/// Erzeugt ein JPEG-Vorschaubild (höchstens `max_w`×`max_h`) bei 10 % der Dauer, höchstens 1 s.
pub fn thumbnail_jpeg(path: &Path, duration: Time, max_w: u32, max_h: u32) -> Result<Vec<u8>, DecodeError> {
    let mut dec = VideoDecoder::open_with_threads(path, max_w, max_h, crate::decode::PREVIEW_THREADS)?;
    let at = Time((duration.0 / 10).min(Time::from_seconds_f64(1.0).0));
    let frame = dec.seek(at)?.ok_or(DecodeError::NoStream("Video"))?;
    // JPEG kennt keinen Alphakanal → RGBA zu RGB.
    let rgb: Vec<u8> = frame.rgba.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
    let mut jpeg = Vec::new();
    JpegEncoder::new_with_quality(&mut jpeg, 80)
        .encode(&rgb, frame.width, frame.height, image::ExtendedColorType::Rgb8)
        .map_err(|e| DecodeError::Image(e.to_string()))?;
    Ok(jpeg)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_media;

    #[test]
    fn creates_small_jpeg() {
        let jpeg = thumbnail_jpeg(&test_media("h264_1080p30_aac.mp4"), Time::from_seconds_f64(10.0), 320, 180).unwrap();
        assert_eq!(&jpeg[..2], &[0xFF, 0xD8], "JPEG-Kennung");
        let img = image::load_from_memory_with_format(&jpeg, image::ImageFormat::Jpeg).unwrap();
        assert_eq!((img.width(), img.height()), (320, 180));
    }

    #[test]
    fn audio_only_has_no_thumbnail() {
        assert!(thumbnail_jpeg(&test_media("tone_48k_mono.wav"), Time::ZERO, 320, 180).is_err());
    }
}
