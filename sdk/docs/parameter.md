# Parameter

Parameter stehen in `manifest.json` unter `params`. Meldori baut daraus automatisch die Regler im
Inspektor. Jeder Parameter lässt sich mit Keyframes animieren, außer du setzt
`"animatable": false`.

```json
{ "id": "amount", "type": "float", "min": 0, "max": 1, "default": 0.5, "label": { "de": "Stärke", "en": "Amount" } }
```

- `id`: beginnt mit einem Kleinbuchstaben, danach nur `a–z`, `0–9` und `_`, höchstens 32 Zeichen.
  Im Shader liest du den Wert als `params.<id>`.
- Nicht erlaubt sind WGSL-Schlüsselwörter (`fn`, `let`, `if` …) und `frame`, `params`, `src`, `src_b`,
  `src_sampler`, `effect`.
- `label`: Beschriftung pro Sprache. Fehlt eine Sprache, nimmt Meldori Englisch.

## Typen

| `type` | Felder | Im Shader | Wert |
|---|---|---|---|
| `float` | `min`, `max`, `default`, optional `step` | `f32` | Zahl im Bereich |
| `int` | `min`, `max`, `default` | `f32` | ganze Zahl |
| `bool` | `default` | `f32` | 0 oder 1 |
| `enum` | `options: [{ "label": {…} }, …]`, `default` (Index) | `f32` | 0, 1, 2 … |
| `angle` | `default` (Grad) | `f32` | **Bogenmaß** |
| `color` | `default` (`#rrggbb` oder `#rrggbbaa`) | `vec4<f32>` | RGBA 0–1 |
| `point` | `default: [x, y]` | `vec2<f32>` | 0–1 relativ zum Bild |

Beispiele zum Vergleichen:

```wgsl
if (params.invert > 0.5) { … }               // bool
let mode = i32(params.mode + 0.5);           // enum
let dir = vec2<f32>(cos(params.angle), sin(params.angle));
let d = distance(uv, params.center);         // point
```

## Werte in der Vorschau des SDK

`meldori-plugin preview` nimmt die Standardwerte. Mit `--set` überschreibst du sie:

```
--set amount=0.8   --set color=#ffcc00   --set center=0.3,0.7   --set invert=true
```
