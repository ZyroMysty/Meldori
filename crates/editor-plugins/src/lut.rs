//! Farb-LUTs (.cube): jede Datei im LUT-Ordner wird ein Effekt „lut.<name>“ mit dem Regler „Stärke“.
//! Gerechnet wird auf der CPU (trilineare Interpolation), bevor das Bild in den Compositor geht.

use crate::pack::Trust;
use crate::{Origin, Plugin};
use editor_plugin_api::{Author, Manifest, ParamKind, ParamSpec, PluginKind};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// 3D-Farbtabelle: `size`³ Einträge, Rot läuft am schnellsten.
#[derive(Debug)]
pub struct Lut {
    pub size: usize,
    pub data: Vec<[f32; 3]>,
    min: [f32; 3],
    max: [f32; 3],
}

impl Lut {
    pub fn parse(text: &str) -> Result<Lut, String> {
        let (mut size, mut data) = (0usize, vec![]);
        let (mut min, mut max) = ([0.0f32; 3], [1.0f32; 3]);
        let three = |parts: &[&str]| -> Option<[f32; 3]> { Some([parts.first()?.parse().ok()?, parts.get(1)?.parse().ok()?, parts.get(2)?.parse().ok()?]) };
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let parts: Vec<&str> = line.split_whitespace().collect();
            match parts[0] {
                "LUT_3D_SIZE" => size = parts.get(1).and_then(|s| s.parse().ok()).ok_or("LUT_3D_SIZE ungültig")?,
                "LUT_1D_SIZE" => return Err("1D-LUTs werden nicht unterstützt".into()),
                "DOMAIN_MIN" => min = three(&parts[1..]).ok_or("DOMAIN_MIN ungültig")?,
                "DOMAIN_MAX" => max = three(&parts[1..]).ok_or("DOMAIN_MAX ungültig")?,
                "TITLE" | "LUT_3D_INPUT_RANGE" => {}
                _ => {
                    if let Some(v) = three(&parts) {
                        data.push(v);
                    }
                }
            }
        }
        if !(2..=256).contains(&size) || data.len() != size * size * size {
            return Err(format!("Keine gültige 3D-LUT ({} Werte bei Größe {size})", data.len()));
        }
        Ok(Lut { size, data, min, max })
    }

    fn at(&self, r: usize, g: usize, b: usize) -> [f32; 3] {
        self.data[r + self.size * (g + self.size * b)]
    }

    /// Farbe nachschlagen (Eingang 0–1), trilinear.
    pub fn lookup(&self, c: [f32; 3]) -> [f32; 3] {
        let n = (self.size - 1) as f32;
        let mut i = [0usize; 3];
        let mut f = [0f32; 3];
        for k in 0..3 {
            let x = ((c[k] - self.min[k]) / (self.max[k] - self.min[k]).max(1e-6)).clamp(0.0, 1.0) * n;
            i[k] = (x.floor() as usize).min(self.size - 2);
            f[k] = x - i[k] as f32;
        }
        let mut out = [0f32; 3];
        for (dr, wr) in [(0, 1.0 - f[0]), (1, f[0])] {
            for (dg, wg) in [(0, 1.0 - f[1]), (1, f[1])] {
                for (db, wb) in [(0, 1.0 - f[2]), (1, f[2])] {
                    let v = self.at(i[0] + dr, i[1] + dg, i[2] + db);
                    let w = wr * wg * wb;
                    for k in 0..3 {
                        out[k] += v[k] * w;
                    }
                }
            }
        }
        out
    }

    /// RGBA-Bild umfärben; `strength` 0–1 mischt mit dem Original.
    pub fn apply(&self, rgba: &mut [u8], strength: f32) {
        if strength <= 0.0 {
            return;
        }
        for px in rgba.chunks_mut(4) {
            let c = [px[0] as f32 / 255.0, px[1] as f32 / 255.0, px[2] as f32 / 255.0];
            let o = self.lookup(c);
            for k in 0..3 {
                let v = c[k] + (o[k] - c[k]) * strength;
                px[k] = (v.clamp(0.0, 1.0) * 255.0).round() as u8;
            }
        }
    }
}

/// Kennung „lut.<dateiname>“.
pub fn plugin_id(path: &Path) -> String {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy().to_lowercase();
    format!("lut.{}", stem.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect::<String>())
}

/// Alle .cube-Dateien im Ordner als Effekte.
pub fn scan(dir: &Path) -> Vec<Result<Plugin, (PathBuf, String)>> {
    let Ok(rd) = std::fs::read_dir(dir) else { return vec![] };
    let mut files: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("cube"))).collect();
    files.sort();
    files.into_iter().map(|f| load(&f).map_err(|e| (f, e))).collect()
}

pub fn load(file: &Path) -> Result<Plugin, String> {
    let meta = std::fs::metadata(file).map_err(|e| e.to_string())?;
    if meta.len() > 64 << 20 {
        return Err("LUT-Datei ist zu groß".into());
    }
    let lut = Lut::parse(&std::fs::read_to_string(file).map_err(|e| e.to_string())?)?;
    let name = file.file_stem().unwrap_or_default().to_string_lossy().to_string();
    let label = |de: &str, en: &str| BTreeMap::from([("de".to_string(), de.to_string()), ("en".to_string(), en.to_string())]);
    let manifest = Manifest {
        id: plugin_id(file),
        name: label(&name, &name),
        version: "1.0.0".into(),
        api_version: 1,
        kind: PluginKind::VideoEffect,
        author: Author { name: "LUT".into(), url: None },
        license: None,
        category: Some("LUT".into()),
        tags: vec![],
        entry: Default::default(),
        model: None,
        passes: 1,
        capabilities: vec![],
        params: vec![ParamSpec { id: "strength".into(), label: label("Stärke", "Strength"), kind: ParamKind::Float { min: 0.0, max: 100.0, default: 100.0, step: Some(1.0) }, animatable: true }],
    };
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (meta.len(), meta.modified().ok()).hash(&mut h);
    Ok(Plugin { manifest, dir: file.parent().unwrap_or(file).to_path_buf(), origin: Origin::User, shader: String::new(), wasm: None, trust: Trust::Unsigned, content_hash: h.finish(), aex: None, lut: Some(Arc::new(lut)) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_and_invert() {
        // 2er-LUT, die invertiert
        let mut text = String::from("TITLE \"Invert\"\nLUT_3D_SIZE 2\n");
        for b in 0..2 {
            for g in 0..2 {
                for r in 0..2 {
                    text += &format!("{} {} {}\n", 1 - r, 1 - g, 1 - b);
                }
            }
        }
        let lut = Lut::parse(&text).unwrap();
        let o = lut.lookup([0.25, 0.5, 1.0]);
        assert!((o[0] - 0.75).abs() < 1e-5 && (o[1] - 0.5).abs() < 1e-5 && o[2].abs() < 1e-5);
        let mut px = [255u8, 0, 0, 255];
        lut.apply(&mut px, 0.5);
        assert_eq!(px, [128, 128, 128, 255]);
    }
}
