//! Video-Links (wird in N8 ausgebaut)
use crate::Host;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

pub fn download(_host: &Host, _url: &str, _cancel: &AtomicBool, _progress: impl FnMut(f32)) -> Result<PathBuf, String> {
    Err("noch nicht verfügbar".into())
}
