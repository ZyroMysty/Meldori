//! App-Updates: liest dieselbe `latest.json` wie die bisherige Version (Tauri-Format) und prüft
//! die minisign-Signatur mit demselben öffentlichen Schlüssel. Das Installationsprogramm wird
//! heruntergeladen, geprüft und still ausgeführt; danach startet Meldori neu.

use base64::Engine;
use std::io::Read;
use std::path::PathBuf;

/// Öffentlicher Update-Schlüssel (gleich wie in 1.x, `tauri.conf.json` → `plugins.updater.pubkey`)
const PUBKEY: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IEZEMzBBMzk1Rjc0QTE0RTAKUldUZ0ZFcjNsYU13L2NpbG5XV212NEx3a211Y1VTOTBONS9MNWRuRWJuTFZHVWgwTjlYblBaL1MK";

/// Woher die Updates kommen; Testbuilds setzen beim Bauen eine eigene Adresse.
pub fn endpoint() -> &'static str {
    option_env!("MELDORI_UPDATE_ENDPOINT")
        .unwrap_or("https://github.com/ZyroMysty/Meldori/releases/latest/download/latest.json")
}

#[derive(Debug, Clone)]
pub struct Available {
    pub version: String,
    pub notes: String,
    url: String,
    signature: String,
}

#[derive(Default)]
pub struct Updater {
    pub checking: bool,
    pub error: Option<String>,
    /// Neuere Version, falls gefunden
    pub available: Option<Available>,
    pub dialog: bool,
    /// Herunterladen: 0–1
    pub downloading: Option<f32>,
}

fn version_tuple(v: &str) -> Vec<u64> {
    v.trim_start_matches('v')
        .split(['.', '-', '+'])
        .take(3)
        .map(|p| p.parse().unwrap_or(0))
        .collect()
}

/// `latest.json` holen; `Some`, wenn die Version neuer ist als diese App.
pub fn check(current: &str) -> Result<Option<Available>, String> {
    let body = editor_catalog::http().get(endpoint())
        .call()
        .map_err(|e| e.to_string())?
        .into_body()
        .read_to_string()
        .map_err(|e| e.to_string())?;
    let j: serde_json::Value = serde_json::from_str(&body).map_err(|e| e.to_string())?;
    let version = j["version"]
        .as_str()
        .ok_or("latest.json: version fehlt")?
        .to_string();
    if version_tuple(&version) <= version_tuple(current) {
        return Ok(None);
    }
    let p = &j["platforms"]["windows-x86_64"];
    Ok(Some(Available {
        version,
        notes: j["notes"].as_str().unwrap_or("").to_string(),
        url: p["url"]
            .as_str()
            .ok_or("latest.json: url fehlt")?
            .to_string(),
        signature: p["signature"]
            .as_str()
            .ok_or("latest.json: signature fehlt")?
            .to_string(),
    }))
}

fn b64(s: &str) -> Result<String, String> {
    let raw = base64::engine::general_purpose::STANDARD
        .decode(s.trim())
        .map_err(|e| e.to_string())?;
    String::from_utf8(raw).map_err(|e| e.to_string())
}

/// Signatur (Tauri-Format: Base64 einer minisign-Signaturdatei) prüfen.
pub fn verify(data: &[u8], signature_b64: &str) -> Result<(), String> {
    let pk =
        minisign_verify::PublicKey::decode(&b64(PUBKEY)?).map_err(|e| format!("Schlüssel: {e}"))?;
    let sig = minisign_verify::Signature::decode(&b64(signature_b64)?)
        .map_err(|e| format!("Signatur: {e}"))?;
    pk.verify(data, &sig, false)
        .map_err(|_| "Signatur passt nicht – Update abgelehnt".to_string())
}

/// Installationsprogramm laden und prüfen; gibt den Pfad der geprüften Datei zurück.
pub fn download(a: &Available, mut progress: impl FnMut(f32)) -> Result<PathBuf, String> {
    let resp = editor_catalog::http().get(&a.url).call().map_err(|e| e.to_string())?;
    let total = resp
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(0);
    let mut reader = resp.into_body().into_with_config().limit(1 << 31).reader();
    let mut data = Vec::with_capacity(total as usize);
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = reader.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        data.extend_from_slice(&buf[..n]);
        if total > 0 {
            progress(data.len() as f32 / total as f32);
        }
    }
    verify(&data, &a.signature)?;
    let path = std::env::temp_dir().join(format!("Meldori-Update-{}.exe", a.version));
    std::fs::write(&path, &data).map_err(|e| e.to_string())?;
    Ok(path)
}

/// Installer still starten (er startet Meldori danach neu).
pub fn run_installer(path: &std::path::Path) -> Result<(), String> {
    std::process::Command::new(path)
        .args(["/S", "/UPDATE"])
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Echter Abruf (Netz): `cargo test -p meldori live_update_check -- --ignored`
    #[test]
    #[ignore]
    fn live_update_check() {
        let a = check("1.0.0").expect("Abruf über HTTPS").expect("neuere Version");
        assert!(version_tuple(&a.version) >= version_tuple("2.0.0"));
    }

    #[test]
    fn versions_compare() {
        assert!(version_tuple("2.0.0") > version_tuple("1.0.1"));
        assert!(version_tuple("v1.0.10") > version_tuple("1.0.9"));
        assert_eq!(version_tuple("1.0.1"), version_tuple("1.0.1"));
    }

    #[test]
    fn rejects_wrong_signature() {
        // Eine echte, aber für andere Daten erstellte Signatur muss scheitern
        let sig = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../dist-release/1.0.1/Meldori_1.0.1_x64-setup.exe.sig"
        ));
        if let Ok(sig) = sig {
            assert!(verify(b"nicht das Installationsprogramm", &sig).is_err());
            let exe = std::fs::read(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../dist-release/1.0.1/Meldori_1.0.1_x64-setup.exe"
            ))
            .unwrap();
            assert!(
                verify(&exe, &sig).is_ok(),
                "echte Signatur der 1.0.1 wird erkannt"
            );
        }
    }
}
