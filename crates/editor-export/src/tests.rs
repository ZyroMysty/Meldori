use super::*;
use editor_core::project::{Edit, Generator, TextAnimation, TextSpec};
use editor_media::decode::VideoDecoder;
use editor_media::probe::probe;
use editor_plugins::{Origin, Registry, builtin_dir_in_repo};

fn media(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../test-media").join(name)
}

fn out(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("meldori-export-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d.join(name)
}

fn secs(s: f64) -> Time {
    Time::from_seconds_f64(s)
}

fn plugins() -> SharedPlugins {
    Arc::new(RwLock::new(Registry::load(&[(builtin_dir_in_repo(), Origin::Builtin)])))
}

/// 3 s: Video (Ausschnitt 2–5 s) mit Ton + Titel „TITEL“, der von 0,5 s bis 1 s einblendet.
fn project() -> Arc<Project> {
    let mut p = Project::new();
    let path = media("h264_1080p30_aac.mp4");
    let v = p.add_media(path.clone(), probe(&path).unwrap()).id.clone();
    let vt = p.timeline.tracks[0].id.clone();
    p.apply(&Edit::AddClip { track_id: vt, media_id: v, start: Time::ZERO, source_in: Some(secs(2.0)), source_out: Some(secs(5.0)) }).unwrap();
    let spec = TextSpec { text: "TITEL".into(), size: 200.0, animation_in: TextAnimation::Fade, animation_out: TextAnimation::None, animation_duration: secs(0.5), box_color: [0.0, 0.0, 0.0, 1.0], ..Default::default() };
    p.apply(&Edit::AddGenerator { track_id: None, start: secs(0.5), duration: secs(2.5), generator: Generator::Text(spec) }).unwrap();
    Arc::new(p)
}

fn settings(name: &str, container: Container, codec: VideoCodec) -> ExportSettings {
    ExportSettings {
        path: out(name),
        container,
        video_codec: codec,
        width: 640,
        height: 360,
        quality: Quality::Medium,
        hardware: false,
        range: None,
        encoder_override: None,
        loudness_target: None,
        alpha: false,
    }
}

fn run(s: &ExportSettings) -> ExportReport {
    let mut last = Progress::default();
    let r = export(project(), plugins(), s, &AtomicBool::new(false), |p| last = p.clone()).unwrap();
    assert_eq!(last.done, last.total, "Fortschritt endet bei 100 %");
    r
}

/// Weiße Pixel im Mittelstreifen (dort steht der Titel auf schwarzem Kasten).
fn white_in_center(path: &Path, at: f64) -> usize {
    let mut d = VideoDecoder::open(path, 640, 360).unwrap();
    let f = d.seek(secs(at)).unwrap().unwrap();
    f.rgba.chunks_exact(4).enumerate().filter(|(i, p)| {
        let y = i / 640;
        (140..220).contains(&y) && p[0] > 220 && p[1] > 220 && p[2] > 220
    }).count()
}

#[test]
fn mp4_with_title_and_audio() {
    let s = settings("titel.mp4", Container::Mp4, VideoCodec::H264);
    let r = run(&s);
    assert_eq!(r.video_encoder.as_deref(), Some("libopenh264"));
    let info = probe(&s.path).unwrap();
    let v = info.video.unwrap();
    assert_eq!((v.width, v.height, v.codec.as_str()), (640, 360, "h264"));
    assert_eq!(info.audio.unwrap().codec, "aac");
    assert!((info.duration.as_seconds_f64() - 3.0).abs() < 0.1, "{:?}", info.duration);
    // Titel: vor dem Einblenden nicht da, danach deutlich sichtbar
    assert_eq!(white_in_center(&s.path, 0.2), 0);
    assert!(white_in_center(&s.path, 2.0) > 500, "Titel im Export sichtbar");
}

#[test]
fn webm_vp9_opus() {
    let s = settings("clip.webm", Container::Webm, VideoCodec::Vp9);
    run(&s);
    let info = probe(&s.path).unwrap();
    assert_eq!(info.video.unwrap().codec, "vp9");
    assert_eq!(info.audio.unwrap().codec, "opus");
}

#[test]
fn audio_only_formats() {
    for (name, c, codec) in [("ton.wav", Container::Wav, "pcm_s16le"), ("ton.mp3", Container::Mp3, "mp3")] {
        let s = settings(name, c, VideoCodec::H264);
        run(&s);
        let info = probe(&s.path).unwrap();
        assert!(info.video.is_none());
        assert_eq!(info.audio.unwrap().codec, codec);
        assert!((info.duration.as_seconds_f64() - 3.0).abs() < 0.1, "{name}: {:?}", info.duration);
    }
}

#[test]
fn range_and_encoder_fallback() {
    let mut s = settings("bereich.mp4", Container::Mp4, VideoCodec::H264);
    s.range = Some((secs(1.0), secs(2.0)));
    // Erster Encoder existiert nicht → nächster wird genommen
    s.encoder_override = Some(vec!["gibt_es_nicht".into(), "libopenh264".into()]);
    let r = run(&s);
    assert_eq!(r.video_encoder.as_deref(), Some("libopenh264"));
    assert!((probe(&s.path).unwrap().duration.as_seconds_f64() - 1.0).abs() < 0.1);
}

#[test]
fn cancel_removes_partial_file() {
    let s = settings("abbruch.mp4", Container::Mp4, VideoCodec::H264);
    let cancel = AtomicBool::new(false);
    let r = export(project(), plugins(), &s, &cancel, |p| {
        if p.done >= 5 {
            cancel.store(true, Ordering::Relaxed);
        }
    });
    assert!(matches!(r, Err(ExportError::Cancelled)));
    assert!(!s.path.exists());
}

#[test]
fn incompatible_combinations_are_rejected() {
    let s = settings("x.webm", Container::Webm, VideoCodec::H264);
    assert!(matches!(export(project(), plugins(), &s, &AtomicBool::new(false), |_| {}), Err(ExportError::Incompatible(..))));
}

#[test]
fn png_frame_and_sizes() {
    let path = out("bild.png");
    export_frame(project(), plugins(), secs(2.0), 1280, 720, &path).unwrap();
    let info = probe(&path).unwrap().video.unwrap();
    assert_eq!((info.width, info.height), (1280, 720));
    let mut vertical = Project::new();
    vertical.settings.width = 1080;
    vertical.settings.height = 1920;
    assert_eq!(size_for(&vertical, 720), (720, 1280));
    assert_eq!(size_for(&Project::new(), 2160), (3840, 2160));
}

/// Nur lokal: nutzt die Grafikkarte zum Kodieren, falls vorhanden (`cargo test -- --ignored`).
#[test]
#[ignore]
fn hardware_encoder_full_hd() {
    for codec in [VideoCodec::H264, VideoCodec::Hevc, VideoCodec::Av1] {
        let mut s = settings(&format!("hw-{codec:?}.mp4"), Container::Mp4, codec);
        (s.width, s.height, s.hardware) = (1920, 1080, true);
        let r = run(&s);
        let info = probe(&s.path).unwrap();
        println!("{codec:?}: {:?} in {:.1} s für 3 s Video, {:?}", r.video_encoder, r.elapsed_secs, info.video.map(|v| v.codec));
    }
}

#[test]
fn loudness_is_normalized_to_target() {
    // Video-Ton (Sinus) leise gestellt → Export auf −14 LUFS
    let mut p = (*project()).clone();
    let c = p.timeline.tracks.iter().flat_map(|t| &t.clips).find(|c| c.generator.is_none()).unwrap().id.clone();
    p.apply(&Edit::SetParam { clip_id: c, param: editor_core::project::ParamName::Volume, value: 0.1, at: Time::ZERO }).unwrap();
    let p = Arc::new(p);
    let measure_file = |path: &Path| {
        let mut dec = editor_media::decode::AudioDecoder::open(path, SAMPLE_RATE).unwrap();
        loudness::measure(&mut dec, Time::ZERO, secs(3.0)).unwrap()
    };
    let mut plain = settings("leise.wav", Container::Wav, VideoCodec::H264);
    export(p.clone(), plugins(), &plain, &AtomicBool::new(false), |_| {}).unwrap();
    let before = measure_file(&plain.path);
    plain.path = out("laut.wav");
    plain.loudness_target = Some(-14.0);
    export(p, plugins(), &plain, &AtomicBool::new(false), |_| {}).unwrap();
    let after = measure_file(&plain.path);
    eprintln!("Lautheit vorher {before:.1} LUFS, nachher {after:.1} LUFS");
    assert!(before < -25.0, "{before}");
    assert!((after + 14.0).abs() < 1.0, "{after}");
    // Begrenzer: nichts über −1 dBFS
    let mut dec = editor_media::decode::AudioDecoder::open(&plain.path, SAMPLE_RATE).unwrap();
    let mut peak = 0f32;
    while let Some(c) = dec.next_chunk().unwrap() {
        peak = c.samples.iter().fold(peak, |m, s| m.max(s.abs()));
    }
    assert!(peak <= 0.9, "{peak}");
}

/// Nur ein Titel, sonst nichts: Mit Alphakanal bleibt der Rest durchsichtig.
#[test]
fn alpha_export_keeps_background_transparent() {
    let mut p = Project::new();
    let spec = TextSpec { text: "ALPHA".into(), size: 200.0, ..Default::default() };
    p.apply(&Edit::AddGenerator { track_id: None, start: Time::ZERO, duration: secs(1.0), generator: Generator::Text(spec) }).unwrap();
    let p = Arc::new(p);
    for (name, c, codec, pix) in [("alpha.mov", Container::Mov, VideoCodec::ProRes, "yuva444p"), ("alpha.webm", Container::Webm, VideoCodec::Vp9, "yuva420p")] {
        let mut s = settings(name, c, codec);
        s.alpha = true;
        export(p.clone(), plugins(), &s, &AtomicBool::new(false), |_| {}).unwrap();
        let ictx = ffmpeg::format::input(&s.path).unwrap();
        let st = ictx.streams().best(ffmpeg::media::Type::Video).unwrap();
        let dec = ffmpeg::codec::context::Context::from_parameters(st.parameters()).unwrap().decoder().video().unwrap();
        let fmt = format!("{:?}", dec.format()).to_lowercase();
        // WebM speichert Alpha als Zusatzspur; der Kopf meldet dann „alpha_mode“
        let ok = fmt.starts_with(pix) || (c == Container::Webm && st.metadata().get("alpha_mode") == Some("1"));
        assert!(ok, "{name}: {fmt}, {:?}", st.metadata().iter().collect::<Vec<_>>());
    }
    // Alpha mit MP4 ist nicht möglich
    let mut s = settings("alpha.mp4", Container::Mp4, VideoCodec::H264);
    s.alpha = true;
    assert!(matches!(export(p, plugins(), &s, &AtomicBool::new(false), |_| {}), Err(ExportError::Incompatible(..))));
}

#[test]
fn proxy_is_small_and_frame_accurate() {
    let src = media("h264_1080p30_aac.mp4");
    let info = probe(&src).unwrap();
    let dest = out("proxy_test.mp4");
    let _ = std::fs::remove_file(&dest);
    let v = info.video.as_ref().unwrap();
    proxy::make_proxy(&src, &dest, v.frame_rate, info.duration, &AtomicBool::new(false), |_| {}).unwrap();
    let pi = probe(&dest).unwrap();
    let pv = pi.video.as_ref().unwrap();
    assert_eq!((pv.width, pv.height), (960, 540));
    assert!((pi.duration.as_seconds_f64() - info.duration.as_seconds_f64()).abs() < 0.1, "{:?}", pi.duration);
    assert!(std::fs::metadata(&dest).unwrap().len() < std::fs::metadata(&src).unwrap().len());
    // gleiches Bild zur gleichen Zeit (testsrc2 zeigt einen Zähler, der sich jedes Bild ändert)
    let frame = |p: &Path, t: f64| VideoDecoder::open(p, 320, 180).unwrap().seek(secs(t)).unwrap().unwrap();
    for t in [1.0, 6.5] {
        let (a, b) = (frame(&src, t), frame(&dest, t));
        let diff = a.rgba.iter().zip(&b.rgba).map(|(x, y)| (*x as i32 - *y as i32).abs() as f64).sum::<f64>() / a.rgba.len() as f64;
        let other = frame(&src, t + 0.1);
        let diff_other = a.rgba.iter().zip(&other.rgba).map(|(x, y)| (*x as i32 - *y as i32).abs() as f64).sum::<f64>() / a.rgba.len() as f64;
        assert!(diff < diff_other, "t={t}: {diff} vs Nachbarbild {diff_other}");
    }
    let _ = std::fs::remove_file(&dest);
}
