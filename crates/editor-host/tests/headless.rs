//! Meldori ohne Fenster: importieren, bearbeiten, speichern, öffnen, Einzelbild exportieren.

use editor_core::project::{Edit, TrackKind};
use editor_host::{Host, NoEvents, Paths};
use std::path::PathBuf;

fn media(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../test-media").join(name)
}

#[test]
fn edit_save_open_without_window() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/host-test");
    let _ = std::fs::remove_dir_all(&root);
    let paths = Paths { data: root.join("data"), cache: root.join("cache"), builtin_plugins: editor_host::default_builtin_plugins() };
    let host = Host::new(paths, Box::new(NoEvents), false);
    assert!(editor_host::plugins::plugins_list(&host.plugins).plugins.len() > 10, "mitgelieferte Plugins geladen");

    let r = host.import_media(vec![media("ramp_5s.mp4"), media("gibt-es-nicht.mp4")]);
    assert_eq!((r.imported.len(), r.failed.len()), (1, 1));
    let track = r.view.project.timeline.tracks.iter().find(|t| t.kind == TrackKind::Video).unwrap().id.clone();
    let v = host.edit(&Edit::PlaceMedia { media_id: r.imported[0].clone(), track_id: track, start: editor_core::time::Time::ZERO }, None).unwrap();
    assert_eq!(v.project.timeline.tracks.iter().map(|t| t.clips.len()).sum::<usize>(), 1);
    assert!(v.history.dirty);

    let file = root.join("projekt.meld");
    host.project_save(Some(file.clone())).unwrap();
    host.project_new();
    assert_eq!(host.project_view().project.media.len(), 0);
    let v = host.project_open(file).unwrap();
    assert_eq!(v.project.media.len(), 1);
    assert!(!v.history.dirty);

    let png = root.join("bild.png");
    host.export_frame_png(&png, 2.0, 360).unwrap();
    assert!(std::fs::metadata(&png).unwrap().len() > 1000);
    host.shutdown();
}
