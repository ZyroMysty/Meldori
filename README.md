# Lumacut (Arbeitstitel)

Einfacher, modularer Video-Editor. Effekte, Übergänge und Textstile sind Plugins und können
ohne App-Update nachinstalliert werden. Ziel, Architektur und Phasen stehen in [PLAN.md](PLAN.md).

## Voraussetzungen (Windows)
- Rust (stable), Node.js ≥ 20
- LLVM/Clang (für die FFmpeg-Anbindung): `winget install LLVM.LLVM`
- WebView2 (bei Windows 11 vorhanden)

## Einrichten
```
npm install          # lädt auch FFmpeg (LGPL-Build) nach third_party/ffmpeg
npm run dev          # App im Entwicklungsmodus
npm test             # Rust-Tests + Typprüfung
npm run build        # Installer (NSIS)
```

Zum Testen neben einer installierten Version:
`npx tauri dev --config '{"identifier":"com.lumacut.test"}'`

## Aufbau
- `crates/editor-*` – Kern-Bibliotheken, unabhängig von Tauri
- `src-tauri/` – App-Hülle (Tauri-Befehle)
- `src/` – Oberfläche (Svelte 5)
- `plugins-builtin/` – mitgelieferte Plugins (gleiches Format wie externe)
- `sdk/` – Plugin-SDK (ab Phase 7)

## Lizenzhinweis FFmpeg
Es wird ausschließlich ein **LGPL**-Build von FFmpeg dynamisch eingebunden (keine GPL-Encoder wie
x264/x265). Ein Test in `editor-media` schlägt fehl, falls doch ein GPL-Build verwendet wird.
