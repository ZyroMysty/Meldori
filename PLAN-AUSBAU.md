# Ausbauplan nach 1.0: Bedienung im Alltag und Automatik

> Fortsetzung von `PLAN.md` (Phasen 0–10 sind fertig, Version 1.0.1 ist veröffentlicht).
> Von der Userin am 10.12.2026 abgenommen. Es gelten dieselben Regeln wie in
> `PLAN.md` Abschnitt 0: Phase für Phase, jede mit Abnahmekriterien; Commits ohne Co-Author-Zeile;
> mit eigenem Test-Identifier testen; UI-Tests mit **echten** Mausereignissen.

---

## 1. Entscheidungen aus der Diskussionsrunde (10.12.2026)

| Frage | Entscheidung |
|---|---|
| Was kommt als Nächstes? | **Bedienung im Alltag** und **Automatik**. Profi-Farbe/-Ton und Profi-Schnitt kommen später. |
| Wie kommt man an Profi-Funktionen? | **Profi-Modus-Schalter** in den Einstellungen |
| Automatische Untertitel? | **Als Plugin aus dem Katalog nachinstallierbar**, KI läuft lokal |
| Vorgehen | **Erst Plan, dann bauen**. Dieser Plan wird abgenommen, danach folgen die Phasen. |

**Leitsatz:** Meldori bleibt für Einsteiger einfach. Wer mehr will, schaltet den Profi-Modus ein
und bekommt die Feinsteuerung, ohne dass sich der Rest der App ändert.

---

## 2. Der Profi-Modus

Ein Schalter in **Einstellungen → Allgemein**: „Profi-Modus (mehr Werkzeuge und Feineinstellungen)“.
Bei neuen Installationen ist er aus. Wer 1.0.x schon nutzt, startet ebenfalls im Einfach-Modus;
ein einmaliger Hinweis erklärt, wo der Schalter liegt.

Grundregeln:
- **Nichts geht verloren.** Was im Profi-Modus eingestellt wurde (z. B. Keyframes), wirkt im
  Einfach-Modus weiter und wird dort mit einem kleinen Hinweis angezeigt („animiert“).
- **Gleiche Oberfläche, nur mehr davon.** Es gibt keine zweite Oberfläche. Im Profi-Modus
  erscheinen zusätzliche Abschnitte, Spalten und Menüeinträge.
- Neue Funktionen legen bei der Planung fest, in welchem Modus sie erscheinen.

| Bereich | Einfach-Modus | Zusätzlich im Profi-Modus |
|---|---|---|
| Inspektor | Regler, Voreinstellungen | Zahlenfelder, Keyframes, Verlauf (Easing), Abschnitt „Erweitert“ je Effekt |
| Timeline | Clips, Griffe, Filmstreifen/Wellenform | Zeitcode mit Einzelbildern, Spurköpfe mit Stumm/Ausblenden, Einrasten an/aus |
| Vorschau | Griffe zum Verschieben/Skalieren/Drehen | Hilfslinien, Sicherheitsrahmen, exakte Werte beim Ziehen |
| Export | Voreinstellungen (YouTube, TikTok …) | Codec, Qualität, Hardware, Bereich, Lautheitsziel |
| Automatik | Ein Klick mit guten Standardwerten | Schwellen und Stärken der Automatik einstellbar |
| Plugins | Entdecken, Installieren | Entwickler-Ordner, Signatur-Details |

---

## 3. Bedienung im Alltag

### 3.1 Griffe im Vorschaubild
- Klick ins Vorschaubild wählt den obersten Clip an dieser Stelle aus. Er bekommt einen Rahmen.
- **Ziehen** verschiebt ihn, die **Eckgriffe** skalieren (Seitenverhältnis bleibt, mit Umschalt
  frei), ein **Drehgriff** über dem Rahmen dreht.
- **Magnetische Hilfslinien** an Bildmitte und Bildrändern. Alt schaltet sie beim Ziehen ab.
- Ist eine Eigenschaft animiert, setzt das Ziehen einen Keyframe am Abspielkopf, wie die Regler.
- Technik: Ein neuer Befehl `preview_layers` liefert die Ecken jeder sichtbaren Ebene. Die
  Platzierung bleibt damit allein in Rust (`place()`), das Frontend rechnet nichts nach. Die
  Griffe liegen als SVG über dem Canvas.

### 3.2 Zuschneiden (Crop)
- Neue Clip-Eigenschaften `crop_left/right/top/bottom` (0–1, animierbar).
- „Zuschneiden“ im Rechtsklick-Menü und im Inspektor schaltet die Griffe auf Zuschnitt um.
- Technik: Der Compositor nimmt nur den zugeschnittenen Bildausschnitt. Ältere Projektdateien
  bleiben gültig, die neuen Felder haben Standardwerte.

### 3.3 Filmstreifen und Wellenform in der Timeline
- Videoclips zeigen kleine Vorschaubilder, Audioclips ihre Wellenform. Das gilt auch für den Ton
  von Videoclips; bei Videos mit Ton gibt es ein Band unten im Clip.
- Technik: Neue Befehle `media_filmstrip(id)` und `media_waveform(id)`. Sie werden einmal pro
  Medium im Hintergrund berechnet und im Cache-Ordner gespeichert. Die Größe des Caches ist
  begrenzt, die ältesten Einträge fliegen zuerst. Gezeichnet wird nur, was sichtbar ist.
- Abnahme: Ein 10-Minuten-Video zeigt seine Bilder nach höchstens 5 s, die Timeline bleibt dabei
  flüssig.

### 3.4 Ein- und Ausblenden per Ziehgriff
- Oben links und rechts in jedem Clip sitzt ein kleiner Griff. Zieht man ihn hinein, entsteht eine
  Blende: Video blendet aus/ein, Ton wird leiser/lauter. Die Blende ist als Schräge im Clip
  sichtbar.
- Technik: Neue Felder `fade_in`/`fade_out` (Dauer). Sie wirken zusätzlich zu Deckkraft und
  Lautstärke, unabhängig von Keyframes. Rendering und Mixer multiplizieren sie mit ein.

### 3.5 Standbild
- Rechtsklick → „Standbild einfügen“: Der Clip wird am Abspielkopf geteilt, dazwischen steht das
  aktuelle Bild für 2 s (Länge änderbar wie bei Bild-Clips).
- Technik: Clip-Feld `hold: bool`. Ein gehaltener Clip zeigt immer das Bild bei `source_in` und hat
  keinen Ton. Es entsteht keine Bilddatei, das Projekt bleibt selbstständig.

### 3.6 Rückwärts abspielen
- Rechtsklick → „Rückwärts“ beim Clip und in seinen Eigenschaften.
- Technik und ehrliche Einschätzung: Rückwärts dekodieren ist teuer, weil Videos nur vorwärts
  effizient gelesen werden. Deshalb erzeugt Meldori im Hintergrund eine **umgedrehte Kopie** des
  verwendeten Ausschnitts im Cache, mit Fortschrittsanzeige am Clip. Bis sie fertig ist, zeigt die
  Vorschau ein Standbild. Der Ton läuft ebenfalls rückwärts.
- Aufwand: groß. Der Punkt kommt als letzter in Phase 13 und kann notfalls in eine eigene Version
  rutschen.

---

## 4. Automatik

Jede Automatik erzeugt **normale, bearbeitbare Ergebnisse**: Clips, Keyframes, Einstellungen.
Nichts bleibt versteckt, Rückgängig macht alles in einem Schritt rückgängig, und im Profi-Modus
lässt sich alles nachjustieren.

### 4.1 Format automatisch anpassen (z. B. 16:9 → 9:16)
- Wechselt man das Projektformat, fragt Meldori: „Clips anpassen?“
  - **Füllen:** Das Bild wird vergrößert und mittig beschnitten.
  - **Einpassen mit unscharfem Hintergrund:** Das Bild bleibt ganz sichtbar, dahinter liegt
    dieselbe Aufnahme groß und weichgezeichnet. Das ist der bekannte Social-Media-Stil.
  - **Nicht ändern**
- Auch einzeln per Rechtsklick auf Clips.
- Technik: Nur vorhandene Bausteine. Für den unscharfen Hintergrund entsteht eine zweite Ebene
  (Kopie des Clips) mit dem Effekt „Weichzeichnen“ auf einer Spur darunter.
- Später möglich, nicht in diesem Plan: „Motiv folgen“, also den Ausschnitt einem Gesicht oder
  einer Bewegung nachführen. Dafür braucht es Bildanalyse.

### 4.2 Lautstärke angleichen
- Export-Option „Lautstärke für YouTube/TikTok angleichen“, standardmäßig an: Das fertige Video hat
  die übliche Lautheit von −14 LUFS. Im Profi-Modus ist das Ziel einstellbar.
- Rechtsklick auf Clips → „Lautstärke angleichen“: Mehrere Clips werden gleich laut, z. B.
  verschiedene Sprachaufnahmen.
- Technik: Die Lautheit wird nach EBU R128 mit der Rust-Bibliothek `ebur128` (MIT) gemessen. Beim
  Export misst ein erster Durchlauf nur den Ton (schnell), der zweite exportiert mit passender
  Verstärkung und einem Begrenzer gegen Übersteuern.

### 4.3 Musik automatisch leiser, wenn gesprochen wird (Auto-Ducking)
- Rechtsklick auf einen Musik-Clip oder eine Musikspur → „Bei Sprache leiser“.
- Meldori sucht in den anderen Spuren Stellen mit Sprache und setzt auf der Musik
  **Lautstärke-Keyframes**: runter vor dem Sprechen, wieder hoch danach, mit weichen Übergängen.
- Im Profi-Modus einstellbar: wie viel leiser, Vorlauf/Nachlauf, Empfindlichkeit.
- Technik: Sprache wird über die Lautstärke-Hüllkurve (aus 3.3) mit Schwelle und Haltezeit
  erkannt, ohne KI und schnell. Die Keyframes sind normale Keyframes und danach frei bearbeitbar.

### 4.4 Automatische Untertitel (Plugin aus dem Katalog)
- Nach der Installation des Pakets **„Untertitel“** aus dem Katalog: Rechtsklick auf einen Clip
  mit Ton oder Menü → „Untertitel erstellen …“. Man wählt die Sprache (oder lässt sie erkennen) und
  einen Text-Stil.
- Ergebnis: eine eigene Spur „Untertitel“ mit Textclips, ein Clip pro Satz bzw. Zeile.
- Dazu ein **Untertitel-Editor**: eine Liste mit Zeiten und Text. Tippfehler korrigiert man dort,
  Zeilen lassen sich zusammenlegen oder trennen, ein Stil gilt für alle Zeilen. Export als `.srt`
  ist möglich. Im Video werden die Untertitel über die vorhandene Textdarstellung eingebrannt.
- **Wichtig, wie das zur Plugin-Sicherheit passt:** Plugins dürfen keinen nativen Code enthalten
  (`PLAN.md` 6.1). Eine Spracherkennung als WebAssembly wäre in der Sandbox sehr langsam, für ein
  10-Minuten-Video eher 20 als 2 Minuten. Deshalb die Aufteilung:
  - **In der App:** die Erkennungs-Engine `whisper.cpp` (MIT) über `whisper-rs`, etwa 2–3 MB.
    Ohne Modell tut sie nichts.
  - **Im Katalog als Plugin:** das **Modell-Paket** (neue Plugin-Art `model`, nur Daten). Die
    Größen in der Auswahl sind „Schnell“ (ca. 150 MB), „Genau“ (ca. 470 MB) und „Sehr genau“
    (ca. 1,5 GB). Die Modelldateien kommen mit festgeschriebener SHA-256 aus der offiziellen
    whisper.cpp-Ablage. Vor dem Herunterladen zeigt Meldori die Größe an und fragt nach.
  - Damit bleibt der Installer klein, Untertitel sind optional, und es läuft kein fremder Code.
- Alles passiert **lokal**, nichts wird hochgeladen. Die Grafikkarte zur Beschleunigung kommt
  später, zuerst läuft die Erkennung auf dem Prozessor.
- Abnahme: Ein 2-Minuten-Clip mit deutscher Sprache bekommt mit dem Modell „Genau“ auf dem Rechner
  der Userin in unter 2 Minuten brauchbare Untertitel, die sich im Editor korrigieren lassen.

---

## 5. Phasen

Jede Phase endet mit Tests (automatisch und in der echten App) und einem Update, das die Userin
freigibt (1.1, 1.2 …). Veröffentlicht wird nur auf ihren ausdrücklichen Wunsch.

| Phase | Version | Inhalt | Abnahmekriterien |
|---|---|---|---|
| **11 Grundlage** | 1.1 | Profi-Modus-Schalter mit Einteilung (Abschnitt 2), Filmstreifen und Wellenform (3.3), Blenden-Griffe (3.4) | Einfach-Modus zeigt keine Keyframes/Zahlenfelder; ein Profi-Projekt bleibt im Einfach-Modus unverändert; Bilder und Wellen erscheinen schnell, Timeline bleibt flüssig; Blende per Griff ist in Vorschau und Export identisch |
| **12 Direkt im Bild** | 1.2 | Griffe in der Vorschau (3.1), Zuschneiden (3.2) | Verschieben/Skalieren/Drehen mit echter Maus; Hilfslinien rasten ein; Zuschnitt in Vorschau = Export; alte Projekte öffnen unverändert |
| **13 Clip-Werkzeuge** | 1.3 | Standbild (3.5), Rückwärts (3.6) | Standbild per Rechtsklick in einem Schritt (rückgängig machbar); Rückwärts-Clip spielt nach dem Vorbereiten flüssig und exportiert richtig |
| **14 Automatik I** | 1.4 | Format anpassen (4.1), Lautstärke angleichen (4.2), Auto-Ducking (4.3) | 16:9 → 9:16 mit unscharfem Hintergrund in einem Schritt; Export trifft −14 LUFS ±1; Musik wird bei Sprache leiser und die Keyframes sind bearbeitbar |
| **15 Untertitel** | 1.5 | Engine, Modell-Plugins im Katalog, Untertitel-Editor, SRT (4.4) | Siehe 4.4; ohne Modell-Paket wird nichts heruntergeladen; Untertitel im Export sichtbar |

**Stand 10.12.:** Phasen 11–15 gebaut und lokal getestet (nicht veröffentlicht). Phase 15: 105 s
deutsche Sprache mit „Genau“ in rund 14 s erkannt (34 Zeilen). Modell-Plugins liegen in
`plugins-models/`; vor einem Release müssen sie in den öffentlichen Katalog.

---

## 6. Geklärt (10.12.2026)

1. **Untertitel:** Abgenommen. Die Engine steckt in der App, das Modell kommt als Plugin aus dem Katalog.
2. **Öffentlicher Katalog:** Tendenz **GitHub Pages** im öffentlichen Repo. Für öffentliche Repos ist
   das kostenlos, Grenzen: 1 GB Seitengröße, weiche Grenze 100 GB Datenverkehr im Monat. Pages
   enthält nur `index.json` und kleine Pakete. Große Modelldateien kommen aus der offiziellen
   whisper.cpp-Ablage, größere eigene Pakete bei Bedarf als Release-Dateien.
   **Entscheidung vor Phase 15 (10.12.):** vorerst nur lokal testen; der öffentliche Ort wird vor
   einem Release entschieden. Modelle zum Testen: `ggml-base.bin` und `ggml-small.bin` von Hugging Face.
3. **Profi-Modus für bestehende Nutzer:** Startet ebenfalls aus, mit einmaligem Hinweis.

---

## 7. Danach (gesammelt, nicht in diesem Plan)

- **Profi: Farbe & Ton:** Farbkurven/-räder, LUTs (.cube), HDR → SDR (iPhone-Videos), Mixer mit
  Spur-Effekten, Tonhöhe bei Tempoänderung erhalten, Nachhall über das Clipende hinaus
- **Profi: Schnitt:** Marker, Trim-Werkzeuge (Rollen/Slip/Slide), verschachtelte Clips, Masken und
  Mischmodi, Keyframe-Kurven, Export-Warteschlange, eigene Export-Voreinstellungen
- **Technik:** Vorschau „Stufe B“ (natives Fenster, Voll-HD mit 60 fps), Hardware-Dekodierung,
  macOS/Linux, „Motiv folgen“ beim Umformatieren, Grafikkarte für Untertitel
