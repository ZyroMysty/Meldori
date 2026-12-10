//! Plugin-Katalog (Meldori Hub): Index laden und prüfen, Pakete herunterladen, Sperrliste, Updates.
//!
//! Ein Katalog ist ein Ort mit `index.json`, `index.json.sig` und den Paketen. Das kann ein Ordner
//! auf der Festplatte sein (zum Testen) oder eine Web-Adresse (später GitHub Pages o. Ä.).
//! Der Index ist mit dem Katalog-Schlüssel signiert; jedes Paket trägt die Gegenzeichnung des
//! Katalogs. Die App installiert aus dem Katalog nur, wenn **beides** stimmt und die SHA-256 des
//! geladenen Pakets zum Index passt.
//!
//! Die Funktionen unter „Pflege“ benutzt das Werkzeug `meldori-catalog` (und später eine Action).

pub mod model;

use editor_plugin_api::{Localized, PluginKind, SUPPORTED_API, parse_version};
use editor_plugins::pack::{self, DeveloperKey, PackInfo, Trust};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

/// HTTP-Client mit Windows-TLS (ureq nimmt sonst Rustls, das hier nicht mitgebaut ist → Absturz).
pub fn http() -> ureq::Agent {
    let tls = ureq::tls::TlsConfig::builder().provider(ureq::tls::TlsProvider::NativeTls).build();
    ureq::Agent::config_builder().tls_config(tls).build().into()
}


pub const INDEX: &str = "index.json";
pub const INDEX_SIG: &str = "index.json.sig";
const MAX_INDEX: u64 = 5 * 1024 * 1024;
const MAX_PACK: u64 = 50 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum CatalogError {
    #[error("Katalog nicht erreichbar: {0}")]
    Fetch(String),
    #[error("Katalog-Signatur ungültig – der Index wird nicht benutzt")]
    BadSignature,
    #[error("Katalog ungültig: {0}")]
    Invalid(String),
    #[error("Paket passt nicht zum Katalog (Prüfsumme oder Größe)")]
    Mismatch,
    #[error("{0}")]
    Pack(#[from] pack::PackError),
    #[error("Datei: {0}")]
    Io(#[from] std::io::Error),
}

// ---------------------------------------------------------------- Format

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Index {
    pub format_version: u32,
    pub generated: String,
    pub plugins: Vec<Entry>,
    #[serde(default)]
    pub revoked: Vec<Revoked>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub id: String,
    pub name: Localized,
    pub kind: PluginKind,
    #[serde(default)]
    pub category: Option<String>,
    pub author: String,
    /// Fingerabdruck des Entwickler-Schlüssels
    pub developer: String,
    #[serde(default)]
    pub verified_author: bool,
    #[serde(default)]
    pub description: Option<Localized>,
    #[serde(default)]
    pub tags: Vec<String>,
    pub latest: String,
    pub versions: Vec<Version>,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub preview: Option<String>,
    #[serde(default)]
    pub downloads: u64,
    /// Zusätzlicher Download nach der Installation (Modell-Plugins), Bytes
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub download_size: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Version {
    pub version: String,
    pub api_version: u32,
    #[serde(default)]
    pub min_app_version: Option<String>,
    /// Absolute Adresse oder Pfad relativ zum Index
    pub url: String,
    pub sha256: String,
    pub size: u64,
    pub published: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Revoked {
    pub id: String,
    /// Gesperrte Versionen, `"*"` = alle
    pub versions: Vec<String>,
    pub reason: String,
}

impl Index {
    pub fn entry(&self, id: &str) -> Option<&Entry> {
        self.plugins.iter().find(|e| e.id == id)
    }

    /// Ist diese Version gesperrt?
    pub fn revoked(&self, id: &str, version: &str) -> Option<&Revoked> {
        self.revoked.iter().find(|r| r.id == id && r.versions.iter().any(|v| v == "*" || v == version))
    }

    /// Neueste Version, die diese App laden kann und die nicht gesperrt ist.
    pub fn best_version(&self, id: &str, app_version: &str) -> Option<&Version> {
        let app = parse_version(app_version);
        self.entry(id)?
            .versions
            .iter()
            .filter(|v| SUPPORTED_API.contains(&v.api_version))
            .filter(|v| v.min_app_version.as_deref().is_none_or(|m| parse_version(m) <= app))
            .filter(|v| self.revoked(id, &v.version).is_none())
            .max_by_key(|v| parse_version(&v.version))
    }
}

/// Öffentliche Schlüssel der Kataloge, denen die App vertraut (fest eingebaut).
/// Nur in Debug-Builds kommt ein Testschlüssel aus `MELDORI_TEST_CATALOG_KEY` dazu.
pub fn builtin_keys() -> Vec<String> {
    let mut keys: Vec<String> = include_str!("../catalog-keys.txt").lines().map(str::trim).filter(|l| l.len() == 64).map(String::from).collect();
    if cfg!(debug_assertions)
        && let Ok(k) = std::env::var("MELDORI_TEST_CATALOG_KEY")
    {
        keys.push(k.trim().to_string());
    }
    keys
}

// ---------------------------------------------------------------- Laden

fn is_web(loc: &str) -> bool {
    loc.starts_with("https://") || loc.starts_with("http://")
}

fn local_path(loc: &str) -> PathBuf {
    PathBuf::from(loc.strip_prefix("file:///").or_else(|| loc.strip_prefix("file://")).unwrap_or(loc))
}

/// Adresse einer Datei im Katalog: absolute Adressen bleiben, relative hängen am Katalog-Ort.
pub fn resolve(catalog: &str, url: &str) -> String {
    if is_web(url) || Path::new(url).is_absolute() {
        return url.to_string();
    }
    if url.contains("..") {
        return String::new(); // nie aus dem Katalog hinaus
    }
    if is_web(catalog) {
        format!("{}/{}", catalog.trim_end_matches('/'), url)
    } else {
        local_path(catalog).join(url).to_string_lossy().into_owned()
    }
}

/// Liest eine Datei aus dem Katalog (Ordner oder Web), höchstens `limit` Bytes.
pub fn fetch(loc: &str, limit: u64) -> Result<Vec<u8>, CatalogError> {
    use std::io::Read;
    if loc.is_empty() {
        return Err(CatalogError::Invalid("leere Adresse".into()));
    }
    let mut out = vec![];
    if is_web(loc) {
        let resp = http().get(loc).call().map_err(|e| CatalogError::Fetch(e.to_string()))?;
        resp.into_body().into_reader().take(limit + 1).read_to_end(&mut out).map_err(|e| CatalogError::Fetch(e.to_string()))?;
    } else {
        std::fs::File::open(local_path(loc)).map_err(|e| CatalogError::Fetch(format!("{loc}: {e}")))?.take(limit + 1).read_to_end(&mut out)?;
    }
    if out.len() as u64 > limit {
        return Err(CatalogError::Invalid("Datei zu groß".into()));
    }
    Ok(out)
}

/// Prüft Signatur und Format eines Index.
pub fn parse_signed(index: &[u8], sig: &[u8], keys: &[String]) -> Result<Index, CatalogError> {
    let sig = String::from_utf8_lossy(sig);
    if !keys.iter().any(|k| pack::verify_bytes(k, index, &sig)) {
        return Err(CatalogError::BadSignature);
    }
    let idx: Index = serde_json::from_slice(index).map_err(|e| CatalogError::Invalid(e.to_string()))?;
    if idx.format_version != 1 {
        return Err(CatalogError::Invalid(format!("Formatversion {} wird nicht unterstützt", idx.format_version)));
    }
    Ok(idx)
}

/// Geladener, geprüfter Index samt Rohdaten (zum Zwischenspeichern für unterwegs).
pub struct Loaded {
    pub index: Index,
    pub raw: Vec<u8>,
    pub sig: Vec<u8>,
}

/// Index von einem Katalog-Ort laden und prüfen.
pub fn load(catalog: &str, keys: &[String]) -> Result<Loaded, CatalogError> {
    let raw = fetch(&resolve(catalog, INDEX), MAX_INDEX)?;
    let sig = fetch(&resolve(catalog, INDEX_SIG), 4096)?;
    let index = parse_signed(&raw, &sig, keys)?;
    Ok(Loaded { index, raw, sig })
}

fn sha256_hex(data: &[u8]) -> String {
    pack::hex(&Sha256::digest(data))
}

/// Lädt ein Paket aus dem Katalog, prüft Größe, SHA-256 und die Katalog-Gegenzeichnung und
/// installiert es nach `plugins_root`. `scratch` = Ordner für die Zwischendatei.
pub fn install(catalog: &str, index: &Index, id: &str, app_version: &str, plugins_root: &Path, scratch: &Path) -> Result<PackInfo, CatalogError> {
    let v = index.best_version(id, app_version).ok_or_else(|| CatalogError::Invalid(format!("Keine passende Version von {id}")))?;
    let data = fetch(&resolve(catalog, &v.url), MAX_PACK.min(v.size))?;
    if data.len() as u64 != v.size || !sha256_hex(&data).eq_ignore_ascii_case(&v.sha256) {
        return Err(CatalogError::Mismatch);
    }
    std::fs::create_dir_all(scratch)?;
    let tmp = scratch.join(format!("download-{}-{}.meldpack", id, std::process::id()));
    std::fs::write(&tmp, &data)?;
    let result = (|| {
        let info = pack::inspect(&tmp, scratch)?;
        if !matches!(info.trust, Trust::Catalog { .. }) {
            return Err(CatalogError::Invalid("Paket ist nicht vom Katalog gegengezeichnet".into()));
        }
        if info.manifest.id != id || info.manifest.version != v.version {
            return Err(CatalogError::Mismatch);
        }
        Ok(pack::install(&tmp, plugins_root)?)
    })();
    let _ = std::fs::remove_file(&tmp);
    result
}

// ---------------------------------------------------------------- Pflege (Werkzeug)

/// Heutiges Datum (UTC) als JJJJ-MM-TT, ohne Zusatz-Bibliothek.
pub fn today() -> String {
    let days = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() / 86_400).unwrap_or(0) as i64;
    // Algorithmus „civil_from_days“ (H. Hinnant)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

fn read_index(dir: &Path) -> Result<Index, CatalogError> {
    let raw = std::fs::read(dir.join(INDEX))?;
    serde_json::from_slice(&raw).map_err(|e| CatalogError::Invalid(e.to_string()))
}

/// Index schreiben und signieren.
pub fn write_index(dir: &Path, index: &mut Index, key: &DeveloperKey) -> Result<(), CatalogError> {
    index.generated = today();
    let raw = serde_json::to_vec_pretty(index).unwrap();
    std::fs::write(dir.join(INDEX), &raw)?;
    std::fs::write(dir.join(INDEX_SIG), key.sign_bytes(&raw))?;
    Ok(())
}

/// Leeren Katalog anlegen.
pub fn init(dir: &Path, key: &DeveloperKey) -> Result<(), CatalogError> {
    if dir.join(INDEX).exists() {
        return Err(CatalogError::Invalid("Hier liegt schon ein Katalog".into()));
    }
    std::fs::create_dir_all(dir.join("packages"))?;
    write_index(dir, &mut Index { format_version: 1, generated: String::new(), plugins: vec![], revoked: vec![] }, key)
}

/// Prüft ein eingereichtes Paket, zeichnet es gegen und nimmt es in den Katalog auf.
pub fn add(dir: &Path, submitted: &Path, key: &DeveloperKey) -> Result<Entry, CatalogError> {
    let mut index = read_index(dir)?;
    // Prüfung wie in der App: Dateien, Größen, Manifest, Shader/WASM, Entwickler-Signatur
    let info = pack::inspect(submitted, &std::env::temp_dir())?;
    let (Trust::Developer { fingerprint } | Trust::Catalog { fingerprint }) = info.trust else {
        return Err(CatalogError::Invalid("Paket muss vom Entwickler signiert sein (meldori-plugin pack --sign)".into()));
    };
    let m = info.manifest;
    if let Some(e) = index.entry(&m.id) {
        if e.developer != fingerprint {
            return Err(CatalogError::Invalid(format!("{} gehört einem anderen Entwickler-Schlüssel ({})", m.id, e.developer)));
        }
        if e.versions.iter().any(|v| v.version == m.version) {
            return Err(CatalogError::Invalid(format!("Version {} gibt es schon – bitte Version erhöhen", m.version)));
        }
    }
    let file = format!("packages/{}-{}.meldpack", m.id, m.version);
    let dest = dir.join(&file);
    std::fs::create_dir_all(dest.parent().unwrap())?;
    std::fs::copy(submitted, &dest)?;
    pack::countersign(&dest, key)?;
    let data = std::fs::read(&dest)?;
    let version = Version {
        version: m.version.clone(),
        api_version: m.api_version,
        min_app_version: None,
        url: file,
        sha256: sha256_hex(&data),
        size: data.len() as u64,
        published: today(),
    };
    let pos = index.plugins.iter().position(|e| e.id == m.id);
    let mut entry = pos.map(|i| index.plugins.remove(i)).unwrap_or_else(|| Entry {
        id: m.id.clone(),
        name: m.name.clone(),
        kind: m.kind,
        category: None,
        author: m.author.name.clone(),
        developer: fingerprint.clone(),
        verified_author: false,
        description: None,
        tags: vec![],
        latest: String::new(),
        versions: vec![],
        icon: None,
        preview: None,
        downloads: 0,
        download_size: None,
    });
    entry.name = m.name;
    entry.kind = m.kind;
    entry.category = m.category;
    entry.tags = m.tags;
    entry.author = m.author.name;
    entry.download_size = m.model.as_ref().map(|x| x.size);
    entry.versions.push(version);
    entry.versions.sort_by_key(|v| std::cmp::Reverse(parse_version(&v.version)));
    entry.latest = entry.versions[0].version.clone();
    index.plugins.push(entry.clone());
    index.plugins.sort_by(|a, b| a.id.cmp(&b.id));
    write_index(dir, &mut index, key)?;
    Ok(entry)
}

/// Plugin (oder einzelne Versionen) sperren. Installierte Kopien werden in der App abgeschaltet.
pub fn revoke(dir: &Path, id: &str, versions: Vec<String>, reason: &str, key: &DeveloperKey) -> Result<(), CatalogError> {
    let mut index = read_index(dir)?;
    index.revoked.retain(|r| r.id != id);
    index.revoked.push(Revoked { id: id.into(), versions: if versions.is_empty() { vec!["*".into()] } else { versions }, reason: reason.into() });
    write_index(dir, &mut index, key)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Die vertrauten Katalog-Schlüssel sind global → Tests mit Schlüsseln nacheinander.
    static KEYS: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("meldori-catalog-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn builtin(slug: &str) -> PathBuf {
        editor_plugins::builtin_dir_in_repo().join(slug)
    }

    /// Ein Plugin mit anderer ID (Kopie eines mitgelieferten), als Paket vom Entwickler signiert.
    fn submission(t: &Path, slug: &str, id: &str, version: &str, dev: &DeveloperKey) -> PathBuf {
        let src = t.join(format!("src-{id}-{version}"));
        std::fs::create_dir_all(&src).unwrap();
        for f in std::fs::read_dir(builtin(slug)).unwrap().flatten() {
            std::fs::copy(f.path(), src.join(f.file_name())).unwrap();
        }
        let mut m: serde_json::Value = serde_json::from_slice(&std::fs::read(src.join("manifest.json")).unwrap()).unwrap();
        m["id"] = id.into();
        m["version"] = version.into();
        std::fs::write(src.join("manifest.json"), m.to_string()).unwrap();
        let out = t.join(format!("{id}-{version}.meldpack"));
        pack::pack_dir(&src, &out, Some(dev)).unwrap();
        out
    }

    #[test]
    fn date_format() {
        let d = today();
        assert_eq!(d.len(), 10);
        assert!(d.starts_with("20"));
    }

    #[test]
    fn full_catalog_roundtrip() {
        let t = temp("roundtrip");
        let _g = KEYS.lock().unwrap_or_else(|e| e.into_inner());
        let (cat, dev, stranger) = (DeveloperKey::generate(), DeveloperKey::generate(), DeveloperKey::generate());
        pack::set_catalog_keys(vec![cat.public_hex()]);
        let dir = t.join("katalog");
        init(&dir, &cat).unwrap();

        // Aufnehmen: unsigniert abgelehnt, signiert angenommen, gleiche Version doppelt abgelehnt
        let unsigned = t.join("u.meldpack");
        pack::pack_dir(&builtin("vignette"), &unsigned, None).unwrap();
        assert!(add(&dir, &unsigned, &cat).unwrap_err().to_string().contains("signiert"));
        let v1 = submission(&t, "vignette", "dev.test.vig", "1.0.0", &dev);
        add(&dir, &v1, &cat).unwrap();
        assert!(add(&dir, &v1, &cat).unwrap_err().to_string().contains("gibt es schon"));
        // Fremder Schlüssel darf keine neue Version derselben ID einreichen
        let hijack = submission(&t, "vignette", "dev.test.vig", "2.0.0", &stranger);
        assert!(add(&dir, &hijack, &cat).unwrap_err().to_string().contains("anderen Entwickler"));
        let v11 = submission(&t, "vignette", "dev.test.vig", "1.1.0", &dev);
        let e = add(&dir, &v11, &cat).unwrap();
        assert_eq!(e.latest, "1.1.0");

        // App-Seite: laden, beste Version, installieren
        let keys = vec![cat.public_hex()];
        let loc = dir.to_string_lossy().to_string();
        let idx = load(&loc, &keys).unwrap().index;
        assert_eq!(idx.best_version("dev.test.vig", "0.1.0").unwrap().version, "1.1.0");
        let root = t.join("plugins");
        let info = install(&loc, &idx, "dev.test.vig", "0.1.0", &root, &t.join("tmp")).unwrap();
        assert_eq!(info.manifest.version, "1.1.0");
        assert_eq!(info.trust, Trust::Catalog { fingerprint: dev.fingerprint() });
        let reg = editor_plugins::Registry::load(&[(root.clone(), editor_plugins::Origin::User)]);
        assert!(matches!(reg.get("dev.test.vig").unwrap().trust, Trust::Catalog { .. }));

        // Sperren: 1.1.0 gesperrt → beste Version fällt auf 1.0.0 zurück; "*" sperrt alles
        revoke(&dir, "dev.test.vig", vec!["1.1.0".into()], "Fehler", &cat).unwrap();
        let idx = load(&loc, &keys).unwrap().index;
        assert!(idx.revoked("dev.test.vig", "1.1.0").is_some());
        assert_eq!(idx.best_version("dev.test.vig", "0.1.0").unwrap().version, "1.0.0");
        revoke(&dir, "dev.test.vig", vec![], "schädlich", &cat).unwrap();
        let idx = load(&loc, &keys).unwrap().index;
        assert!(idx.best_version("dev.test.vig", "0.1.0").is_none());
        assert_eq!(idx.revoked("dev.test.vig", "1.0.0").unwrap().reason, "schädlich");

        // Falscher Schlüssel / veränderter Index → abgelehnt
        assert!(matches!(load(&loc, &[stranger.public_hex()]), Err(CatalogError::BadSignature)));
        let mut raw = std::fs::read(dir.join(INDEX)).unwrap();
        raw.extend_from_slice(b" ");
        std::fs::write(dir.join(INDEX), raw).unwrap();
        assert!(matches!(load(&loc, &keys), Err(CatalogError::BadSignature)));
        pack::set_catalog_keys(vec![]);
    }

    #[test]
    fn rejects_swapped_or_unsigned_packages() {
        let t = temp("swap");
        let _g = KEYS.lock().unwrap_or_else(|e| e.into_inner());
        let (cat, dev) = (DeveloperKey::generate(), DeveloperKey::generate());
        pack::set_catalog_keys(vec![cat.public_hex()]);
        let dir = t.join("k");
        init(&dir, &cat).unwrap();
        add(&dir, &submission(&t, "vignette", "dev.test.a", "1.0.0", &dev), &cat).unwrap();
        let loc = dir.to_string_lossy().to_string();
        let keys = vec![cat.public_hex()];
        let idx = load(&loc, &keys).unwrap().index;
        // Paket auf dem Server ausgetauscht → Prüfsumme passt nicht
        let file = dir.join(&idx.plugins[0].versions[0].url);
        let other = submission(&t, "mirror", "dev.test.a", "1.0.0", &dev);
        std::fs::copy(&other, &file).unwrap();
        let err = install(&loc, &idx, "dev.test.a", "0.1.0", &t.join("p"), &t.join("tmp")).unwrap_err();
        assert!(matches!(err, CatalogError::Mismatch), "{err}");
        assert!(!t.join("p").join("dev.test.a").exists());
        assert_eq!(resolve("https://x.org/hub/", "packages/a.meldpack"), "https://x.org/hub/packages/a.meldpack");
        assert_eq!(resolve("https://x.org/hub", "../geheim"), "");
        pack::set_catalog_keys(vec![]);
    }
}
