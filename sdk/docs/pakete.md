# Pakete und Signaturen

## Das Format `.meldpack`

Ein `.meldpack` ist eine ZIP-Datei mit dem Inhalt des Plugin-Ordners:

```
manifest.json
shader.wgsl oder plugin.wasm
icon.png, preview.png/.webp/.wav, README.md, LICENSE   (optional)
assets/…                                          (Bilder, .cube-LUTs, Schriften)
i18n/de.json, i18n/en.json                        (optional)
SIGNATURES.json                                   (wird beim Signieren angelegt)
```

`meldori-plugin pack` übernimmt nur erlaubte Dateien und lässt versteckte Dateien wie `.git` weg.

## Entwickler-Schlüssel

```
meldori-plugin keygen
```

Das erzeugt ein ed25519-Schlüsselpaar in `%USERPROFILE%\.meldori\developer-key.json`. Einen anderen
Ort wählst du mit `--key`. Ein vorhandener Schlüssel wird nie überschrieben.

- Der **Fingerabdruck** (z. B. `d338-23ed-64a9-26ad`) zeigt Nutzern, von wem ein Paket stammt.
  Gleicher Fingerabdruck bedeutet gleicher Entwickler.
- Halte die Datei geheim und sichere sie. Lege sie nie in ein Repository. Verlierst du sie,
  tragen deine nächsten Pakete einen anderen Fingerabdruck.

## Was signiert wird

Die Signatur gilt für eine Liste aller Dateien (Pfad + SHA-256), nicht für die ZIP-Datei selbst.
Wird nach dem Signieren auch nur ein Zeichen geändert, lehnt Meldori das Paket ab, mit der Meldung
*Signatur ungültig*. Das prüft Meldori auch bei jedem Start für bereits installierte Plugins.

`SIGNATURES.json` hat Platz für zwei Signaturen:

```json
{
  "developer": { "key": "<öffentlicher Schlüssel, hex>", "signature": "<hex>" },
  "catalog": null
}
```

`catalog` füllt der Meldori-Katalog, nachdem er ein Plugin geprüft hat (siehe [Katalog](katalog.md)). Ein neues Signieren
mit `sign` entfernt eine vorhandene Katalog-Signatur, weil sich der Inhalt geändert haben könnte.

## Installation in der App

- Doppelklick auf die Datei, Drag & Drop ins Fenster oder **Plugins → Aus Datei installieren …**
- Meldori zeigt Name, Version, Autor und Signatur und warnt, dass das Paket nicht vom Katalog
  geprüft wurde. Unsignierte Pakete sind als *nicht geprüft* markiert.
- Vor dem Installieren prüft Meldori Dateiliste, Größen, Pfade, Manifest und Shader. Eine schon
  installierte Version wird erst ersetzt, wenn alles in Ordnung ist.
- Installierte Plugins liegen in `%APPDATA%\com.meldori.app\plugins\<id>\` und lassen sich unter
  **Plugins** wieder entfernen.

## Reihenfolge, wenn ein Plugin mehrfach vorhanden ist

1. Eine Version im **Entwickler-Ordner** gewinnt immer.
2. Sonst gewinnt die höhere `version`.
3. Bei gleicher Version gewinnt die installierte vor der mitgelieferten.
