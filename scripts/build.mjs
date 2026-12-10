// Baut Meldori: Release-Build, Installer (NSIS), Update-Signatur und latest.json.
// Aufruf:  npm run release:build                 → echte App (Updates von GitHub Releases)
//          npm run release:build -- --test 0.9.0 → „Meldori Test“ mit eigener Version,
//                                                  Updates von http://127.0.0.1:8765 (nur zum Testen)
// Ergebnis in dist-release/<version>/: Installer, .sig und latest.json. Veröffentlicht wird nichts.
//
// Signierschlüssel (ohne Passwort): %USERPROFILE%\.tauri\meldori.key – nie ins Repo.
// Verlust = installierte Versionen nehmen keine Updates mehr an.

import { execFileSync } from 'node:child_process';
import { copyFileSync, existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { join } from 'node:path';
import { toolEnv } from './tools.mjs';

const root = join(import.meta.dirname, '..');
const args = process.argv.slice(2);
const testIdx = args.indexOf('--test');
const test = testIdx >= 0;
const conf = JSON.parse(readFileSync(join(root, 'src-tauri', 'tauri.conf.json'), 'utf8'));
const version = test ? args[testIdx + 1] : conf.version;
if (!version || !/^\d+\.\d+\.\d+/.test(version)) throw new Error('Version fehlt (z. B. --test 0.9.0)');
const product = test ? 'Meldori Test' : conf.productName;
const TEST_SERVER = 'http://127.0.0.1:8765';
const RELEASES = 'https://github.com/ZyroMysty/Meldori/releases';

// Ohne diese CSP-Regel fällt Tauri im Release auf langsames postMessage zurück (Vorschau bricht)
if (!/connect-src[^;]*ipc:/.test(conf.app.security.csp)) throw new Error('CSP: connect-src muss ipc: erlauben');

const key = join(homedir(), '.tauri', 'meldori.key');
if (!existsSync(key)) throw new Error(`Signierschlüssel fehlt: ${key}`);

const override = {
  version,
  ...(test && {
    identifier: 'com.meldori.test',
    productName: product,
    plugins: { updater: { endpoints: [`${TEST_SERVER}/latest.json`], dangerousInsecureTransportProtocol: true } },
  }),
};

console.log(`Baue ${product} ${version} …`);
const tauri = join(root, 'node_modules', '.bin', process.platform === 'win32' ? 'tauri.cmd' : 'tauri');
// Als Datei übergeben: über die Windows-Shell gehen Anführungszeichen in JSON verloren
const overrideFile = join(root, 'target', 'release-override.json');
mkdirSync(join(root, 'target'), { recursive: true });
writeFileSync(overrideFile, JSON.stringify(override));
execFileSync(tauri, ['build', '--config', `"${overrideFile}"`], {
  cwd: root,
  stdio: 'inherit',
  shell: process.platform === 'win32',
  env: { ...toolEnv(), TAURI_SIGNING_PRIVATE_KEY: readFileSync(key, 'utf8').trim(), TAURI_SIGNING_PRIVATE_KEY_PASSWORD: '' },
});

const setupName = `${product}_${version}_x64-setup.exe`;
const bundle = join(root, 'target', 'release', 'bundle', 'nsis');
const out = join(root, 'dist-release', version);
mkdirSync(out, { recursive: true });
for (const f of [setupName, `${setupName}.sig`]) copyFileSync(join(bundle, f), join(out, f));

// Notizen aus CHANGELOG.md: Abschnitt „## <version>“ (sonst „Unveröffentlicht“)
const changelog = readFileSync(join(root, 'CHANGELOG.md'), 'utf8');
const section = (title) => changelog.split(/^## /m).find((s) => s.startsWith(title))?.split('\n').slice(1).join('\n').trim();
const notes = section(version) ?? section('Unveröffentlicht') ?? '';

const fileName = setupName.replaceAll(' ', '.'); // GitHub ersetzt Leerzeichen in Asset-Namen
const url = test ? `${TEST_SERVER}/${encodeURIComponent(setupName)}` : `${RELEASES}/download/v${version}/${fileName}`;
const latest = {
  version,
  notes,
  pub_date: new Date().toISOString(),
  platforms: { 'windows-x86_64': { signature: readFileSync(join(out, `${setupName}.sig`), 'utf8').trim(), url } },
};
writeFileSync(join(out, 'latest.json'), JSON.stringify(latest, null, 2) + '\n');
console.log(`Fertig: ${join(out, setupName)}\n        ${join(out, 'latest.json')}`);
