# Meldori – Regeln für Claude

Diese Datei liest Claude bei jeder Sitzung in diesem Projekt. Alles hier gilt immer.

## Jede Funktion auch per MCP
- Jede neue Funktion und jede Änderung an einer bestehenden bekommt auch ein MCP-Werkzeug.
- Die Werkzeuge stehen in `crates/editor-host/src/remote.rs`: Eintrag in der Werkzeugliste (`tool(...)`) und ein Zweig in der Auswertung.
- Nach dem Einbau beide Modi testen: ohne Fenster (`meldori-mcp --headless`) und live in der laufenden App.
- Testskript für MCP: einfach JSON-Schritte über stdio an `target/release/meldori-mcp.exe` schicken (Ablauf: `initialize`, `tools/list`, `tools/call`).

## Nach jedem Bau aufräumen
- Alle zum Testen gestarteten Prozesse beenden (`Meldori.exe`, `meldori-mcp.exe`, Messprogramme). So wird der Arbeitsspeicher wieder frei.
- Temporäre Ordner und Dateien löschen:
  - `target/stage`
  - `target/mem-test`, `target/host-test`, `target/refresh-test`, `target/mem-media`, `target/check.log`
  - Testbauten in `dist-release/` (zum Beispiel `0.9.0`). Ordner veröffentlichter Versionen (`1.0.0`, `1.0.1` …) bleiben.
- Testeinstellungen unter `%APPDATA%\com.meldori.mcptest` und `com.meldori.test` wieder entfernen.
- Wenn `target/` über 15 GB groß ist: `cargo clean`. Danach dauert der nächste Bau länger, das ist in Ordnung.

## Git und GitHub
- Nur lokal committen. Nie pushen, keine GitHub-Aktionen oder CI auslösen, das kostet Geld.
- Keine `Co-Authored-By`-Zeile in Commits.
- Veröffentlichen (Release, Katalog) nur, wenn ausdrücklich gewünscht.

## Sparsam arbeiten
- Die Tokens sind knapp: kurze Ausgaben, Logs nur gefiltert lesen.
- Prüfen: `node scripts/check.mjs` (Debug-Bau) oder `node scripts/check.mjs test` (mit Tests). Die volle Ausgabe steht in `target/check.log`.
- `check.mjs` baut nur Debug. Für Tests in der App vorher `cargo build --release -p meldori -p meldori-mcp`.
- Installer: `npm run release:build` (echte Version) oder `npm run release:build -- --test 0.9.0` (separate App „Meldori Test“).
- Bestehende Versionsordner in `dist-release/` nie überschreiben.

## Technik
- Alles nativ (eframe/egui mit wgpu), auf keinen Fall eine WebView.
- Aussehen: Farben und Schriften aus `app/src/theme.rs`. Die Farbauswahl bleibt.
- Texte immer in beiden Sprachdateien: `app/i18n/de.json` und `app/i18n/en.json`.
- App getrennt von der echten Installation starten: Umgebungsvariable `MELDORI_IDENTIFIER` setzen, zum Beispiel `com.meldori.mcptest`.
- In der Claude-App ist `%APPDATA%` umgeleitet. Pfadtests können daher anders aussehen als auf dem echten System.
- Klicktests in der App:
  - Die App über eine `.cmd`-Datei mit `explorer.exe` starten. Aus der Sandbox gestartet nimmt sie keine Klicks an.
  - Klicks über die Computer-Use-Werkzeuge (`request_access` mit „Meldori.exe“).
  - Deren Bildschirmfoto ist grau, also mit `PrintWindow` fotografieren.
  - Umrechnung: Klick-Koordinate = (Fensterposition in physischen Pixeln) ÷ 1,32. Das Fenster muss auf dem Hauptbildschirm liegen.
  - So gestartet nutzt die App den echten AppData-Ordner und nicht den umgeleiteten, und MCP aus der Sandbox erreicht sie dann nicht.
- Ein verdecktes Meldori-Fenster zeichnet nicht neu: Hinweise und Animationen erscheinen dann erst bei der nächsten Eingabe. Vor Klicktests sicherstellen, dass das Fenster sichtbar vorne liegt, sonst täuschen fehlende Hinweise einen Fehler vor.
- Testläufe, die Meldori oder `meldori-mcp` hart beenden, hinterlassen `starting.lock` im Datenordner. Der nächste Start läuft dann im abgesicherten Modus, ohne fremde Plugins: die Datei vor dem nächsten Test löschen.
- After-Effects-Brücke (`tools/meldori-aex-host`, `crates/editor-plugins/src/aex.rs`):
  - Die Strukturen sind aus der öffentlichen Doku nachgebaut. Adobe-SDK-Dateien nie ins Repo.
  - Offsets, die Saber bestätigt hat: `pica_basicP` in_data+384, `out_flags2` out_data+400, `PF_ParamDef` Kopf 56 + Union.
  - Unbekannte Host-Funktionen melden sich als `[aex] unbekannt …` auf stderr.
  - Testplugin der Userin: `D:\pl\VideoCopilot\Saber.aex`.
- Speicher messen: `cargo run --release -p editor-host --example memprobe -- <video>`.
