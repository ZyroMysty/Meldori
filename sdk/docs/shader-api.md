# Shader-API (apiVersion 1)

Dein Shader enthält genau eine Pflichtfunktion:

```wgsl
fn effect(uv: vec2<f32>) -> vec4<f32>
```

Meldori ruft sie für jedes Pixel auf. `uv` läuft von `(0, 0)` oben links bis `(1, 1)` unten rechts.
Du gibst die Farbe als RGBA zwischen 0 und 1 zurück. Behalte das Alpha des Quellbilds (`c.a`) bei, damit
durchsichtige Bereiche, z. B. bei Text, durchsichtig bleiben.

## Was der Shader bekommt

Diese Teile stellt Meldori vor deinen Code. Du musst sie nicht selbst schreiben:

| Name | Typ | Bedeutung |
|---|---|---|
| `sample_src(uv)` | `vec4<f32>` | Quellbild an der Stelle `uv`, bei Übergängen Bild A |
| `sample_b(uv)` | `vec4<f32>` | nur bei Übergängen: Bild B |
| `params.<id>` | siehe [Parameter](parameter.md) | aktuelle Werte deiner Parameter, auch animiert |
| `frame.resolution` | `vec2<f32>` | Bildgröße in Pixeln |
| `frame.time` | `f32` | Zeit in Sekunden ab Clip-Anfang |
| `frame.progress` | `f32` | nur bei Übergängen: 0 (nur A) bis 1 (nur B) |
| `frame.pass_index` | `u32` | Nummer des aktuellen Durchgangs, ab 0 |

Ein Pixel in uv-Einheiten ist `1.0 / frame.resolution`.

## Die drei Arten

- **`video-effect`** verändert das Bild eines Clips. Mehrere Effekte laufen nacheinander, und
  jeder bekommt das Ergebnis des vorigen als `sample_src`.
- **`transition`** mischt das Ende eines Clips (`sample_src`) mit dem Anfang des nächsten
  (`sample_b`). `frame.progress` läuft über die Dauer des Übergangs von 0 nach 1.
- **`generator`** erzeugt ein Bild ohne Quelle, zum Beispiel einen Farbverlauf oder Formen.
  `sample_src` ist dort durchsichtig.

## Mehrere Durchgänge

Mit `"passes": 2` (höchstens 4) im Manifest läuft dein Shader mehrmals. Ab dem zweiten
Durchgang liefert `sample_src` das Ergebnis des vorigen. Typisches Beispiel: eine Unschärfe, im
ersten Durchgang waagrecht, im zweiten senkrecht (siehe `plugins-builtin/gaussian-blur`).

```wgsl
var dir = vec2<f32>(1.0, 0.0);
if (frame.pass_index == 1u) { dir = vec2<f32>(0.0, 1.0); }
```

## Verbotene Namen

Diese Namen gehören Meldori und dürfen in deinem Code nicht vorkommen: `meldori_vs`, `meldori_fs`,
`MeldoriVsOut`, `Params`, `Frame`, `src`, `src_b`, `src_sampler`, `params`, `frame`, `sample_src`
und `sample_b`.

## Sicherheit und Leistung

- Meldori prüft den Shader vor dem Laden mit dem gleichen Prüfer, den WebGPU verwendet (naga).
  Ungültige Shader werden mit Fehlermeldung abgelehnt und nie an die Grafikkarte gegeben.
- Ein Shader, der wiederholt länger als eine Sekunde pro Bild braucht oder die Grafikkarte
  zurücksetzt, wird automatisch abgeschaltet. Vermeide deshalb große Schleifen, am besten unter
  etwa 64 Texturzugriffe pro Pixel.
- Stürzt Meldori nach dem Laden eines Plugins ab, startet die App beim nächsten Mal im
  abgesicherten Modus ohne eigene Plugins.
