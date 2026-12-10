# Meldori

Einfacher, modularer Video-Editor. Effekte, Übergänge und Textstile sind Plugins und können
ohne App-Update nachinstalliert werden. Ziel, Architektur und Phasen stehen in [PLAN.md](PLAN.md).

## Voraussetzungen (Windows)
- Rust (stable), Node.js ≥ 20
- LLVM/Clang (für die FFmpeg-Anbindung): `winget install LLVM.LLVM`
- Visual Studio mit C++ und CMake (für whisper.cpp; CMake wird automatisch gefunden)
- Für den Installer: NSIS (`makensis.exe`)

## Einrichten
```
npm install          # lädt auch FFmpeg (LGPL-Build) nach third_party/ffmpeg
npm run dev          # App im Entwicklungsmodus (cargo run -p meldori)
npm test             # Rust-Tests
npm run release:build  # Installer (NSIS), siehe RELEASE.md
```

Zum Testen neben einer installierten Version eigene Ordner benutzen:
`$env:MELDORI_IDENTIFIER="com.meldori.test"; npm run dev`

## Aufbau
- `crates/editor-*` – Kern-Bibliotheken, unabhängig von der Oberfläche
  (`editor-host`: App-Zustand und alle Befehle, auch ohne Fenster nutzbar)
- `app/` – native Oberfläche (egui, keine WebView), Installer-Skript in `app/installer/`
- `plugins-builtin/` – mitgelieferte Plugins (gleiches Format wie externe)
- `sdk/` – Plugin-SDK (ab Phase 7)

## Lizenzhinweis FFmpeg
Es wird ausschließlich ein **LGPL**-Build von FFmpeg dynamisch eingebunden (keine GPL-Encoder wie
x264/x265). Ein Test in `editor-media` schlägt fehl, falls doch ein GPL-Build verwendet wird.
