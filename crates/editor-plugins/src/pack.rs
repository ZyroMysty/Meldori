//! Plugin-Pakete (`.meldpack`): Packen, Signieren, Prüfen und sicheres Installieren.
//!
//! Ein Paket ist eine ZIP-Datei mit dem Plugin-Ordner. Die Signatur (ed25519) gilt nicht für die
//! ZIP-Bytes, sondern für eine feste Liste „Pfad + SHA-256“ aller Dateien außer `SIGNATURES.json`.
//! Dadurch lässt sich auch ein bereits entpackter Plugin-Ordner jederzeit erneut prüfen.

use crate::{Origin, load_plugin};
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use editor_plugin_api::Manifest;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

pub const EXTENSION: &str = "meldpack";
pub const SIGNATURES: &str = "SIGNATURES.json";
const MAX_FILES: usize = 200;
const MAX_FILE: u64 = 20 * 1024 * 1024;
const MAX_TOTAL: u64 = 50 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum PackError {
    #[error("{0}")]
    Invalid(String),
    #[error("Signatur ungültig: Paket wurde nach dem Signieren verändert")]
    BadSignature,
    #[error("Datei: {0}")]
    Io(#[from] std::io::Error),
}

fn invalid(msg: impl Into<String>) -> PackError {
    PackError::Invalid(msg.into())
}

/// Welche Dateien in einem Paket erlaubt sind (kein ausführbarer Code außer WGSL/WASM).
pub fn allowed_path(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    let ext = lower.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
    let safe = !path.is_empty() && !path.starts_with('/') && !path.contains('\\') && path.split('/').all(|s| !s.is_empty() && s != "." && s != "..");
    if !safe {
        return false;
    }
    match lower.split_once('/') {
        // wav/ogg: Hörprobe für Audio-Effekte
        None => matches!(ext, "json" | "wgsl" | "wasm" | "png" | "webp" | "wav" | "ogg" | "md" | "txt") || lower == "license",
        Some(("assets", _)) => matches!(ext, "png" | "jpg" | "jpeg" | "webp" | "cube" | "ttf" | "otf" | "json" | "wgsl"),
        Some(("i18n", rest)) => !rest.contains('/') && ext == "json",
        _ => false,
    }
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn unhex<const N: usize>(s: &str) -> Option<[u8; N]> {
    if s.len() != N * 2 {
        return None;
    }
    let mut out = [0u8; N];
    for (i, o) in out.iter_mut().enumerate() {
        *o = u8::from_str_radix(s.get(i * 2..i * 2 + 2)?, 16).ok()?;
    }
    Some(out)
}

/// Alle Dateien eines Plugin-Ordners (relativer Pfad mit `/` → Inhalt), ohne Signaturdatei.
fn collect(dir: &Path) -> Result<BTreeMap<String, Vec<u8>>, PackError> {
    fn walk(base: &Path, dir: &Path, out: &mut BTreeMap<String, Vec<u8>>) -> Result<(), PackError> {
        for e in std::fs::read_dir(dir)? {
            let path = e?.path();
            let rel = path.strip_prefix(base).unwrap().to_string_lossy().replace('\\', "/");
            if rel.starts_with('.') || rel.contains("/.") {
                continue; // .git, .DS_Store …
            }
            if path.is_dir() {
                walk(base, &path, out)?;
            } else if rel != SIGNATURES {
                if !allowed_path(&rel) {
                    return Err(invalid(format!("Datei nicht erlaubt: {rel}")));
                }
                if out.len() >= MAX_FILES {
                    return Err(invalid("Zu viele Dateien"));
                }
                let data = std::fs::read(&path)?;
                if data.len() as u64 > MAX_FILE {
                    return Err(invalid(format!("Datei zu groß: {rel}")));
                }
                out.insert(rel, data);
            }
        }
        Ok(())
    }
    let mut out = BTreeMap::new();
    walk(dir, dir, &mut out)?;
    Ok(out)
}

/// Die signierte Nachricht: feste Kopfzeile + „Pfad\0SHA-256“ je Datei, sortiert.
fn digest_message(files: &BTreeMap<String, Vec<u8>>) -> Vec<u8> {
    let mut msg = b"meldori-pack-v1\n".to_vec();
    for (path, data) in files {
        msg.extend_from_slice(path.as_bytes());
        msg.push(0);
        msg.extend_from_slice(hex(&Sha256::digest(data)).as_bytes());
        msg.push(b'\n');
    }
    msg
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SignatureEntry {
    /// Öffentlicher Schlüssel (hex)
    pub key: String,
    pub signature: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Signatures {
    pub developer: Option<SignatureEntry>,
    /// Gegenzeichnung des Katalogs (ab Phase 9)
    pub catalog: Option<SignatureEntry>,
}

/// Vertrauensstufe eines Pakets oder installierten Plugins.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", tag = "level")]
pub enum Trust {
    /// Mit der App ausgeliefert
    Builtin,
    /// Ohne Signatur
    Unsigned,
    /// Vom Entwickler signiert; `fingerprint` = Kurzform des Schlüssels
    Developer { fingerprint: String },
    /// Vom Entwickler signiert und vom Meldori-Katalog nach Prüfung gegengezeichnet
    Catalog { fingerprint: String },
    /// Plugin aus dem Entwickler-Ordner (wird nicht geprüft)
    Dev,
}

pub fn fingerprint(key_hex: &str) -> String {
    let h = hex(&Sha256::digest(key_hex.as_bytes()));
    h[..16].chars().collect::<Vec<_>>().chunks(4).map(|c| c.iter().collect::<String>()).collect::<Vec<_>>().join("-")
}

fn verify_entry(entry: &SignatureEntry, msg: &[u8]) -> Result<(), PackError> {
    let key = unhex::<32>(&entry.key).and_then(|k| VerifyingKey::from_bytes(&k).ok()).ok_or(PackError::BadSignature)?;
    let sig = unhex::<64>(&entry.signature).map(|s| Signature::from_bytes(&s)).ok_or(PackError::BadSignature)?;
    key.verify_strict(msg, &sig).map_err(|_| PackError::BadSignature)
}

/// Öffentliche Schlüssel (hex) der Kataloge, denen die App vertraut.
static CATALOG_KEYS: std::sync::RwLock<Vec<String>> = std::sync::RwLock::new(Vec::new());

pub fn set_catalog_keys(keys: Vec<String>) {
    *CATALOG_KEYS.write().unwrap() = keys;
}

pub fn catalog_keys() -> Vec<String> {
    CATALOG_KEYS.read().unwrap().clone()
}

/// Was der Katalog unterschreibt: Inhalt des Pakets **und** den Entwickler-Schlüssel.
fn catalog_message(files: &BTreeMap<String, Vec<u8>>, developer_key: &str) -> Vec<u8> {
    let mut msg = format!("meldori-catalog-v1\n{developer_key}\n").into_bytes();
    msg.extend(digest_message(files));
    msg
}

fn trust_of(files: &BTreeMap<String, Vec<u8>>, sigs: Option<&[u8]>) -> Result<Trust, PackError> {
    let Some(raw) = sigs else { return Ok(Trust::Unsigned) };
    let sigs: Signatures = serde_json::from_slice(raw).map_err(|e| invalid(format!("{SIGNATURES}: {e}")))?;
    let msg = digest_message(files);
    let Some(d) = &sigs.developer else { return Ok(Trust::Unsigned) };
    verify_entry(d, &msg)?;
    let fingerprint = fingerprint(&d.key);
    // Gegenzeichnung nur von einem bekannten Katalog-Schlüssel zählen; ist sie da, muss sie stimmen.
    if let Some(c) = sigs.catalog.as_ref().filter(|c| CATALOG_KEYS.read().unwrap().contains(&c.key)) {
        verify_entry(c, &catalog_message(files, &d.key))?;
        return Ok(Trust::Catalog { fingerprint });
    }
    Ok(Trust::Developer { fingerprint })
}

/// Katalog: ein vom Entwickler signiertes Paket gegenzeichnen (nach der Prüfung).
pub fn countersign(path: &Path, catalog_key: &DeveloperKey) -> Result<Trust, PackError> {
    let (files, sigs) = read_zip(path)?;
    let mut sigs: Signatures = sigs.and_then(|s| serde_json::from_slice(&s).ok()).ok_or_else(|| invalid("Paket ist nicht vom Entwickler signiert"))?;
    let dev = sigs.developer.clone().ok_or_else(|| invalid("Paket ist nicht vom Entwickler signiert"))?;
    verify_entry(&dev, &digest_message(&files))?;
    sigs.catalog = Some(SignatureEntry { key: catalog_key.public_hex(), signature: catalog_key.sign_bytes(&catalog_message(&files, &dev.key)) });
    write_zip(path, &files, Some(&sigs))?;
    Ok(Trust::Catalog { fingerprint: fingerprint(&dev.key) })
}

/// Prüft eine Signatur (hex) über beliebige Daten, z. B. `index.json`.
pub fn verify_bytes(key_hex: &str, msg: &[u8], signature_hex: &str) -> bool {
    verify_entry(&SignatureEntry { key: key_hex.into(), signature: signature_hex.trim().into() }, msg).is_ok()
}

/// Prüft die Signatur eines entpackten Plugin-Ordners.
pub fn verify_dir(dir: &Path) -> Result<Trust, PackError> {
    let files = collect(dir)?;
    let sigs = std::fs::read(dir.join(SIGNATURES)).ok();
    trust_of(&files, sigs.as_deref())
}

// ---------- Entwickler-Schlüssel ----------

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct KeyFile {
    public_key: String,
    secret_key: String,
}

pub struct DeveloperKey(SigningKey);

impl DeveloperKey {
    pub fn generate() -> Self {
        let mut seed = [0u8; 32];
        getrandom::fill(&mut seed).expect("Zufallszahlen nicht verfügbar");
        Self(SigningKey::from_bytes(&seed))
    }

    pub fn public_hex(&self) -> String {
        hex(self.0.verifying_key().as_bytes())
    }

    pub fn fingerprint(&self) -> String {
        fingerprint(&self.public_hex())
    }

    /// Schreibt den Schlüssel; überschreibt nie einen vorhandenen.
    pub fn save(&self, path: &Path) -> Result<(), PackError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(&KeyFile { public_key: self.public_hex(), secret_key: hex(self.0.as_bytes()) }).unwrap();
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(path)?;
        f.write_all(json.as_bytes())?;
        Ok(())
    }

    pub fn load(path: &Path) -> Result<Self, PackError> {
        let kf: KeyFile = serde_json::from_slice(&std::fs::read(path)?).map_err(|e| invalid(format!("Schlüsseldatei: {e}")))?;
        let secret = unhex::<32>(&kf.secret_key).ok_or_else(|| invalid("Schlüsseldatei beschädigt"))?;
        let key = Self(SigningKey::from_bytes(&secret));
        if key.public_hex() != kf.public_key {
            return Err(invalid("Schlüsseldatei beschädigt"));
        }
        Ok(key)
    }

    /// Signatur (hex) über beliebige Daten.
    pub fn sign_bytes(&self, msg: &[u8]) -> String {
        hex(&self.0.sign(msg).to_bytes())
    }

    fn sign(&self, files: &BTreeMap<String, Vec<u8>>) -> SignatureEntry {
        SignatureEntry { key: self.public_hex(), signature: hex(&self.0.sign(&digest_message(files)).to_bytes()) }
    }
}

/// Standard-Speicherort des Entwickler-Schlüssels (außerhalb jedes Projekts).
pub fn default_key_path() -> Option<PathBuf> {
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"))?;
    Some(PathBuf::from(home).join(".meldori").join("developer-key.json"))
}

// ---------- Packen ----------

/// Packt einen Plugin-Ordner nach Prüfung (Manifest + Shader) in eine `.meldpack`-Datei.
/// Mit `key` wird das Paket gleich signiert.
pub fn pack_dir(dir: &Path, out: &Path, key: Option<&DeveloperKey>) -> Result<Manifest, PackError> {
    let plugin = load_plugin(dir, Origin::User).map_err(|(_, e)| invalid(e))?;
    let files = collect(dir)?;
    let total: u64 = files.values().map(|d| d.len() as u64).sum();
    if total > MAX_TOTAL {
        return Err(invalid("Paket ist zu groß (max. 50 MB)"));
    }
    let sigs = Signatures { developer: key.map(|k| k.sign(&files)), catalog: None };
    write_zip(out, &files, key.is_some().then_some(&sigs))?;
    Ok(plugin.manifest)
}

fn write_zip(out: &Path, files: &BTreeMap<String, Vec<u8>>, sigs: Option<&Signatures>) -> Result<(), PackError> {
    let tmp = out.with_extension("meldpack.tmp");
    {
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&tmp)?);
        let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        let zip_err = |e: zip::result::ZipError| PackError::Io(std::io::Error::other(e));
        for (path, data) in files {
            zip.start_file(path.as_str(), opts).map_err(zip_err)?;
            zip.write_all(data)?;
        }
        if let Some(s) = sigs {
            zip.start_file(SIGNATURES, opts).map_err(zip_err)?;
            zip.write_all(serde_json::to_string_pretty(s).unwrap().as_bytes())?;
        }
        zip.finish().map_err(zip_err)?;
    }
    std::fs::rename(&tmp, out)?;
    Ok(())
}

/// Signiert ein vorhandenes Paket (ersetzt eine frühere Entwickler-Signatur).
pub fn sign_pack(path: &Path, key: &DeveloperKey) -> Result<(), PackError> {
    let (files, sigs) = read_zip(path)?;
    let mut sigs: Signatures = sigs.map(|s| serde_json::from_slice(&s).unwrap_or_default()).unwrap_or_default();
    sigs.developer = Some(key.sign(&files));
    sigs.catalog = None; // Inhalt gilt als neu → Katalog muss erneut prüfen
    write_zip(path, &files, Some(&sigs))
}

// ---------- Lesen & Installieren ----------

/// Liest ein Paket mit Grenzen gegen ZIP-Bomben und unerlaubte Pfade.
fn read_zip(path: &Path) -> Result<(BTreeMap<String, Vec<u8>>, Option<Vec<u8>>), PackError> {
    let file = std::fs::File::open(path)?;
    let mut zip = zip::ZipArchive::new(file).map_err(|_| invalid("Keine gültige .meldpack-Datei"))?;
    if zip.len() > MAX_FILES + 1 {
        return Err(invalid("Zu viele Dateien"));
    }
    let mut files = BTreeMap::new();
    let mut sigs = None;
    let mut total = 0u64;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|_| invalid("Paket beschädigt"))?;
        if entry.is_dir() {
            continue;
        }
        let name = entry.name().map_err(|_| invalid("Paket beschädigt"))?.to_string();
        if name != SIGNATURES && !allowed_path(&name) {
            return Err(invalid(format!("Datei nicht erlaubt: {name}")));
        }
        let mut data = Vec::new();
        (&mut entry).take(MAX_FILE + 1).read_to_end(&mut data).map_err(|_| invalid("Paket beschädigt"))?;
        total += data.len() as u64;
        if data.len() as u64 > MAX_FILE || total > MAX_TOTAL {
            return Err(invalid("Paket ist zu groß"));
        }
        if name == SIGNATURES {
            sigs = Some(data);
        } else if files.insert(name.clone(), data).is_some() {
            return Err(invalid(format!("Datei doppelt: {name}")));
        }
    }
    Ok((files, sigs))
}

/// Was die App vor dem Installieren anzeigt.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PackInfo {
    pub manifest: Manifest,
    pub trust: Trust,
    pub files: usize,
    pub size: u64,
}

fn extract(files: &BTreeMap<String, Vec<u8>>, sigs: Option<&[u8]>, dir: &Path) -> Result<(), PackError> {
    for (rel, data) in files {
        let p = dir.join(rel);
        std::fs::create_dir_all(p.parent().unwrap())?;
        std::fs::write(p, data)?;
    }
    if let Some(s) = sigs {
        std::fs::write(dir.join(SIGNATURES), s)?;
    }
    Ok(())
}

fn staging(root: &Path) -> PathBuf {
    let mut n = [0u8; 8];
    let _ = getrandom::fill(&mut n);
    root.join(format!(".install-{}", hex(&n)))
}

/// Liest und prüft ein Paket vollständig (Signatur, Manifest, Shader), ohne es zu installieren.
pub fn inspect(path: &Path, scratch: &Path) -> Result<PackInfo, PackError> {
    let (files, sigs) = read_zip(path)?;
    let trust = trust_of(&files, sigs.as_deref())?;
    let size = files.values().map(|d| d.len() as u64).sum();
    // Zum Prüfen von Manifest und Shader kurz in einen Hilfsordner entpacken.
    let tmp = staging(scratch);
    std::fs::create_dir_all(&tmp)?;
    let checked = extract(&files, None, &tmp).and_then(|_| load_plugin(&tmp, Origin::User).map_err(|(_, e)| invalid(e)));
    let _ = std::fs::remove_dir_all(&tmp);
    Ok(PackInfo { manifest: checked?.manifest, trust, files: files.len(), size })
}

/// Installiert ein Paket in `root/<id>` (ersetzt eine vorhandene Version erst, wenn alles geprüft ist).
pub fn install(path: &Path, root: &Path) -> Result<PackInfo, PackError> {
    let (files, sigs) = read_zip(path)?;
    let trust = trust_of(&files, sigs.as_deref())?;
    std::fs::create_dir_all(root)?;
    let tmp = staging(root);
    let result = (|| -> Result<Manifest, PackError> {
        extract(&files, sigs.as_deref(), &tmp)?;
        let plugin = load_plugin(&tmp, Origin::User).map_err(|(_, e)| invalid(e))?;
        let target = root.join(&plugin.manifest.id);
        let old = root.join(format!(".old-{}", plugin.manifest.id));
        let _ = std::fs::remove_dir_all(&old);
        if target.exists() {
            std::fs::rename(&target, &old)?;
        }
        if let Err(e) = std::fs::rename(&tmp, &target) {
            let _ = std::fs::rename(&old, &target);
            return Err(e.into());
        }
        let _ = std::fs::remove_dir_all(&old);
        Ok(plugin.manifest)
    })();
    let _ = std::fs::remove_dir_all(&tmp);
    let size = files.values().map(|d| d.len() as u64).sum();
    Ok(PackInfo { manifest: result?, trust, files: files.len(), size })
}

/// Entfernt ein installiertes Plugin (nur im Benutzerordner).
pub fn uninstall(root: &Path, id: &str) -> Result<(), PackError> {
    if id.is_empty() || id.contains(['/', '\\']) || id.starts_with('.') {
        return Err(invalid("Ungültige ID"));
    }
    let dir = root.join(id);
    if !dir.is_dir() {
        return Err(invalid("Plugin ist nicht installiert"));
    }
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Registry, builtin_dir_in_repo};

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("meldori-pack-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn vignette() -> PathBuf {
        builtin_dir_in_repo().join("vignette")
    }

    #[test]
    fn allowed_paths() {
        for ok in ["manifest.json", "shader.wgsl", "icon.png", "assets/luts/warm.cube", "i18n/de.json", "LICENSE"] {
            assert!(allowed_path(ok), "{ok}");
        }
        for bad in ["../x.json", "/abs.json", r"a\b.json", "evil.exe", "script.js", "assets/../../x.png", "i18n/a/b.json", "other/x.png", ""] {
            assert!(!allowed_path(bad), "{bad}");
        }
    }

    #[test]
    fn pack_sign_install_uninstall() {
        let t = temp("roundtrip");
        let key = DeveloperKey::generate();
        let key_path = t.join("key.json");
        key.save(&key_path).unwrap();
        assert!(key.save(&key_path).is_err(), "vorhandener Schlüssel darf nicht überschrieben werden");
        let key = DeveloperKey::load(&key_path).unwrap();

        let unsigned = t.join("u.meldpack");
        pack_dir(&vignette(), &unsigned, None).unwrap();
        assert_eq!(inspect(&unsigned, &t).unwrap().trust, Trust::Unsigned);

        sign_pack(&unsigned, &key).unwrap();
        let info = inspect(&unsigned, &t).unwrap();
        assert_eq!(info.trust, Trust::Developer { fingerprint: key.fingerprint() });
        assert_eq!(info.manifest.id, "meldori.vignette");

        let root = t.join("plugins");
        install(&unsigned, &root).unwrap();
        install(&unsigned, &root).unwrap(); // Ersetzen klappt
        let r = Registry::load(&[(root.clone(), Origin::User)]);
        assert!(r.errors().is_empty(), "{:?}", r.errors());
        assert_eq!(r.get("meldori.vignette").unwrap().trust, info.trust);
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 1, "keine Reste von Hilfsordnern");

        // Installiertes Plugin nachträglich verändert → wird nicht geladen
        let shader = root.join("meldori.vignette/shader.wgsl");
        std::fs::write(&shader, std::fs::read_to_string(&shader).unwrap() + "\n// verändert").unwrap();
        let r = Registry::load(&[(root.clone(), Origin::User)]);
        assert!(r.get("meldori.vignette").is_none());
        assert!(r.errors()[0].message.contains("Signatur"));

        uninstall(&root, "meldori.vignette").unwrap();
        assert!(uninstall(&root, "../plugins").is_err());
        assert!(!root.join("meldori.vignette").exists());
    }

    fn zip_with(path: &Path, entries: &[(&str, &[u8])]) {
        let mut z = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
        for (name, data) in entries {
            z.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
            z.write_all(data).unwrap();
        }
        z.finish().unwrap();
    }

    #[test]
    fn catalog_countersignature() {
        let t = temp("catalog");
        let (dev, cat, other) = (DeveloperKey::generate(), DeveloperKey::generate(), DeveloperKey::generate());
        let unsigned = t.join("u.meldpack");
        pack_dir(&vignette(), &unsigned, None).unwrap();
        assert!(countersign(&unsigned, &cat).is_err(), "nur entwicklersignierte Pakete");

        let p = t.join("p.meldpack");
        pack_dir(&vignette(), &p, Some(&dev)).unwrap();
        countersign(&p, &cat).unwrap();
        set_catalog_keys(vec![]);
        assert!(matches!(inspect(&p, &t).unwrap().trust, Trust::Developer { .. }), "unbekannter Katalog zählt nicht");
        set_catalog_keys(vec![other.public_hex(), cat.public_hex()]);
        assert_eq!(inspect(&p, &t).unwrap().trust, Trust::Catalog { fingerprint: dev.fingerprint() });

        // Gegenzeichnung eines anderen Entwicklers darf nicht übertragbar sein
        let (files, sigs) = read_zip(&p).unwrap();
        let mut sigs: Signatures = serde_json::from_slice(&sigs.unwrap()).unwrap();
        sigs.developer = Some(other.sign(&files));
        let forged = t.join("f.meldpack");
        write_zip(&forged, &files, Some(&sigs)).unwrap();
        assert!(matches!(inspect(&forged, &t), Err(PackError::BadSignature)));

        assert!(verify_bytes(&cat.public_hex(), b"index", &cat.sign_bytes(b"index")));
        assert!(!verify_bytes(&cat.public_hex(), b"index!", &cat.sign_bytes(b"index")));
        set_catalog_keys(vec![]);
    }

    #[test]
    fn rejects_tampered_and_malicious_packs() {
        let t = temp("bad");
        let key = DeveloperKey::generate();
        let good = t.join("g.meldpack");
        pack_dir(&vignette(), &good, Some(&key)).unwrap();

        // Signiert, dann Shader im Paket ausgetauscht
        let (mut files, sigs) = read_zip(&good).unwrap();
        files.get_mut("shader.wgsl").unwrap().extend_from_slice(b"\n// x");
        let tampered = t.join("t.meldpack");
        let mut entries: Vec<(&str, &[u8])> = files.iter().map(|(k, v)| (k.as_str(), v.as_slice())).collect();
        let sigs = sigs.unwrap();
        entries.push((SIGNATURES, &sigs));
        zip_with(&tampered, &entries);
        assert!(matches!(inspect(&tampered, &t), Err(PackError::BadSignature)));
        assert!(matches!(install(&tampered, &t.join("p")), Err(PackError::BadSignature)));

        let evil = t.join("e.meldpack");
        zip_with(&evil, &[("manifest.json", b"{}"), ("../../evil.json", b"x")]);
        assert!(inspect(&evil, &t).unwrap_err().to_string().contains("nicht erlaubt"));

        let exe = t.join("x.meldpack");
        zip_with(&exe, &[("manifest.json", b"{}"), ("run.exe", b"MZ")]);
        assert!(install(&exe, &t.join("p")).is_err());

        let notzip = t.join("n.meldpack");
        std::fs::write(&notzip, b"hallo").unwrap();
        assert!(inspect(&notzip, &t).unwrap_err().to_string().contains("Keine gültige"));

        let broken_shader = t.join("s.meldpack");
        let manifest = std::fs::read(vignette().join("manifest.json")).unwrap();
        zip_with(&broken_shader, &[("manifest.json", &manifest), ("shader.wgsl", b"fn effect(uv: vec2<f32>) -> vec4<f32> { return 1; }")]);
        assert!(install(&broken_shader, &t.join("p")).unwrap_err().to_string().contains("Shader"));
        assert!(!t.join("p/meldori.vignette").exists());
    }
}
