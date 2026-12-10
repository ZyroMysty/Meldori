//! After-Effects-Effekt-Plugins (.aex), experimentell. Sie laufen nicht in Meldori selbst, sondern in
//! einem eigenen Hilfsprozess (`meldori-aex-host`): ein Absturz des Plugins reißt die App nicht mit.
//! Die Regler werden einmal ausgelesen und zwischengespeichert; gerechnet wird Bild für Bild über
//! stdin/stdout.

use crate::{Plugin, Origin};
use crate::pack::Trust;
use editor_plugin_api::{Author, Manifest, ParamSpec, PluginKind};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

/// Kennung der AE-Plugins: „ae.<dateiname>“.
pub fn plugin_id(path: &Path) -> String {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy().to_lowercase();
    let clean: String = stem.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    format!("ae.{clean}")
}

/// Hilfsprogramm neben der laufenden App.
pub fn helper_path() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let p = exe.parent()?.join("meldori-aex-host.exe");
    p.is_file().then_some(p)
}

/// Alle .aex in den Ordnern als Plugins (Regler aus dem Zwischenspeicher oder vom Hilfsprozess).
pub fn scan(dirs: &[PathBuf], cache: &Path) -> Vec<Result<Plugin, (PathBuf, String)>> {
    let Some(helper) = helper_path() else { return vec![] };
    let mut files = vec![];
    for d in dirs {
        let Ok(rd) = std::fs::read_dir(d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                // eine Ebene tiefer (z. B. „VideoCopilot\Saber.aex“)
                if let Ok(sub) = std::fs::read_dir(&p) {
                    files.extend(sub.flatten().map(|e| e.path()).filter(|p| is_aex(p)));
                }
            } else if is_aex(&p) {
                files.push(p);
            }
        }
    }
    files.into_iter().map(|f| load(&f, &helper, cache).map_err(|e| (f, e))).collect()
}

fn is_aex(p: &Path) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case("aex"))
}

fn load(file: &Path, helper: &Path, cache: &Path) -> Result<Plugin, String> {
    let meta = std::fs::metadata(file).map_err(|e| e.to_string())?;
    let stamp = format!("{}-{}", meta.len(), meta.modified().ok().and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs()));
    let id = plugin_id(file);
    let cached = cache.join(format!("{id}-{stamp}.json"));
    let json = match std::fs::read_to_string(&cached) {
        Ok(j) => j,
        Err(_) => {
            let out = Command::new(helper).arg("describe").arg(file).stdin(Stdio::null()).stderr(Stdio::null()).output().map_err(|e| e.to_string())?;
            if !out.status.success() {
                return Err("Plugin lässt sich nicht laden (After-Effects-Brücke)".into());
            }
            let j = String::from_utf8_lossy(&out.stdout).to_string();
            let _ = std::fs::create_dir_all(cache);
            let _ = std::fs::write(&cached, &j);
            j
        }
    };
    let v: serde_json::Value = serde_json::from_str(&json).map_err(|e| e.to_string())?;
    let params: Vec<ParamSpec> = serde_json::from_value(v["specs"].clone()).map_err(|e| e.to_string())?;
    let name = file.file_stem().unwrap_or_default().to_string_lossy().to_string();
    let manifest = Manifest {
        id,
        name: BTreeMap::from([("en".to_string(), name.clone()), ("de".to_string(), name)]),
        version: "1.0.0".into(),
        api_version: 1,
        kind: PluginKind::VideoEffect,
        author: Author { name: "After Effects".into(), url: None },
        license: None,
        category: Some("After Effects".into()),
        tags: vec![],
        entry: Default::default(),
        model: None,
        passes: 1,
        capabilities: vec![],
        params,
    };
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    stamp.hash(&mut h);
    Ok(Plugin { manifest, dir: file.parent().unwrap_or(file).to_path_buf(), origin: Origin::User, shader: String::new(), wasm: None, trust: Trust::Unsigned, content_hash: h.finish(), aex: Some(file.to_path_buf()), lut: None })
}

/// Laufender Hilfsprozess für ein Plugin.
pub struct AexProcess {
    child: Child,
    stdin: ChildStdin,
    stdout: ChildStdout,
}

impl AexProcess {
    pub fn start(file: &Path) -> Result<Self, String> {
        let helper = helper_path().ok_or("Hilfsprogramm meldori-aex-host.exe fehlt")?;
        let mut child = Command::new(helper).arg("serve").arg(file).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|e| e.to_string())?;
        let stdin = child.stdin.take().unwrap();
        let stdout = child.stdout.take().unwrap();
        Ok(Self { child, stdin, stdout })
    }

    /// Ein Bild rechnen. `values`: alle Regler (Kennung „p<n>“ → Komponenten), `frame` in 1/30 s.
    pub fn render(&mut self, rgba: &[u8], w: u32, h: u32, frame: i32, values: &BTreeMap<String, Vec<f64>>) -> Result<Vec<u8>, String> {
        let mut msg = Vec::with_capacity(rgba.len() + 256);
        msg.extend(w.to_le_bytes());
        msg.extend(h.to_le_bytes());
        msg.extend(frame.to_le_bytes());
        let vals: Vec<(u32, &Vec<f64>)> = values.iter().filter_map(|(k, v)| Some((k.strip_prefix('p')?.parse().ok()?, v))).collect();
        msg.extend((vals.len() as u32).to_le_bytes());
        for (i, v) in vals {
            msg.extend(i.to_le_bytes());
            msg.extend((v.len() as u32).to_le_bytes());
            for x in v {
                msg.extend(x.to_le_bytes());
            }
        }
        msg.extend_from_slice(rgba);
        let io = |e: std::io::Error| format!("After-Effects-Brücke: {e}");
        self.stdin.write_all(&msg).and_then(|_| self.stdin.flush()).map_err(io)?;
        let mut b = [0u8; 4];
        self.stdout.read_exact(&mut b).map_err(io)?;
        if u32::from_le_bytes(b) == 0 {
            let mut out = vec![0u8; rgba.len()];
            self.stdout.read_exact(&mut out).map_err(io)?;
            Ok(out)
        } else {
            self.stdout.read_exact(&mut b).map_err(io)?;
            let mut text = vec![0u8; u32::from_le_bytes(b) as usize];
            self.stdout.read_exact(&mut text).map_err(io)?;
            Err(String::from_utf8_lossy(&text).to_string())
        }
    }
}

impl Drop for AexProcess {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
