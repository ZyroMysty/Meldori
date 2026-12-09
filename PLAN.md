# Projektplan: Meldori – modularer Video-Editor

> Arbeitsgrundlage für die Umsetzung: Ziel, Architektur, Plugin-System, Plugin-Katalog, Phasen.
> Name und Logo: „Meldori“ (Logo `assets/logo.svg`, Farben #19152A, #AA8BFF, #FFE5BD, #FF8EA8).

---

## 0. Hinweise für die umsetzende KI

- **Arbeite Phase für Phase** (Abschnitt 10). Jede Phase hat Abnahmekriterien. Erst wenn die erfüllt
  sind, geht es weiter. Nach jeder Phase kurz zusammenfassen, was fertig ist und was getestet wurde.
- **Commits ohne Co-Author-Zeile.** Die Userin ist alleinige Autorin aller Commits.
- Die Userin kennt den Stack bereits aus einem anderen Projekt (Tauri 2 + Svelte 5 + Rust,
  Tauri-Updater mit GitHub Releases). Gleiche Konventionen bevorzugen.
- **Beim Testen** die App mit eigenem Identifier bauen (z. B. `--config {"identifier":"com.meldori.test"}`),
  damit eine laufende echte Instanz nicht stört, und Testprozesse nur über ihren Pfad beenden.
- Bei Grundsatzentscheidungen, die hier nicht festgelegt sind: nachfragen statt raten.
- UI-Sprache: Deutsch und Englisch von Anfang an über i18n-Dateien (kein fest eingebauter Text).

---

## 1. Vision und Umfang

Ein **einfacher, schneller Video-Editor** für Windows (später macOS/Linux), vergleichbar im Umfang
mit Einsteiger-Editoren: Clips importieren, auf einer Timeline schneiden, Texte, Übergänge und
Effekte hinzufügen, exportieren.

Das Besondere: **Alles, was ein Effekt, Übergang, Textstil oder Generator ist, ist ein Plugin.**
Plugins können jederzeit nachinstalliert werden, **ohne die App zu aktualisieren**, aus einem
**Online-Katalog, in den auch fremde Entwicklerinnen und Entwickler Plugins einreichen können.**

### Kernfunktionen (Version 1.0)
- Import: MP4/MOV/MKV/WebM, MP3/WAV/AAC/FLAC, PNG/JPG/GIF; Drag & Drop
- Medienpool mit Vorschaubildern, Dauer, Auflösung
- Timeline mit mehreren Video- und Audiospuren
- Schneiden: Teilen (Split), Trimmen, Verschieben, Löschen mit/ohne Lücke schließen, Einrasten
- Geschwindigkeit (0,25×–4×), Lautstärke, Ein-/Ausblenden
- Transformieren: Position, Größe, Drehung, Deckkraft, Zuschneiden
- Keyframes für alle animierbaren Parameter (linear, ease-in/out, Bezier)
- Text/Titel (über Generator-Plugin), Übergänge, Effekte (alles Plugins)
- Seitenverhältnisse 16:9, 9:16, 1:1, 4:5, frei
- Vorschau in Echtzeit (bei Bedarf mit reduzierter Auflösung)
- Export mit Voreinstellungen (YouTube, TikTok/Reels, Instagram, eigene)
- Rückgängig/Wiederholen ohne Grenze innerhalb der Sitzung
- Automatisches Speichern, Wiederherstellung nach Absturz
- Plugin-Katalog in der App: durchsuchen, installieren, aktualisieren, entfernen

### Bewusst NICHT in 1.0
Node-Compositing, Farbkorrektur auf Profi-Niveau, Multicam, HDR, Proxy-Workflow für 8K,
Zusammenarbeit in Echtzeit. Die Architektur darf das später aber nicht verhindern.

---

## 2. Tech-Stack

| Bereich | Wahl | Begründung |
|---|---|---|
| App-Hülle | **Tauri 2** | Klein, schnell, bekannt; Updater vorhanden |
| Oberfläche | **Svelte 5** (Runes) + TypeScript + Vite | Bekannt, reaktiv, wenig Overhead |
| Kern | **Rust** (Cargo-Workspace) | Leistung, Sicherheit |
| Decoding/Encoding | **FFmpeg** über `ffmpeg-next` (dynamisch gelinkt, DLLs werden mitgeliefert) | Kann praktisch jedes Format, Hardware-Decoding (D3D11VA, NVDEC, QSV) |
| Rendern/Effekte | **wgpu** + **WGSL**-Shader | GPU-Effekte plattformübergreifend; `naga` validiert Shader |
| Audio-Ausgabe | **cpal** | Plattformübergreifend, niedrige Latenz |
| Plugin-Code | **wasmtime** (WebAssembly, Component Model + WIT) | Sandbox, Limits, sprachunabhängig |
| Signaturen | **ed25519-dalek** | Plugin-Pakete signieren/prüfen |
| Projektdateien | JSON mit `serde`, Schema-Version + Migrationen | Lesbar, versionierbar |
| Tests | `cargo test`, Vitest, Golden-Image-Tests | siehe Abschnitt 11 |

### Lizenzfrage FFmpeg (früh entscheiden!)
- FFmpeg als **LGPL-Build** dynamisch linken ist für eine closed-source oder MIT-App unproblematisch.
- **x264/x265 sind GPL.** Werden sie mitgeliefert, muss die ganze App GPL sein.
- Empfehlung: LGPL-FFmpeg + **Hardware-Encoder** (NVENC, QSV, AMF, Media Foundation) + als
  Software-Fallback **OpenH264** (Cisco, BSD) bzw. **SVT-AV1** (BSD). Damit bleibt die Lizenz frei wählbar.
- → Die umsetzende KI soll die Userin vor Phase 1 fragen, welche Lizenz die App bekommen soll.

---

## 3. Gesamtarchitektur

```
┌──────────────────────── Svelte-Oberfläche ────────────────────────┐
│ Medienpool │ Vorschau (Canvas) │ Inspektor │ Timeline │ Katalog   │
└──────────────┬──────────────────────────────────────▲────────────┘
               │ Tauri-Commands (JSON)                 │ Events / Channels (binär)
┌──────────────▼──────────────────────────────────────┴────────────┐
│ app (Tauri)  – Befehle, Fenster, Updater, Einstellungen           │
├───────────────────────────────────────────────────────────────────┤
│ core      – Projektmodell, Timeline, Undo/Redo, Zeitrechnung      │
│ media     – FFmpeg-Decoding, Frame-Cache, Thumbnails, Wellenformen│
│ render    – wgpu-Renderer, Render-Graph, Compositing              │
│ audio     – Mixer, Audio-Effekte, Wiedergabe (cpal)               │
│ plugins   – Plugin-Host: Laden, Validieren, Shader- und WASM-Laufzeit│
│ catalog   – Katalog-Client, Download, Signaturprüfung, Sperrliste │
│ export    – Rendern + Encoden in Datei, Voreinstellungen          │
└───────────────────────────────────────────────────────────────────┘
```

### Cargo-Workspace
```
meldori/
  Cargo.toml              (workspace)
  crates/                 (namensneutral, damit ein Umbenennen der App nichts ändert)
    editor-core/
    editor-media/
    editor-render/
    editor-audio/
    editor-plugins/
    editor-plugin-api/    (gemeinsame Typen + WIT-Dateien, wird auch vom SDK genutzt)
    editor-catalog/
    editor-export/
  src-tauri/              (App-Crate, dünn: nur Commands und Verdrahtung)
  src/                    (Svelte)
  plugins-builtin/        (mitgelieferte Plugins im selben Format wie externe!)
  sdk/                    (Plugin-SDK, CLI, Vorlagen, Doku)
  docs/
```

**Regel:** Die Kern-Crates kennen Tauri nicht. So bleiben sie testbar und könnten später eine
andere Oberfläche bekommen.

---

## 4. Datenmodell

### Zeit
- Interne Zeiteinheit: **Ticks als `i64`** mit 705 600 000 Ticks pro Sekunde („Flicks“).
  Das teilt alle üblichen Bildraten (23,976 / 24 / 25 / 29,97 / 30 / 50 / 59,94 / 60) und
  Audioraten (44,1k / 48k) ohne Rundungsfehler.
- Bildraten als Bruch (`num/den`), nie als Float.

### Struktur
```
Project
 ├─ settings: Auflösung, Bildrate, Seitenverhältnis, Abtastrate
 ├─ media: [MediaAsset { id, pfad, hash, Metadaten, Proxy? }]
 ├─ plugins_used: [{ plugin_id, version }]       ← für „fehlendes Plugin“-Hinweis
 └─ timeline
     └─ tracks: [Track { id, art: Video|Audio, stumm, gesperrt, sichtbar }]
         └─ clips: [Clip {
               id, quelle: Media|Generator(plugin_id),
               start_auf_timeline, quell_in, quell_out, geschwindigkeit,
               transform, deckkraft, lautstärke,
               effects: [EffectInstance { id, plugin_id, plugin_version, enabled,
                                          params: { name → Wert | Keyframes } }]
           }]
         └─ transitions: [Transition { zwischen clip_a/clip_b, plugin_id, dauer, params }]
```

### Undo/Redo
- **Befehlsmuster:** Jede Änderung ist ein `Command` mit `apply` und `revert`.
- Zusammenhängende Änderungen (z. B. Ziehen eines Reglers) werden zu einem Schritt gebündelt.
- Die Oberfläche ändert das Modell **nur über Commands** im Rust-Kern, nie direkt.

### Projektdatei
- Endung `.meld` (JSON), Feld `schemaVersion`, Migrationsfunktionen pro Version.
- Medienpfade absolut **und** relativ zur Projektdatei speichern (Projekt verschiebbar).
- Fehlt ein Plugin beim Öffnen: Effekt bleibt erhalten (Parameter gespeichert), wird als
  „fehlt“ markiert und beim Rendern übersprungen; Button „Aus Katalog installieren“.

---

## 5. Wiedergabe- und Render-Pipeline

### Ablauf pro Vorschaubild
1. Zeitpunkt `t` bestimmen → aktive Clips auf allen Spuren ermitteln.
2. `media` liefert das passende Quellbild (Frame-Cache, Vorab-Decoding in Hintergrund-Threads,
   Hardware-Decoding wenn verfügbar). Suchen: zum vorherigen Keyframe springen, dann vorwärts decodieren.
3. Bild als wgpu-Textur hochladen (YUV → RGB im Shader, linearer Farbraum).
4. Pro Clip: Effektkette anwenden (jeder Effekt = ein Render-Pass, Ping-Pong-Texturen).
5. Transform/Deckkraft → Compositing der Spuren von unten nach oben.
6. Übergänge: Übergangs-Plugin bekommt beide Bilder + Fortschritt 0..1.
7. Ergebnis in die Vorschau.

### Vorschau in die Oberfläche bringen
Eine wgpu-Textur lässt sich nicht direkt in den WebView geben. Zweistufig vorgehen:
- **Stufe A (zuerst):** Ergebnis in Vorschauauflösung (z. B. 960×540) zurücklesen, als RGBA über
  eine **Custom-Protocol-URL** oder **Tauri-Channel** (binär) senden, im Frontend per WebGL-Textur
  oder `putImageData` auf ein Canvas zeichnen. Messen: Ziel ≥ 30 fps bei 1080p-Projekt.
- **Stufe B (falls A zu langsam):** Natives Kindfenster mit eigener wgpu-Surface genau über dem
  Vorschau-Bereich des WebViews positionieren (Position/Größe vom Frontend gemeldet).
- Vorschauqualität wählbar: Voll / Halb / Viertel.

### Audio
- Audio ist die **Master-Uhr** der Wiedergabe; Video folgt dem Audio-Zeitstempel.
- Mixer in Rust: pro Spur Lautstärke, Pan, Audio-Effekt-Plugins, dann Summe → cpal.
- Wellenformen werden einmal berechnet und gecacht.

### Caches (im App-Datenordner, Größe begrenzbar in den Einstellungen)
Thumbnails, Wellenformen, gerenderte Vorschau-Abschnitte (optional), Proxies (später).

---

## 6. Plugin-System (Herzstück)

### 6.1 Ziele
- Neue Effekte **ohne App-Update** installierbar.
- **Plugins von Fremden dürfen dem Rechner nicht schaden.** Daher: **kein nativer Code
  (keine DLLs) in Plugins.** Nur Shader (WGSL) und WebAssembly in einer Sandbox.
- Mitgelieferte Effekte nutzen **dasselbe** Format (eigenes Format wird ständig erprobt).

### 6.2 Plugin-Arten
| Art | Was | Technik |
|---|---|---|
| `video-effect` | verändert ein Bild (Unschärfe, Farbe, Glitch …) | WGSL, optional WASM |
| `transition` | zwei Bilder + Fortschritt → ein Bild | WGSL |
| `generator` | erzeugt Bild ohne Quelle (Text, Farbe, Formen, Verläufe) | WGSL und/oder WASM |
| `audio-effect` | verändert Audio-Puffer (Hall, EQ, Kompressor) | WASM |
| `preset-pack` | nur Daten: Voreinstellungen, LUTs, Schriften, Text-Stile | keine Ausführung |

Später denkbar: `analyzer` (z. B. Szenenerkennung), `exporter-preset`. **Keine** Plugins mit
eigener HTML-Oberfläche in 1.0 (Sicherheitsrisiko) – die Oberfläche wird aus dem Parameter-Schema erzeugt.

### 6.3 Paketformat `.meldpack`
Eine ZIP-Datei:
```
manifest.json
shader.wgsl            (bei Shader-Plugins)
module.wasm            (bei WASM-Plugins, optional)
assets/                (LUTs, Texturen, Schriften – nur erlaubte Dateitypen)
icon.png               (128×128)
preview.webp           (kurze Vorschau-Animation für den Katalog)
i18n/de.json, en.json
SIGNATURES.json        (Entwickler- und Katalog-Signatur, siehe 7.4)
```

### 6.4 Manifest (Beispiel)
```json
{
  "id": "dev.beispiel.vignette",
  "name": { "de": "Vignette", "en": "Vignette" },
  "version": "1.2.0",
  "apiVersion": 1,
  "kind": "video-effect",
  "author": { "name": "Beispiel Dev", "url": "https://example.com" },
  "license": "MIT",
  "category": "stylize",
  "tags": ["vignette", "dark", "edges"],
  "entry": { "shader": "shader.wgsl" },
  "capabilities": [],
  "params": [
    { "id": "amount",   "type": "float", "min": 0, "max": 1, "default": 0.5, "animatable": true,
      "label": { "de": "Stärke", "en": "Amount" } },
    { "id": "softness", "type": "float", "min": 0, "max": 1, "default": 0.4, "animatable": true,
      "label": { "de": "Weichheit", "en": "Softness" } },
    { "id": "color",    "type": "color", "default": "#000000", "animatable": true,
      "label": { "de": "Farbe", "en": "Color" } }
  ]
}
```
**Parametertypen:** `float`, `int`, `bool`, `color`, `enum`, `point` (2D, im Vorschaubild ziehbar),
`angle`, `text`, `font`, `curve`, `asset` (Datei aus dem Plugin-Paket).
Die Oberfläche (Inspektor) wird **vollständig aus `params` erzeugt**, inkl. Keyframe-Knöpfen.

### 6.5 Shader-Schnittstelle (feste Binding-Struktur, API v1)
Der Host erzeugt aus `params` automatisch ein Uniform-Struct und hängt es **vor** den Plugin-Shader.
Das Plugin schreibt nur die Funktion `effect`:
```wgsl
// vom Host bereitgestellt (nicht im Plugin):
// struct Params { amount: f32, softness: f32, color: vec4<f32> }
// struct Frame  { resolution: vec2<f32>, time: f32, progress: f32 }
// @group(0) @binding(0) var src: texture_2d<f32>;
// @group(0) @binding(1) var src_sampler: sampler;
// @group(0) @binding(2) var<uniform> params: Params;
// @group(0) @binding(3) var<uniform> frame: Frame;
// fn sample_src(uv: vec2<f32>) -> vec4<f32>

fn effect(uv: vec2<f32>) -> vec4<f32> {
    let c = sample_src(uv);
    let d = distance(uv, vec2(0.5));
    let v = smoothstep(0.8 - params.softness, 0.8, d * (1.0 + params.amount));
    return vec4(mix(c.rgb, params.color.rgb, v), c.a);
}
```
- Übergänge bekommen zusätzlich `src_b` / `sample_b(uv)` und `frame.progress`.
- Mehrere Durchgänge (z. B. Gauß-Unschärfe horizontal+vertikal) über `"passes": [...]` im Manifest.
- **Validierung vor dem Laden:** mit `naga` parsen und validieren; Bindings prüfen; Größenlimit.
- **Schutz gegen hängende Shader:** Renderzeit pro Effekt messen; wenn ein Effekt wiederholt das
  Zeitlimit reißt oder das GPU-Gerät verloren geht → Effekt deaktivieren, Hinweis anzeigen, Gerät neu
  erstellen. Ein Plugin darf die App nie dauerhaft unbenutzbar machen („abgesicherter Modus“ beim
  Start ohne Dritt-Plugins, wenn der letzte Start abgestürzt ist).

### 6.6 WASM-Schnittstelle (API v1, ab Phase 8)
> **Umgesetzt anders als hier skizziert:** schlankes Kern-Modul-ABI ohne Importe statt Component
> Model – siehe Abschnitt 13 und `sdk/docs/wasm.md`. Die Skizze unten bleibt als Ideensammlung.

- Laufzeit **wasmtime** mit **Component Model**; Schnittstelle als WIT-Datei in `meldori-plugin-api`.
- Grenzen: Speicherlimit (z. B. 256 MB), **Epoch-Interruption** als Zeitlimit, keine WASI-Dateisystem-
  und Netzwerkzugriffe. Zugriff nur auf das, was der Host übergibt.
- `capabilities` im Manifest (z. B. `"network"` für spätere KI-Plugins) müssen beim Installieren
  angezeigt und von der Nutzerin bestätigt werden; in 1.0 wird keine Capability vergeben.
- Skizze:
```wit
package meldori:plugin@1.0.0;

interface audio-effect {
  record audio-context { sample-rate: u32, channels: u32 }
  init: func(ctx: audio-context);
  process: func(samples: list<f32>, params: list<tuple<string, f32>>) -> list<f32>;
}

interface generator {
  record size { width: u32, height: u32 }
  // liefert RGBA8-Pixel ODER Zeichenbefehle (Text, Formen), die der Host rendert
  render: func(size: size, time: f64, params: list<tuple<string, string>>) -> list<u8>;
}

interface param-logic {
  // optional: z. B. Parameter ein-/ausblenden je nach anderen Werten
  visible-params: func(params: list<tuple<string, string>>) -> list<string>;
}
```
- Text-Generator: Textlayout und Schriften macht der **Host** (z. B. `cosmic-text`), das Plugin
  liefert nur Stil/Animation – sonst müsste jedes Text-Plugin eine eigene Textengine mitbringen.

### 6.7 Versionierung und Kompatibilität
- `apiVersion` (Ganzzahl). Host unterstützt eine Liste von API-Versionen. Ältere Versionen werden
  mindestens 2 große App-Versionen lang weiter unterstützt.
- Plugin-`version` nach SemVer. Projekte speichern die verwendete Version; neuere kompatible
  Versionen dürfen geladen werden, Parameter werden über Namen zugeordnet (unbekannte ignoriert,
  fehlende → Standardwert).

### 6.8 Speicherorte
- Installierte Plugins: `%APPDATA%\Meldori\plugins\<id>\<version>\` (entpackt, schreibgeschützt behandelt)
- Mitgelieferte Plugins: im Installationsordner, können nicht deinstalliert, aber durch neuere
  Katalog-Versionen überlagert werden.
- Entwickler-Ordner: in den Einstellungen wählbar; Plugins darin werden **live neu geladen**,
  wenn sich Dateien ändern (für Plugin-Entwicklung).

### 6.9 Mitgelieferte Plugins (Grundausstattung)
Effekte: Helligkeit/Kontrast, Sättigung/Farbton, Temperatur, LUT anwenden (.cube), Gauß-Unschärfe,
Schärfen, Vignette, Chroma Key (Greenscreen), Spiegeln, Pixelieren, Filmkorn, Glitch, Schwarz-Weiß.
Übergänge: Überblenden, Schwarzblende, Wischen (4 Richtungen), Schieben, Zoom, Kreis.
Generatoren: Text/Titel (mit einigen Animationen), Farbfläche, Verlauf, Formen.
Audio (ab WASM-Phase): Equalizer, Kompressor, Hall, Rauschunterdrückung (einfach).

---

## 7. Plugin-Katalog mit Fremd-Entwicklern

### 7.1 Empfohlener Weg: zweistufig
**Stufe 1 – Registry als GitHub-Repository (kostenlos, Prüfung eingebaut):**
- Öffentliches Repo `meldori-plugins` mit einer Datei pro Plugin (`plugins/<id>.json`, enthält
  Metadaten, Versionen, Download-URL, SHA-256, Signaturen).
- Entwickler reichen per **Pull Request** ein (Paket hängt an einem Release in ihrem eigenen Repo
  oder wird im PR hochgeladen).
- **GitHub Actions** prüft automatisch: Manifest-Schema, Shader-Validierung (`naga`),
  WASM-Validierung (Imports nur aus erlaubter WIT-Welt), Dateitypen/-größen, Signatur des Entwicklers,
  Render-Test auf Testbild (Vorschaubild wird erzeugt).
- **Die Userin prüft und merged** → eine Action signiert das Paket mit dem **Katalog-Schlüssel**
  und baut `index.json` neu (auf GitHub Pages oder als Release-Asset).
- Die App lädt nur `index.json` + Pakete. Kein eigener Server nötig.

**Stufe 2 – Web-Portal (später, bei Bedarf):** Entwicklerkonten, Upload-Formular, Statistiken,
Bewertungen über Firebase (Auth, Firestore, Storage, Cloud Functions). Hinweis: Cloud Functions
brauchen den kostenpflichtigen Blaze-Tarif. Die App-Seite (Index-Format, Signaturen) bleibt gleich,
daher ist der Umstieg später ohne App-Änderung möglich.

### 7.2 Index-Format (Beispiel)
```json
{
  "formatVersion": 1,
  "generated": "2026-12-09T12:00:00Z",
  "plugins": [{
    "id": "dev.beispiel.vignette",
    "name": { "de": "Vignette", "en": "Vignette" },
    "kind": "video-effect", "category": "stylize",
    "author": "Beispiel Dev", "verifiedAuthor": false,
    "latest": "1.2.0",
    "versions": [{
      "version": "1.2.0", "apiVersion": 1, "minAppVersion": "1.0.0",
      "url": "https://…/dev.beispiel.vignette-1.2.0.meldpack",
      "sha256": "…", "size": 48213, "published": "2026-12-01"
    }],
    "icon": "https://…", "preview": "https://…", "downloads": 0
  }],
  "revoked": [{ "id": "dev.boese.effekt", "versions": ["*"], "reason": "malicious" }]
}
```
`index.json` selbst wird ebenfalls mit dem Katalog-Schlüssel signiert (`index.json.sig`).

### 7.3 Katalog in der App
- Ansicht „Effekte entdecken“: Suche, Kategorien, Filter nach Art, Vorschau-Animation beim Überfahren.
- Installieren mit einem Klick, Fortschritt, sofort benutzbar (kein Neustart).
- „Updates verfügbar“-Hinweis; automatische Plugin-Updates optional (Einstellung).
- Seite „Installierte Plugins“: aktivieren/deaktivieren, entfernen, Version, Herkunft
  (mitgeliefert / Katalog / manuell / Entwickler-Ordner).
- Manuelle Installation per Doppelklick auf `.meldpack` oder Drag & Drop (Dateizuordnung registrieren).
- Projekt nutzt fehlendes Plugin → Hinweis mit „Installieren“-Knopf.

### 7.4 Sicherheit und Vertrauen
- **Zwei Signaturen (ed25519):** Entwickler signiert das Paket (Identität), Katalog signiert nach
  Prüfung (Freigabe). Öffentlicher Katalog-Schlüssel ist in die App eingebaut.
- App installiert aus dem Katalog **nur** gegengezeichnete Pakete mit passendem SHA-256.
- Manuell installierte, nicht katalog-signierte Pakete: deutliche Warnung + Bestätigung; im
  Plugin-Manager als „nicht geprüft“ markiert.
- **Sperrliste** (`revoked`) wird bei jedem Start/alle 24 h geladen; gesperrte Plugins werden
  deaktiviert und die Nutzerin informiert.
- Privater Katalog-Schlüssel liegt **nur** als GitHub-Secret bzw. lokal bei der Userin, nie im Repo.
- Zusätzlich gilt immer die Sandbox aus Abschnitt 6 – auch ein geprüftes Plugin kann nichts außerhalb.
- Rechtliches vor Öffnung für Fremde: Richtlinien für Entwickler (erlaubte Inhalte, Lizenzen
  von Assets/Schriften, kein Tracking), Meldefunktion „Plugin melden“, Impressum/Datenschutz falls
  Konten oder Statistiken dazukommen.

### 7.5 Plugin-SDK für Entwickler
- Repo/Ordner `sdk/` mit:
  - CLI `meldori-plugin`: `new` (Vorlage wählen), `validate`, `preview` (rendert Testbild/-video),
    `pack` (erstellt `.meldpack`), `sign` (Entwickler-Schlüssel erzeugen/signieren), `submit`
    (öffnet vorbereiteten PR).
  - Vorlagen: Shader-Effekt, Übergang, Generator, WASM-Audio-Effekt (Rust), WASM-Generator (Rust),
    optional AssemblyScript.
  - Doku: Einstieg in 10 Minuten, Parametertypen, Shader-API, WIT-API, Richtlinien.
- Die mitgelieferten Plugins dienen als Beispiele.

---

## 8. Oberfläche

```
┌───────────────────────────────────────────────────────────────┐
│ Menü / Projektname / Export-Knopf                              │
├──────────────┬─────────────────────────────┬──────────────────┤
│ Medien │     │                             │  Inspektor        │
│ Effekte│     │        Vorschau             │  (Parameter des   │
│ Überg. │     │                             │   gewählten Clips │
│ Text   │     │   ▶ ⏸  00:01:23:12          │   oder Effekts)   │
├──────────────┴─────────────────────────────┴──────────────────┤
│ Werkzeuge: Auswahl · Schnitt · Einrasten · Zoom                │
│ V2 ▭▭▭▭▭                                                       │
│ V1 ▭▭▭▭▭▭▭▭▭▭▭▭▭  ▭▭▭▭▭▭                                         │
│ A1 ≈≈≈≈≈≈≈≈≈≈≈≈≈≈≈≈≈≈≈                                          │
└───────────────────────────────────────────────────────────────┘
```
- Timeline mit **Canvas** zeichnen (nicht hunderte DOM-Elemente) – wichtig für flüssiges Zoomen/Scrollen.
- Effekte, Übergänge, Text werden aus der Seitenleiste auf Clips gezogen.
- Panels in der Größe veränderbar; Layout wird gespeichert.
- Hell/Dunkel-Design, Dunkel als Standard.
- Tastenkürzel (anpassbar): Leertaste Play/Pause, J/K/L, S teilen, Entf löschen, Umschalt+Entf
  Lücke schließen, Strg+Z/Y, I/O Ein-/Ausstiegspunkt, +/- Zoom, Pfeiltasten Bild für Bild.
- Willkommensbildschirm: neues Projekt mit Format-Auswahl, zuletzt geöffnete Projekte.

---

## 9. Export

- Container/Codecs: MP4 (H.264, H.265), WebM (VP9/AV1), MOV; Audio AAC/Opus; nur Audio (MP3/WAV).
- Hardware-Encoder automatisch erkennen (NVENC, QSV, AMF), Software-Fallback (siehe Lizenzhinweis).
- Voreinstellungen: YouTube 1080p/4K, TikTok/Reels 9:16, Instagram 1:1/4:5, „Hohe Qualität“, eigene.
- Export läuft im Hintergrund mit Fortschritt, Restzeit, Abbrechen; Editor bleibt benutzbar.
- Export nutzt **dieselbe** Render-Pipeline wie die Vorschau (volle Auflösung) – keine zweite Implementierung.
- Teilbereich exportieren (Ein-/Ausstiegspunkt), Einzelbild als PNG exportieren.

---

## 10. Umsetzungsphasen

| Phase | Inhalt | Abnahmekriterien |
|---|---|---|
| **0 Grundgerüst** | Workspace, Tauri+Svelte, Crates angelegt, FFmpeg-DLLs einbinden, CI (Build + Tests), Lizenzentscheidung | App startet, zeigt FFmpeg-Version an, CI grün |
| **1 Medien & Vorschau** | Import, Medienpool mit Thumbnails, einen Clip in der Vorschau abspielen inkl. Ton, Vorschau Stufe A | 1080p-H.264-Clip spielt ruckelfrei mit Ton ab, Suchen < 200 ms |
| **2 Timeline-Grundlagen** | Eine Video- + eine Audiospur, platzieren, trimmen, teilen, verschieben, Undo/Redo, Speichern/Laden, Autosave | Projekt speichern, App schließen, öffnen → identisch |
| **3 Mehrspur & Compositing** | Mehrere Spuren, Transform, Deckkraft, Lautstärke, Geschwindigkeit, Keyframes | Bild-in-Bild mit animierter Position funktioniert |
| **4 Plugin-Host (Shader)** | Manifest, Laden aus Ordnern, naga-Validierung, auto-generierter Inspektor, Effektketten, Übergänge, Watchdog, abgesicherter Modus | Alle mitgelieferten Shader-Effekte/Übergänge laufen als Plugins; kaputtes Plugin crasht die App nicht |
| **5 Text & Generatoren** | Host-Textrendering, Text-Generator-Plugin mit Animationen, Farbfläche, Formen | Titel mit Ein-Animation in Vorschau und Export |
| **6 Export** | Encoder, Voreinstellungen, Hintergrund-Export | Export eines 3-Min-Projekts, Ergebnis = Vorschau |
| **7 SDK & manuelle Installation** | `.meldpack`-Format, CLI (`new/validate/pack/sign/preview`), Installation per Datei, Entwickler-Ordner mit Live-Reload, Doku | Neues Effekt-Plugin per CLI erstellt, gepackt, installiert – ohne App-Neustart nutzbar |
| **8 WASM-Plugins** | wasmtime, WIT v1, Limits, Audio-Effekte, WASM-Generatoren | Audio-Hall als WASM-Plugin; Endlosschleife im Plugin wird abgebrochen |
| **9 Katalog** | Registry-Repo + Actions, Signaturen, `index.json`, Katalog-Ansicht, Updates, Sperrliste | Plugin per PR eingereicht → nach Merge in der App installierbar; gesperrtes Plugin wird deaktiviert |
| **10 Feinschliff & 1.0** | App-Auto-Update (Tauri-Updater wie bei Wavely), Absturz-Wiederherstellung, Einstellungen, Barrierefreiheit, Leistung, Installer | Saubere Installation auf frischem Windows, Update funktioniert |

**Danach (Ideen):** macOS/Linux, automatische Untertitel (z. B. Whisper als Plugin mit
`network`/Modell-Capability), Szenenerkennung, Proxy-Dateien, Vorlagen-Projekte, Web-Portal für den Katalog.

---

## 11. Qualität und Tests

- **Kern:** Unit-Tests für Zeitrechnung, Timeline-Operationen (teilen, trimmen, Lücken), Undo/Redo
  (jede Operation: apply → revert → Zustand identisch), Projekt-Migrationen.
- **Effekte:** Golden-Image-Tests – jedes mitgelieferte Plugin rendert ein festes Testbild mit festen
  Parametern, Vergleich mit Referenzbild (Toleranz).
- **Plugin-Sicherheit:** Testpakete mit absichtlich kaputtem Manifest, ungültigem Shader,
  Endlosschleife (WASM), zu großem Speicherbedarf, verbotenen Imports, falscher Signatur → alle müssen
  sauber abgelehnt werden.
- **Medien:** kleine Testdateien in verschiedenen Formaten/Bildraten (selbst mit FFmpeg erzeugt,
  nicht urheberrechtlich geschützt).
- **Leistung:** Benchmark „1080p, 3 Spuren, 2 Effekte pro Clip“ → Vorschau-fps protokollieren.
- Frontend: Vitest für Logik, manuelle Klicktests pro Phase.

---

## 12. Risiken

| Risiko | Gegenmaßnahme |
|---|---|
| Vorschau über IPC zu langsam | Stufe B (natives wgpu-Fenster) ist eingeplant; früh in Phase 1 messen |
| FFmpeg-Lizenz/Patente | Früh entscheiden (Abschnitt 2), Hardware-Encoder bevorzugen |
| Schädliche oder kaputte Fremd-Plugins | Kein nativer Code, Sandbox, Validierung, Prüfung vor Freigabe, Signaturen, Sperrliste, Watchdog |
| Plugin-API muss sich ändern | `apiVersion`, alte Versionen weiter unterstützen, API in v1 bewusst klein halten |
| Projektumfang wächst | Phasen strikt einhalten, „Danach“-Liste statt sofort einbauen |
| Seeking bei langen GOPs / variablen Bildraten | Frame-genaues Seeking mit Tests; bei Problemen Import in schnittfreundliches Format anbieten |

---

## 13. Entscheidungen und offene Fragen

### Entschieden (2026-12-09)
- **Lizenz:** noch offen gehalten → **LGPL-Weg**: FFmpeg als LGPL-Shared-Build (BtbN `lgpl-shared`),
  keine GPL-Komponenten (kein x264/x265). Encoder: Hardware (NVENC/QSV/AMF) + OpenH264/SVT-AV1.
- **Repo:** öffentliches GitHub-Repo (wird angelegt, sobald der Name feststeht).
  Hinweis: Ohne Lizenzdatei ist öffentlicher Code „alle Rechte vorbehalten“.
- **Mindest-Hardware:** GPU mit DirectX 12 oder Vulkan (wgpu ohne GL-Fallback).
- **Bezeichner im Code** sind namensneutral (Crates `editor-*`), der Produktname steht nur in
  `tauri.conf.json`, `package.json` und den i18n-Dateien → Umbenennen ist einfach.
- **Plugins in 1.0:** nur kostenlos.
- **WASM-Schnittstelle (Phase 8):** statt Component Model/WIT ein schlankes Kern-Modul-ABI
  (Exporte `meldori_*`, Daten im Speicher des Moduls, **keine Importe erlaubt**). Gründe: kleinste
  Angriffsfläche (ein Plugin kann gar nichts vom Host aufrufen), kein Kopieren von Audio pro Block,
  jede Sprache mit `wasm32`-Ziel nutzbar, keine Zusatzwerkzeuge (wit-bindgen/cargo-component).
  Für Rust gibt es `sdk/rust/meldori-plugin-sdk`. Beschreibung: `sdk/docs/wasm.md`.
  Grenzen: 64 MB (Audio) bzw. 256 MB (Generator) Speicher, 250 ms pro Audio-Block, 1 s pro Bild.
- **Katalog (Phase 9):** zuerst komplett lokal (Katalog = Ordner oder Web-Adresse mit signiertem
  `index.json`), **ohne** GitHub-Repo und Actions – die kommen erst auf ausdrücklichen Wunsch.
  Katalog-Schlüssel liegt in `%USERPROFILE%\.meldori\catalog-key.json`, der öffentliche Teil in
  `crates/editor-catalog/catalog-keys.txt`. Pflege mit `meldori-catalog`, Doku `sdk/docs/katalog.md`.

### Noch offen
1. ~~Name und Logo~~ → **Meldori** (Pocket Creature). Ökosystem-Namen: Meldori Hub (Katalog), Meldori Forge (Entwicklerportal), Meldori SDK, Meldori Packs; Dateien `.meld` (Projekt), `.meldpack` (Plugin).
