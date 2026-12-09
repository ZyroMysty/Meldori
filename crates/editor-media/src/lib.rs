//! Medienzugriff über FFmpeg: Decoding, Frame-Cache, Thumbnails, Wellenformen.

use ffmpeg_next as ffmpeg;
use serde::Serialize;

/// Informationen über die geladene FFmpeg-Bibliothek.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FfmpegInfo {
    /// z. B. "61.3.100"
    pub avutil_version: String,
    pub avcodec_version: String,
    pub avformat_version: String,
    /// Lizenz, mit der FFmpeg gebaut wurde, z. B. "LGPL version 3 or later"
    pub license: String,
    /// Für den Export relevante Encoder, die in diesem Build vorhanden sind.
    pub encoders: Vec<String>,
}

impl FfmpegInfo {
    /// `true`, wenn FFmpeg unter einer GPL-Lizenz gebaut wurde. Das darf nie passieren,
    /// siehe PLAN.md Abschnitt 2 (Lizenzfrage).
    pub fn is_gpl(&self) -> bool {
        let l = self.license.to_ascii_uppercase();
        l.contains("GPL") && !l.contains("LGPL")
    }
}

/// Encoder, nach denen gesucht wird (Hardware + lizenzfreundliche Software-Encoder).
const WANTED_ENCODERS: &[&str] = &[
    "h264_nvenc",
    "hevc_nvenc",
    "av1_nvenc",
    "h264_qsv",
    "hevc_qsv",
    "h264_amf",
    "hevc_amf",
    "h264_mf",
    "libopenh264",
    "libsvtav1",
    "libvpx-vp9",
    "aac",
    "libopus",
    "libmp3lame",
];

fn version_string(v: u32) -> String {
    format!("{}.{}.{}", v >> 16, (v >> 8) & 0xff, v & 0xff)
}

/// Initialisiert FFmpeg (einmalig) und liest Versions- und Lizenzinfos aus.
pub fn ffmpeg_info() -> Result<FfmpegInfo, ffmpeg::Error> {
    ffmpeg::init()?;
    let encoders = WANTED_ENCODERS
        .iter()
        .filter(|name| ffmpeg::encoder::find_by_name(name).is_some())
        .map(|s| s.to_string())
        .collect();
    Ok(FfmpegInfo {
        avutil_version: version_string(ffmpeg::util::version()),
        avcodec_version: version_string(ffmpeg::codec::version()),
        avformat_version: version_string(ffmpeg::format::version()),
        license: ffmpeg::util::license().to_string(),
        encoders,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ffmpeg_loads_and_is_not_gpl() {
        let info = ffmpeg_info().expect("FFmpeg sollte laden");
        assert!(!info.is_gpl(), "FFmpeg ist GPL gebaut: {}", info.license);
        assert!(info.encoders.iter().any(|e| e == "libopenh264"), "OpenH264 fehlt: {:?}", info.encoders);
    }

    #[test]
    fn gpl_detection() {
        let mut info = FfmpegInfo {
            avutil_version: String::new(),
            avcodec_version: String::new(),
            avformat_version: String::new(),
            license: "LGPL version 3 or later".into(),
            encoders: vec![],
        };
        assert!(!info.is_gpl());
        info.license = "GPL version 3 or later".into();
        assert!(info.is_gpl());
    }
}
