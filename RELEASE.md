# Eine neue Version veröffentlichen

Wie bei Wavely: Tauri-Updater, Signatur mit eigenem Schlüssel, `latest.json` als GitHub-Release-Datei.

## Einmalig

- Signierschlüssel liegt in `%USERPROFILE%\.tauri\meldori.key`, ohne Passwort, **nicht** im Repo.
  Er muss gesichert sein: Ohne ihn nehmen installierte Versionen keine Updates mehr an.
  Der öffentliche Teil steht in `src-tauri/tauri.conf.json` (`plugins.updater.pubkey`).
- Updates kommen von
  `https://github.com/ZyroMysty/Meldori/releases/latest/download/latest.json`.

## Ablauf

1. Neue Punkte stehen in `CHANGELOG.md` unter „Unveröffentlicht“. Beim Versionssprung verschiebst du
   sie in einen Abschnitt `## <version> – <Datum>`.
2. Version erhöhen: `Cargo.toml` (`[workspace.package]`), `package.json`, `src-tauri/tauri.conf.json`.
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

Wichtig: Nur ein Release-Build zeigt Fehler in der Content-Security-Policy, denn im
Entwicklungsmodus gilt sie nicht. Deshalb vor jeder Veröffentlichung einmal den Testbuild starten
und die Vorschau ansehen.
