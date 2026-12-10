//! Modelldateien von `model`-Plugins herunterladen (groß, deshalb gestreamt und mit
//! fortlaufender SHA-256-Prüfung; erst bei passender Prüfsumme wird die Datei freigegeben).

use crate::CatalogError;
use editor_plugin_api::ModelSpec;
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// Nur in Debug-Builds: Modelle aus einem lokalen Ordner statt aus dem Internet holen (Tests).
fn mirror(file: &str) -> Option<PathBuf> {
    if !cfg!(debug_assertions) {
        return None;
    }
    std::env::var_os("MELDORI_MODEL_MIRROR").map(|d| PathBuf::from(d).join(file))
}

/// Lädt die Modelldatei nach `dest` (Datei). `progress(geladen, gesamt)`.
pub fn download(spec: &ModelSpec, dest: &Path, cancel: &AtomicBool, mut progress: impl FnMut(u64, u64)) -> Result<(), CatalogError> {
    if let Some(dir) = dest.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let part = dest.with_extension("part");
    let mut reader: Box<dyn Read> = match mirror(&spec.file) {
        Some(local) => Box::new(std::fs::File::open(local)?),
        None => {
            let resp = crate::http().get(&spec.url).call().map_err(|e| CatalogError::Fetch(e.to_string()))?;
            Box::new(resp.into_body().into_with_config().limit(spec.size + 1).reader())
        }
    };
    let result = (|| {
        let mut out = std::io::BufWriter::new(std::fs::File::create(&part)?);
        let mut hasher = Sha256::new();
        let mut buf = vec![0u8; 1 << 20];
        let mut done = 0u64;
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err(CatalogError::Fetch("abgebrochen".into()));
            }
            let n = reader.read(&mut buf).map_err(|e| CatalogError::Fetch(e.to_string()))?;
            if n == 0 {
                break;
            }
            done += n as u64;
            if done > spec.size {
                return Err(CatalogError::Mismatch);
            }
            hasher.update(&buf[..n]);
            out.write_all(&buf[..n])?;
            progress(done, spec.size);
        }
        out.flush()?;
        let sum: String = hasher.finalize().iter().map(|b| format!("{b:02x}")).collect();
        if done != spec.size || !sum.eq_ignore_ascii_case(&spec.sha256) {
            return Err(CatalogError::Mismatch);
        }
        Ok(())
    })();
    match result {
        Ok(()) => {
            std::fs::rename(&part, dest)?;
            Ok(())
        }
        Err(e) => {
            let _ = std::fs::remove_file(&part);
            Err(e)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verifies_checksum_and_size() {
        let dir = std::env::temp_dir().join(format!("meldori-model-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let data = vec![7u8; 3_000_000];
        std::fs::write(dir.join("m.bin"), &data).unwrap();
        // SAFETY: Test läuft allein in diesem Prozessteil; Variable nur hier benutzt
        unsafe { std::env::set_var("MELDORI_MODEL_MIRROR", &dir) };
        let sum: String = Sha256::digest(&data).iter().map(|b| format!("{b:02x}")).collect();
        let spec = |sha: &str, size: u64| ModelSpec { engine: "whisper".into(), file: "m.bin".into(), url: "https://example.invalid/m.bin".into(), sha256: sha.into(), size };
        let dest = dir.join("out").join("m.bin");
        let mut last = 0;
        download(&spec(&sum, data.len() as u64), &dest, &AtomicBool::new(false), |d, _| last = d).unwrap();
        assert_eq!((std::fs::metadata(&dest).unwrap().len(), last), (data.len() as u64, data.len() as u64));
        // Falsche Prüfsumme → keine Datei, keine Reste
        let bad = dest.with_file_name("bad.bin");
        let wrong = "0".repeat(64);
        assert!(matches!(download(&spec(&wrong, data.len() as u64), &bad, &AtomicBool::new(false), |_, _| {}), Err(CatalogError::Mismatch)));
        assert!(!bad.exists() && !bad.with_extension("part").exists());
        assert!(download(&spec(&sum, data.len() as u64), &bad, &AtomicBool::new(true), |_, _| {}).is_err(), "Abbruch");
    }
}
