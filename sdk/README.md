# Meldori SDK

Mit dem SDK baust du eigene Effekte, Übergänge, Generatoren und Audio-Effekte für Meldori. Ein
Plugin besteht aus einer Beschreibung (`manifest.json`) und entweder einem Shader (`shader.wgsl`,
die Shader-Sprache von WebGPU) oder einem WebAssembly-Modul (`plugin.wasm`, z. B. aus Rust). Es gibt
keinen nativen Code: ein Plugin kann weder auf Dateien noch aufs Internet zugreifen.

- [Einstieg in 10 Minuten](#einstieg-in-10-minuten)
- [Shader-API](docs/shader-api.md): was dein Shader bekommt und zurückgibt
- [Parameter](docs/parameter.md): Regler, Farben, Punkte und Auswahllisten
- [WebAssembly-Plugins](docs/wasm.md): Audio-Effekte und Generatoren in Rust oder anderen Sprachen
- [Pakete und Signaturen](docs/pakete.md): `.meldpack`, Entwickler-Schlüssel, Installation
- [Katalog](docs/katalog.md): wie Plugins geprüft in den Katalog kommen
- Beispiele: alle mitgelieferten Plugins in [`plugins-builtin/`](../plugins-builtin)

## Werkzeug `meldori-plugin`

Aus dem Repository bauen:

```
cargo build --release -p meldori-plugin
```

Die Datei liegt dann unter `target/release/meldori-plugin.exe`.

| Befehl | Was er tut |
|---|---|
| `new <art> <id>` | legt ein Plugin aus einer Vorlage an: `effect`, `transition`, `generator` (Shader), `audio-effect`, `wasm-generator` (Rust) |
| `build [ordner]` | baut ein Rust-Plugin zu `plugin/plugin.wasm` |
| `validate [ordner]` | prüft Manifest und Shader genau wie die App |
| `preview [ordner] [-o datei] [--set id=wert]` | rendert ein Testbild (PNG) bzw. einen Testton (WAV) |
| `pack [ordner] [--sign]` | prüft und packt zu `<id>-<version>.meldpack` |
| `keygen` | erzeugt deinen Entwickler-Schlüssel |
| `sign datei.meldpack` | signiert ein Paket |
| `inspect datei.meldpack` | zeigt Inhalt und Signatur eines Pakets |

## Einstieg in 10 Minuten

**1. Plugin anlegen.** Die ID besteht aus mindestens zwei Teilen mit Punkt, nur Kleinbuchstaben,
Ziffern und `-`. Am besten nimmst du deinen Namen als ersten Teil:

```
meldori-plugin new effect dev.dein-name.rosa-ton --name "Rosa Ton"
```

Das legt den Ordner `rosa-ton/` mit `manifest.json` und `shader.wgsl` an.

**2. In Meldori live ansehen.** Gehe in Meldori zu **Plugins → Entwickler-Ordner → Ordner wählen …**
und wähle `rosa-ton/` oder den Ordner darüber (dort darf es mehrere Plugins geben). Der Effekt
erscheint im Reiter *Effekte* mit der Marke `dev`. Zieh ihn auf einen Clip.

**3. Shader bearbeiten.** Öffne `shader.wgsl` und ändere zum Beispiel die Farbe:

```wgsl
fn effect(uv: vec2<f32>) -> vec4<f32> {
    let c = sample_src(uv);
    let tinted = c.rgb * params.color.rgb;
    return vec4<f32>(mix(c.rgb, tinted, params.amount), c.a);
}
```

Beim Speichern lädt Meldori das Plugin sofort neu und die Vorschau ändert sich. Ein Tippfehler
erscheint als Hinweis mit Zeilennummer, zum Beispiel *Shader-Fehler in Zeile 3*.

**4. Ohne App prüfen.**

```
meldori-plugin validate rosa-ton
meldori-plugin preview rosa-ton --set amount=1 --set color=#ff8ea8
```

`preview` schreibt `rosa-ton/preview.png`. Bei Effekten siehst du *vorher | nachher*, bei Übergängen
fünf Stufen von 0 % bis 100 %, bei Generatoren das erzeugte Bild.

**5. Packen und weitergeben.**

```
meldori-plugin keygen
meldori-plugin pack rosa-ton --sign
```

Es entsteht `dev.dein-name.rosa-ton-0.1.0.meldpack`. Mit Doppelklick darauf, per Drag & Drop ins
Fenster oder über **Plugins → Aus Datei installieren …** wird es installiert, ohne Neustart.

Vor jeder neuen Veröffentlichung erhöhst du `version` in `manifest.json`. Ist ein Plugin
mehrfach vorhanden, gewinnt die höhere Version.

## Regeln

- Erlaubte Dateien im Paket: `manifest.json`, `*.wgsl`, `*.wasm`, `icon.png`, `preview.png`/`.webp`/`.wav`/`.ogg`,
  `README.md`, `LICENSE`, `i18n/*.json` und unter `assets/` Bilder, `.cube`-LUTs und Schriften.
  Alles andere wird abgelehnt.
- Höchstens 200 Dateien, 20 MB pro Datei und 50 MB insgesamt.
- Shader bis 256 KB, höchstens 32 Parameter und 4 Durchgänge.
- `capabilities` muss in API 1 leer bleiben.
