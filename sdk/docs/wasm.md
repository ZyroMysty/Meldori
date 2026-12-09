# WebAssembly-Plugins (apiVersion 1)

Audio-Effekte und Generatoren, die mehr als ein Shader brauchen, laufen als **WebAssembly** in einer
Sandbox. Ein Modul darf **nichts importieren**. Es kann also weder Dateien noch Netzwerk noch sonst
etwas erreichen und rechnet nur mit den Daten, die Meldori in seinen Speicher legt.

## Schnellstart mit Rust

Einmalig das WebAssembly-Ziel installieren:

```
rustup target add wasm32-unknown-unknown
```

Dann:

```
meldori-plugin new audio-effect dev.dein-name.leiser
meldori-plugin build leiser
meldori-plugin preview leiser --set gain=-12
```

- `new` legt ein Rust-Crate an: `Cargo.toml`, `src/lib.rs` und `plugin/manifest.json`.
- `build` übersetzt es und legt `plugin/plugin.wasm` daneben.
- `preview` schreibt `plugin/preview.wav`, erst den Testton ohne, dann mit Effekt. Dazu zeigt es
  Pegel und Rechenzeit.

Als Entwickler-Ordner wählst du in Meldori den Unterordner `plugin/`. Nach jedem `build` lädt
Meldori das Plugin neu.

Generatoren entstehen genauso mit `new wasm-generator`, ihre Vorschau ist eine PNG-Datei.

Das Hilfs-Crate `meldori-plugin-sdk` erzeugt alle Exporte. Du schreibst nur:

```rust
use meldori_plugin_sdk::{AudioEffect, audio_effect};

struct Leiser;

impl AudioEffect for Leiser {
    fn new(_sample_rate: u32, _channels: usize) -> Self { Leiser }
    fn process(&mut self, buf: &mut [f32], _channels: usize, params: &[f32]) {
        for s in buf { *s *= params[0]; }
    }
    fn reset(&mut self) {}
}

audio_effect!(Leiser);
```

Größere Beispiele: `plugins-src/` (Hall, Echo, Equalizer, Kompressor, Sternenhimmel).

## Manifest

```json
{
  "kind": "audio-effect",
  "entry": { "wasm": "plugin.wasm" },
  "params": [ … ]
}
```

- Ein `audio-effect` braucht `entry.wasm`.
- Ein `generator` hat entweder `entry.shader` oder `entry.wasm`.
- Parameter funktionieren wie bei Shadern (siehe [Parameter](parameter.md)). Das Plugin bekommt die
  Werte als `f32`-Liste in der Reihenfolge des Manifests: eine Farbe belegt 4 Werte, ein Punkt 2,
  alle anderen Typen 1. Winkel kommen hier in **Grad**.

## Die Schnittstelle ohne Rust

Jede Sprache, die nach `wasm32` übersetzt (C, Zig, AssemblyScript …), kann diese Exporte selbst
anbieten. Zeiger sind Adressen im eigenen Speicher (`memory`).

**Audio-Effekt**

| Export | Signatur | Aufgabe |
|---|---|---|
| `memory` | Speicher | |
| `meldori_init` | `(sample_rate: i32, channels: i32, max_frames: i32) -> i32` | vorbereiten; 0 = ok |
| `meldori_params` | `() -> i32` | Adresse für die Parameterwerte (`f32`) |
| `meldori_buffer` | `() -> i32` | Adresse eines Puffers für `max_frames × channels` `f32` |
| `meldori_process` | `(frames: i32)` | Puffer an Ort und Stelle bearbeiten (verschränkt: L R L R …) |
| `meldori_reset` | `()` | Zustand löschen (nach einem Sprung in der Timeline) |

Meldori schreibt vor jedem Block die Parameter und die Samples (−1 bis 1) in den Speicher, ruft
`meldori_process` auf und liest den Puffer zurück. Werte, die keine Zahl sind (NaN, unendlich),
werden zu 0 und große Werte auf ±4 begrenzt.

**Generator**

| Export | Signatur | Aufgabe |
|---|---|---|
| `memory` | Speicher | |
| `meldori_params` | `() -> i32` | Adresse für die Parameterwerte |
| `meldori_render` | `(width: i32, height: i32, time: f32) -> i32` | Bild erzeugen, Adresse von `width × height × 4` Bytes RGBA zurückgeben |

`time` sind Sekunden ab Clip-Anfang. Gerendert wird in der Größe der Vorschau bzw. des Exports.

## Grenzen

| | Audio-Effekt | Generator |
|---|---|---|
| Speicher | 64 MB | 256 MB |
| Zeit pro Aufruf | 250 ms pro Block (1024 Samples ≈ 21 ms Ton) | 1 s pro Bild |
| Dateigröße | 8 MB | 8 MB |

Überschreitet ein Plugin eine Grenze, stürzt es ab oder rechnet endlos, bricht Meldori den Aufruf ab.
Das Plugin wird dann abgeschaltet und du bekommst einen Hinweis. Wiedergabe und Export laufen
ohne das Plugin weiter.

Damit der Ton nicht stockt, sollte ein Audio-Effekt **deutlich** schneller als Echtzeit rechnen.
`meldori-plugin preview` zeigt den Faktor an; Werte über 20× sind gut.
