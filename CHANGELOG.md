# Änderungen

Neue Punkte zuerst unter „Unveröffentlicht“ sammeln. Beim Versionssprung in einen Abschnitt
„## <version> – <Datum>“ verschieben; `npm run release:build` nimmt die Notizen von dort.

## Unveröffentlicht

## 2.3.1 – 2026-12-14

- Verbessert: Kleine Fenster: Format-Auswahl in der Kopfzeile verdeckt keine Knöpfe mehr, Messbilder schrumpfen mit der Vorschau
- Verbessert: Höhe der Timeline an der Oberkante ziehbar (Doppelklick setzt zurück)
- Verbessert: Clip-Beschriftungen bleiben auf Tonwellen lesbar
- Verbessert: Export-Dialog und Einstellungen mit einheitlichem rechten Rand; Lautheits-Ziel in eigener Zeile
- Verbessert: Mischpult mit Spaltenköpfen, Kurveneditor im Stil der übrigen Dialoge, Seitenleisten-Reiter gleichmäßig verteilt
- Verbessert: Tooltips zeigen den vollen Effektnamen, Automatik-Menü nach Ton und Bild getrennt
- Behoben: Ein Klick auf die Lautstärke-Linie markierte das Projekt als geändert (und setzte mit Keyframes einen Keyframe)

## 2.3.0 – 2026-12-14

- Neu: Maske (Rechteck oder Ellipse, weiche Kante, umkehrbar, animierbar)
- Neu: Farbräder (Tiefen, Mitten, Lichter) und Kurven je Farbkanal
- Neu (Profi): Füllmethoden für Clips, zum Beispiel Multiplizieren, Negativ multiplizieren, Ineinanderkopieren
- Neu: Einstellungsebene (bei den Generatoren): Effekte daran wirken auf alles darunter
- Neu (Profi): Messbilder in der Vorschau (Rechtsklick → Messbild): Waveform, Histogramm, Vektorskop
- Neu (Profi): Export mit transparentem Hintergrund (WebM/VP9 oder MOV/ProRes 4444), dazu ProRes als Codec für MOV
- Neu (Profi): Lautstärke-Linie in Ton-Clips ziehen; mit Strg (oder sobald Keyframes da sind) entsteht ein Keyframe
- Neu (Profi): Export-Warteschlange: mehrere Exporte nacheinander, auch während einer läuft
- Neu: Spulen mit J/K/L (mehrmals drücken = schneller)
- Neu: Profi-Trimmen: Alt beim Trimmen schließt die Lücke (Ripple), Strg beim Trimmen am Ende verschiebt den Schnitt zum Nachbarn (Rollen), Alt beim Verschieben verschiebt den Inhalt im Clip (Slip)
- Neu: Slide-Trimmen: Alt+Umschalt beim Verschieben schiebt den Clip zwischen seinen Nachbarn, die passen ihre Länge an
- Neu: Rauschentfernung als Audio-Effekt (Rauschen und Brummen absenken)
- Neu (Profi): Mischpult in der Seitenleiste „Audio“: Pegel, Links/Rechts, Stumm und Solo je Spur, mit Pegelanzeigen
- Neu: Automatik „An Szenenwechseln teilen“ für Videoclips
- Neu: Automatik „Takt-Marker setzen“ für Musik: erkennt das Tempo, Clips rasten an den Schlägen ein (zählen nicht als Kapitel)
- Neu: Automatik „Am Ton ausrichten“: mehrere Aufnahmen derselben Szene (zum Beispiel Kamera und Mikrofon) automatisch synchron legen
- Neu: Automatik „Stabilisieren“ beruhigt verwackelte Aufnahmen (Ausgleich als Keyframes im Effekt, Zoom einstellbar)
- Neu (Profi): Geschwindigkeitsrampen mit Vorlagen (zum Beispiel Zeitlupe in der Mitte) oder eigenen Stützpunkten
- Neu (Profi): Kurveneditor für Keyframes (📈 neben dem Keyframe-Knopf): ziehen, Verlauf wählen, Punkte hinzufügen
- Neu: Proxy-Dateien (Rechtsklick auf ein Video → „Proxy erstellen“) für flüssigere Vorschau großer Videos; der Export nimmt immer das Original

## 2.2.1 – 2026-12-11

- Behoben: Absturz bei längeren Videos (Filmstreifen in der Timeline war breiter, als die Grafikkarte erlaubt)

## 2.2.0 – 2026-12-10

- Stille entfernen: Rechtsklick → Automatik → „Stille entfernen“ schneidet Pausen aus Sprachaufnahmen
  heraus, der Rest rückt zusammen (ein Rückgängig-Schritt)
- Profi-Modus: eigene Farb-LUTs (.cube) importieren (Effekte → „LUT importieren …“), jede LUT ist ein
  Effekt mit Stärke-Regler
- Marker: Taste M oder Rechtsklick ins Zeitlineal; umbenennen, Einrasten an Markern und
  „YouTube-Kapitel kopieren“ für die Videobeschreibung
- Alles davon auch über MCP (remove_silence, import_lut, add_marker, set_marker, remove_marker, youtube_chapters)
- Behoben: Update-Prüfung und Plugin-Katalog stürzten in 2.0 bei HTTPS-Abrufen ab (fehlender TLS-Anbieter).
  Wer 2.0.0 installiert hat, bekommt dieses Update deshalb nicht automatisch angeboten und muss es einmal
  von Hand installieren.

## 2.1.0 – 2026-12-10

- After-Effects-Plugins (experimentell): .aex-Effekte in den Ordner „ae-plugins“ legen (Plugins →
  Ordner öffnen), dann erscheinen sie bei den Effekten – mit allen Reglern, Keyframes und MCP.
  Sie laufen in einem eigenen Hilfsprozess; nicht jedes Plugin funktioniert außerhalb von After Effects.
  Getestet mit Saber (Video Copilot).

## 2.0.0 – 2026-12-10

- Meldori 2.0: ganz nativ, ohne WebView – gleiche Oberfläche, aber deutlich flüssiger (Verschieben
  und Skalieren im Vorschaubild folgt der Maus ohne Ruckeln), kleiner und schneller beim Start
- Steuerung durch KI-Assistenten (MCP): in den Einstellungen erlauben, dann bedient ein Assistent
  über „meldori-mcp.exe“ die laufende App (alles rückgängig machbar) oder arbeitet ohne Fenster
- Video-Links importieren (z. B. YouTube): Pfeil neben „+ Importieren“ → „Von Link“ oder einfach
  Strg+V – nur eigene oder freigegebene Videos
- Audio vom Video trennen: Rechtsklick auf einen Clip → „Audio trennen“ (Ton kommt als eigener
  Clip auf eine Audiospur)
- Startbildschirm mit zuletzt geöffneten Projekten, Ablagefläche in der leeren Bibliothek
- Eigenschaften in klappbaren Gruppen (Bild, Ton, Geschwindigkeit, Effekte, Übergang)
- Hinweise mit Häkchen bei Teilen, Löschen, Rückgängig usw., weichere Hover-Effekte
- Deutlich weniger Arbeitsspeicher, besonders bei 4K-Videos
- Sprache der Oberfläche in den Einstellungen wählbar

- Automatische Untertitel (Rechtsklick auf einen Clip oder eine Spur → „Untertitel erstellen …“):
  die Spracherkennung läuft komplett auf dem eigenen Rechner, nichts wird hochgeladen. Das Modell
  („Schnell“, „Genau“ oder „Sehr genau“) kommt als Plugin aus dem Katalog und wird geprüft geladen
- Untertitel-Editor: Text korrigieren, zur Stelle springen, Zeilen zusammenlegen oder löschen,
  Stil für alle übernehmen, als SRT-Datei speichern

- Automatik beim Formatwechsel (z. B. 16:9 → 9:16): Bild füllen oder einpassen mit unscharfem
  Hintergrund – auch einzeln per Rechtsklick → Automatik
- Lautstärke beim Export angleichen (Standard: −14 LUFS für YouTube/TikTok, im Profi-Modus wählbar)
- Clips gleich laut machen (Rechtsklick → Automatik → Lautstärke angleichen)
- Musik automatisch leiser, wenn in anderen Clips gesprochen wird – als bearbeitbare Keyframes
- Behoben: Nach „Neu“ konnten Vorschaubilder und Tonwellen des vorigen Projekts erscheinen

- Standbild: Rechtsklick auf einen Videoclip → „Standbild einfügen“ (2 s, Länge änderbar, ohne Ton)
- Rückwärts: Rechtsklick oder Inspektor → „Rückwärts“; eine umgedrehte Kopie (Bild und Ton)
  entsteht im Hintergrund mit Fortschritt am Clip, Zurückschalten stellt das Original wieder her

- Clips direkt im Vorschaubild anklicken, verschieben, an den Ecken skalieren und oben drehen;
  magnetische Hilfslinien an Bildmitte und Rändern (Alt: frei), im Profi-Modus mit exakten Werten
- Zuschneiden: im Bild an den Kanten ziehen oder über den Inspektor; Rechtsklick ins Bild:
  Bild füllen, Einpassen, Zurücksetzen

- Profi-Modus (Einstellungen): Keyframes, Zahlenfelder, Zeitcode mit Einzelbildern, Export-Details,
  Spur-Werkzeuge und Einrasten-Schalter; ohne ihn bleibt Meldori schlicht
- Timeline zeigt Vorschaubilder in Videoclips und die Tonwelle (berechnet im Hintergrund, zwischengespeichert)
- Ein- und Ausblenden per Ziehgriff oben am Clip – für Bild und Ton

## 1.0.1 – 2026-12-10

- Ziehen in die Timeline funktioniert jetzt zuverlässig (Medien, Texte, Formen, Effekte, Übergänge);
  ist die Stelle belegt, landet der Clip auf einer freien oder neuen Spur statt am Spurende
- Dateien aus dem Explorer direkt auf die Timeline ziehen: sie landen genau dort
- Rechtsklick-Menüs für Clips, Spuren, Lineal, Medien, Effekte, Inspektor und Vorschau
- Clips kopieren, ausschneiden, einfügen und duplizieren (Strg+C/X/V/D), alles auswählen (Strg+A)
- Spuren stummschalten bzw. ausblenden; unbenutzte Medien aus dem Projekt entfernen

## 1.0.0 – 2026-12-09

Erste Version von Meldori.

- Schneiden auf mehreren Spuren: Video, Bilder, Ton, Text und Formen; Rückgängig für alles
- Vorschau mit Ton, Keyframes für Position, Größe, Drehung, Deckkraft und Lautstärke
- 12 Effekte, 6 Übergänge, 4 Generatoren, 4 Audio-Effekte (Hall, Echo, Equalizer, Kompressor)
- Texte mit Vorlagen und Animationen
- Export als MP4, MOV, WebM, MP3 oder WAV mit Voreinstellungen für YouTube, TikTok und Instagram;
  Grafikkarten-Beschleunigung (NVIDIA, Intel, AMD)
- Plugins ohne App-Update nachinstallieren: per Datei oder aus dem Katalog, geprüft und in einer Sandbox
- Plugin-SDK für Entwickler (Shader und WebAssembly)
- Automatische Sicherung und Wiederherstellung nach Absturz, automatische Updates
