# Meldori 2.0 – nativ, per MCP steuerbar, Video-Links

Stand: 10.12.2026 · **abgenommen; N1–N8 gebaut, noch nicht in der App getestet** (Userin: erst alles fertig, dann bauen und testen)

## 1. Entscheidungen der Userin (10.12.)

- **Nativ, keine WebView.** Die Oberfläche soll **genau so aussehen und sich bedienen lassen wie
  heute**. Die Wahl der Bibliothek überlässt sie Claude.
- **MCP:** Die KI soll Meldori **live** steuern (laufende App) **und** ohne Fenster mit
  Projektdateien arbeiten können.
- **Video-Links (YouTube u. a.):** yt-dlp wird **mitgeliefert**. Über das rechtliche Risiko für das
  öffentliche Repo ist sie informiert.
- **Reihenfolge:** zuerst nativ, danach MCP und Video-Links.

## 2. Wahl der Oberfläche: egui (wgpu)

**Warum egui:**
- **Gleicher Look möglich:** Alles wird selbst gezeichnet, also lassen sich Farben, Rundungen,
  Schrift (Segoe UI), Schatten und Abstände 1:1 aus dem heutigen CSS übernehmen.
- **Flüssige Vorschau:** Die Vorschau rendert direkt auf der GPU ins Fenster und nutzt dasselbe
  wgpu-Gerät wie `editor-render`. Der Umweg „GPU → Arbeitsspeicher → WebView“ fällt weg, und damit
  das Ruckeln beim Verschieben und Skalieren.
- **Ausgereift:** Screenreader über AccessKit, Datei-Drop aus dem Explorer (winit), Tastatur.
- **Testbar:** UI-Tests mit `egui_kittest` (simulierte Klicks und Ziehen, Bildvergleich), dazu
  echte Mausbedienung des Fensters.

**Grenze:** „Pixelgleich“ mit dem Browser-Rendering geht nicht ganz, weil Schriftglättung und
Schatten minimal anders aussehen. Ziel ist, dass man im Vergleich keinen Unterschied *bemerkt*.

**Zu prüfen in N2:** egui-wgpu und `editor-render` müssen dieselbe wgpu-Version nutzen (heute 31;
die zuletzt geladene egui-Version 0.37 nutzt 30). Notfalls wird wgpu angeglichen.

## 3. Was bleibt, was neu wird

| Bleibt (Rust, schon fertig) | Wird neu gebaut |
|---|---|
| Projekt, Bearbeitungen, Rückgängig (`editor-core`) | Oberfläche: Timeline, Medien, Text, Effekte, Inspektor, Vorschau-Griffe, alle Dialoge, Menüs, Ziehen (heute ~3 600 Zeilen Svelte) |
| Decoder, Player, Filmstreifen, Wellen (`editor-media`) | Fenster und Ereignisse statt Tauri |
| GPU-Compositor, Text (`editor-render`) | Dateidialoge (`rfd`), Zwischenablage, „Im Explorer zeigen“ |
| Export, Lautheit, Rückwärts (`editor-export`) | Nur eine Instanz und Doppelklick auf `.meldori`/`.meldpack` |
| Plugins WGSL/WASM, Pakete, Signaturen, Katalog | Updater: eigener, **liest dieselbe `latest.json`** |
| Spracherkennung, Untertitel | Installer: eigenes NSIS-Skript |
| Übersetzungen (`de.json`, `en.json`) | — |

**Wichtig für bestehende Nutzer:** 1.x-Installationen sollen sich per Update auf 2.0 heben lassen.
Dafür gilt:
- gleicher Installationsordner und NSIS-Installer;
- gleiche Ordner für Einstellungen, Plugins und Wiederherstellung;
- die Update-Signatur bleibt dieselbe (gleicher Schlüssel).

Das testen wir vor dem Release mit einer echten 1.0.1-Installation.

## 4. Neuer Aufbau

- `crates/editor-host` (neu, ohne Oberfläche): der ganze App-Zustand und alle Befehle, die heute
  in `src-tauri` liegen. Dazu gehören Editor, Wiedergabe, Export, Plugins, Katalog, Untertitel,
  Einstellungen, Wiederherstellung, Filmstreifen, Rückwärts und Automatik. Ereignisse laufen über
  einen Kanal statt `emit`. Diese Schicht nutzen später auch MCP und der fensterlose Modus.
- `app/` (neu): das native Programm (eframe + egui) mit Thema, Layout und allen Bereichen.
- `src-tauri/` und `src/` bleiben bis N6 lauffähig, damit es jederzeit eine funktionierende
  Version gibt. Erst danach werden sie entfernt.

## 5. Phasen

| Phase | Inhalt | Abnahme |
|---|---|---|
| **N1 Kern trennen** | Logik aus `src-tauri` nach `crates/editor-host`; die Tauri-App läuft unverändert darauf | Alle Tests grün; Tauri-App funktioniert wie vorher |
| **N2 Prototyp** | Fenster, Thema, Kopfleiste, Vorschau direkt auf der GPU, Timeline mit Clips ziehen/trimmen, Abspielen | **Userin vergleicht** mit der heutigen App (Bilder nebeneinander); Ziehen/Skalieren flüssig (Ziel 60 fps) |
| **N3 Timeline komplett** | Blenden-Griffe, Filmstreifen, Wellen, Einrasten, Mehrfachauswahl, Rechtsklick-Menüs, Tastenkürzel, Kopieren/Einfügen, Ziehen aus Medien/Explorer | Alle Timeline-Abläufe aus 1.x mit echter Maus |
| **N4 Seitenleisten** | Medien, Text, Effekte, Übergänge, Audio, Inspektor (Profi-Modus, Keyframes, Zahlenfelder), Griffe und Zuschnitt in der Vorschau | Gleiche Funktionen und gleicher Look wie 1.x |
| **N5 Dialoge** | Export, Plugins/Katalog, Installieren, Automatik, Untertitel und Editor, Einstellungen, Format, Wiederherstellung, Update | Jeder Dialog einmal komplett durchgespielt |
| **N6 Abschluss nativ** | NSIS-Installer, eigener Updater, Update von 1.0.1 → 2.0, Screenreader/Tastatur, Tauri und Svelte entfernen | Installer und Update auf echtem Windows getestet; Installer kleiner (keine WebView-Abhängigkeit) |
| **N7 MCP** | `meldori-mcp`: live (lokale Verbindung zur laufenden App, in den Einstellungen einschaltbar) und fensterlos (Projektdatei laden, bearbeiten, speichern, exportieren). Werkzeuge: Projekt lesen, Importieren, Clips setzen/schneiden/verschieben, Text, Effekte, Übergänge, Untertitel, Automatik, Export, **Vorschaubild** | Claude baut per MCP einen kurzen Clip mit Titel und Untertiteln und exportiert ihn, einmal live und einmal ohne Fenster |
| **N8 Video-Links** | „Link importieren“ (auch per Strg+V und MCP); yt-dlp mitgeliefert und selbst aktuell gehalten; Bild und Ton werden von Meldori selbst zusammengeführt; Fortschritt und Abbruch; Hinweis „nur eigene oder freigegebene Videos“ | YouTube-Link in guter Qualität importiert und schneidbar; Fehler (privat, Region, kein Netz) verständlich gemeldet |

Version: **2.0**. Veröffentlicht wird nur auf ausdrücklichen Wunsch. Die Phasen 11–15 (1.1–1.5) sind
fertig, aber unveröffentlicht und gehen in 2.0 auf, sofern die Userin nicht vorher noch eine
1.x-Version möchte.

## 6. Risiken

- **Umfang:** Das ist der größte Umbau bisher. Deshalb gibt es N2 als Prototyp mit Abnahme, bevor
  alles umgezogen wird.
- **Texteingabe:** Umlaute, Akzente und IME sind in egui gut, aber nicht so ausgereift wie im
  Browser. Das wird in N4/N5 gezielt getestet.
- **yt-dlp:** YouTube ändert sich oft. Ohne aktuelles yt-dlp schlägt der Import fehl, deshalb
  aktualisiert Meldori es selbst. Für YouTube kann zusätzlich eine JavaScript-Laufzeit nötig sein
  (wird in N8 geklärt). Das rechtliche Risiko ist bekannt (Abschnitt 1).
- **MCP live:** Die Verbindung ist nur lokal (Named Pipe), standardmäßig aus, und jede Änderung
  ist rückgängig machbar.
