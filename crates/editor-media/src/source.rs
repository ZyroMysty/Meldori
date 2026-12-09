//! Quellen für den Player: eine einzelne Datei oder die ganze Timeline.
//!
//! FFmpeg-Kontexte dürfen nicht zwischen Threads wandern. Deshalb bekommt der Player
//! Fabriken (`…Factory`), die die Quelle erst im Arbeits-Thread erzeugen.

use crate::decode::{AudioChunk, AudioDecoder, DecodeError, VideoDecoder, VideoFrame};
use editor_core::time::Time;

pub trait VideoSource {
    /// Bild, das zum Zeitpunkt `t` zu sehen ist; danach liefert `next_frame` die folgenden.
    fn seek(&mut self, t: Time) -> Result<Option<VideoFrame>, DecodeError>;
    fn next_frame(&mut self) -> Result<Option<VideoFrame>, DecodeError>;
}

pub trait AudioSource {
    fn seek(&mut self, t: Time) -> Result<(), DecodeError>;
    /// Stereo-Samples (verschachtelt) in der beim Erzeugen angegebenen Rate.
    fn next_chunk(&mut self) -> Result<Option<AudioChunk>, DecodeError>;
}

pub type VideoFactory = Box<dyn FnOnce() -> Result<Box<dyn VideoSource>, DecodeError> + Send>;
/// Bekommt die Abtastrate der Audio-Ausgabe.
pub type AudioFactory = Box<dyn FnOnce(u32) -> Result<Box<dyn AudioSource>, DecodeError> + Send>;

impl VideoSource for VideoDecoder {
    fn seek(&mut self, t: Time) -> Result<Option<VideoFrame>, DecodeError> {
        VideoDecoder::seek(self, t)
    }
    fn next_frame(&mut self) -> Result<Option<VideoFrame>, DecodeError> {
        VideoDecoder::next_frame(self)
    }
}

impl AudioSource for AudioDecoder {
    fn seek(&mut self, t: Time) -> Result<(), DecodeError> {
        AudioDecoder::seek(self, t)
    }
    fn next_chunk(&mut self) -> Result<Option<AudioChunk>, DecodeError> {
        AudioDecoder::next_chunk(self)
    }
}
