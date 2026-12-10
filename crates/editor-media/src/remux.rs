//! Getrennte Bild- und Tondatei (z. B. von einem Video-Link) ohne Neukodieren in eine Datei
//! zusammenführen. Pakete werden nach Zeit verschränkt geschrieben.

use ffmpeg_next as ffmpeg;
use std::path::Path;

#[derive(Debug, thiserror::Error)]
pub enum RemuxError {
    #[error("FFmpeg: {0}")]
    Ffmpeg(#[from] ffmpeg::Error),
    #[error("{0}")]
    Missing(&'static str),
}

/// Bild aus `video` und Ton aus `audio` nach `out` (Container aus der Endung, z. B. .mkv).
pub fn merge(video: &Path, audio: &Path, out: &Path) -> Result<(), RemuxError> {
    crate::init();
    let mut iv = ffmpeg::format::input(video)?;
    let mut ia = ffmpeg::format::input(audio)?;
    let mut octx = ffmpeg::format::output(out)?;
    let vs = iv.streams().best(ffmpeg::media::Type::Video).ok_or(RemuxError::Missing("Kein Bild in der Videodatei"))?;
    let as_ = ia.streams().best(ffmpeg::media::Type::Audio).ok_or(RemuxError::Missing("Kein Ton in der Tondatei"))?;
    let (vi, ai) = (vs.index(), as_.index());
    let (vtb, atb) = (vs.time_base(), as_.time_base());
    for st in [&vs, &as_] {
        let mut ost = octx.add_stream(ffmpeg::encoder::find(ffmpeg::codec::Id::None))?;
        ost.set_parameters(st.parameters());
        // SAFETY: gültige Parameter des eben angelegten Ausgabestroms
        unsafe { (*ost.parameters().as_mut_ptr()).codec_tag = 0 };
    }
    drop((vs, as_));
    octx.write_header()?;
    let (ovtb, oatb) = (octx.stream(0).unwrap().time_base(), octx.stream(1).unwrap().time_base());
    let secs = |p: &ffmpeg::Packet, tb: ffmpeg::Rational| p.dts().or(p.pts()).unwrap_or(0) as f64 * tb.0 as f64 / tb.1.max(1) as f64;
    let next = |ctx: &mut ffmpeg::format::context::Input, idx: usize| -> Option<ffmpeg::Packet> {
        loop {
            let (s, p) = ctx.packets().next()?;
            if s.index() == idx {
                return Some(p);
            }
        }
    };
    let (mut pv, mut pa) = (next(&mut iv, vi), next(&mut ia, ai));
    loop {
        let take_video = match (&pv, &pa) {
            (None, None) => break,
            (Some(_), None) => true,
            (None, Some(_)) => false,
            (Some(v), Some(a)) => secs(v, vtb) <= secs(a, atb),
        };
        if take_video {
            let mut p = pv.take().unwrap();
            p.rescale_ts(vtb, ovtb);
            p.set_position(-1);
            p.set_stream(0);
            p.write_interleaved(&mut octx)?;
            pv = next(&mut iv, vi);
        } else {
            let mut p = pa.take().unwrap();
            p.rescale_ts(atb, oatb);
            p.set_position(-1);
            p.set_stream(1);
            p.write_interleaved(&mut octx)?;
            pa = next(&mut ia, ai);
        }
    }
    octx.write_trailer()?;
    Ok(())
}
