# Eine neue Version veröffentlichen

Eigener Updater (seit 2.0, nativ), aber im gleichen Format wie der frühere Tauri-Updater: Signatur
mit eigenem Schlüssel, `latest.json` als GitHub-Release-Datei. Dadurch nehmen auch 1.x-Installationen
das Update auf 2.0 an.

## Einmalig

- Signierschlüssel liegt in `%USERPROFILE%\.tauri\meldori.key`, ohne Passwort, **nicht** im Repo.
  Er muss gesichert sein: Ohne ihn nehmen installierte Versionen keine Updates mehr an.
  Der öffentliche Teil steht in `app/src/updater.rs` (`PUBKEY`). Signiert wird mit
  `tauri signer` (nur noch als Bauwerkzeug in `package.json`).
- Updates kommen von
  `https://github.com/ZyroMysty/Meldori/releases/latest/download/latest.json`.

## Ablauf

1. Neue Punkte stehen in `CHANGELOG.md` unter „Unveröffentlicht“. Beim Versionssprung verschiebst du
   sie in einen Abschnitt `## <version> – <Datum>`.
2. Version erhöhen: `Cargo.toml` (`[workspace.package]`) und `package.json`.
3. Committen.
4. `npm run release:build`. Ergebnis in `dist-release/<version>/`:
   - `Meldori_<version>_x64-setup.exe`
   - `Meldori_<version>_x64-setup.exe.sig`
   - `latest.json`
5. **Veröffentlichen (öffentlich, nur auf ausdrücklichen Wunsch):** GitHub-Release `v<version>`
   anlegen und den Installer sowie `latest.json` hochladen. Ab dann bekommen alle installierten
   Versionen das Update angeboten.

## Testen ohne Veröffentlichen

```
npm run release:build -- --test 0.9.0
npm run release:build -- --test 0.9.1
```

Das baut „Meldori Test“ mit eigenem Identifier, Updates kommen von `http://127.0.0.1:8765`.
Ablauf: 0.9.0 installieren (`/S` = still), den Ordner `dist-release/0.9.1` über einen lokalen
Webserver auf Port 8765 ausliefern und in der App auf **Einstellungen → Jetzt nach Updates suchen**
klicken. Danach deinstallieren: `%LOCALAPPDATA%\Meldori Test\uninstall.exe /S`.

Vor jeder Veröffentlichung einmal den Testbuild installieren und starten (Release-Build verhält sich
anders als der Entwicklungsmodus, z. B. ohne Konsolenfenster).

Update von 1.x: Der neue Installer installiert in denselben Ordner (`%LOCALAPPDATA%\Meldori`),
ersetzt `editor-app.exe` durch `Meldori.exe` und übernimmt Verknüpfungen, Dateizuordnungen und den
Deinstallations-Eintrag. Einstellungen, Plugins und Projekte bleiben.
