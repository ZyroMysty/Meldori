// Baut Meldori (nativ): Release-Build, Installer (NSIS), Update-Signatur und latest.json.
// Aufruf:  npm run release:build                 → echte App (Updates von GitHub Releases)
//          npm run release:build -- --test 0.9.0 → „Meldori Test“ mit eigener Version,
//                                                  Updates von http://127.0.0.1:8765 (nur zum Testen)
// Ergebnis in dist-release/<version>/: Installer, .sig und latest.json. Veröffentlicht wird nichts.
//
// Signierschlüssel (ohne Passwort): %USERPROFILE%\.tauri\meldori.key – nie ins Repo.
// Verlust = installierte Versionen nehmen keine Updates mehr an. Signiert wird mit dem
// Tauri-Signierwerkzeug (gleiches Format wie 1.x, damit 1.x-Installationen das Update annehmen).
import { execFileSync } from 'node:child_process';
import { copyFileSync, cpSync, existsSync, mkdirSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { join } from 'node:path';
import { toolEnv } from './tools.mjs';

const root = join(import.meta.dirname, '..');
const args = process.argv.slice(2);
const testIdx = args.indexOf('--test');
const test = testIdx >= 0;
const cargoVersion = readFileSync(join(root, 'Cargo.toml'), 'utf8').match(/\[workspace\.package\][^[]*?version\s*=\s*"([^"]+)"/)[1];
const version = test ? args[testIdx + 1] : cargoVersion;
if (!version || !/^\d+\.\d+\.\d+/.test(version)) throw new Error('Version fehlt (z. B. --test 0.9.0)');
const product = test ? 'Meldori Test' : 'Meldori';
const TEST_SERVER = 'http://127.0.0.1:8765';
const RELEASES = 'https://github.com/ZyroMysty/Meldori/releases';

const key = join(homedir(), '.tauri', 'meldori.key');
if (!existsSync(key)) throw new Error(`Signierschlüssel fehlt: ${key}`);

// NSIS: eigenes (Umgebung NSIS) oder das, das Tauri früher heruntergeladen hat
const nsisCandidates = [process.env.NSIS && join(process.env.NSIS, 'makensis.exe'), join(process.env.LOCALAPPDATA ?? '', 'tauri', 'NSIS', 'makensis.exe'), join(process.env.LOCALAPPDATA ?? '', 'tauri', 'NSIS', 'Bin', 'makensis.exe'), 'C:\\Program Files (x86)\\NSIS\\makensis.exe'].filter(Boolean);
const inPath = (() => {
  try {
    return execFileSync('where', ['makensis'], { encoding: 'utf8' }).split(/\r?\n/)[0].trim();
  } catch {
    return null;
  }
})();
const makensis = nsisCandidates.find((p) => existsSync(p)) ?? inPath;
if (!makensis) throw new Error('NSIS (makensis.exe) nicht gefunden – installieren mit: winget install NSIS.NSIS');

console.log(`Baue ${product} ${version} …`);
const env = { ...toolEnv(), MELDORI_BUILD_VERSION: version };
if (test) Object.assign(env, { MELDORI_UPDATE_ENDPOINT: `${TEST_SERVER}/latest.json`, MELDORI_BUILD_IDENTIFIER: 'com.meldori.test' });
execFileSync('cargo', ['build', '--release', '-p', 'meldori', '-p', 'meldori-mcp', '-p', 'meldori-aex-host'], { cwd: root, stdio: 'inherit', env });

// Dateien zusammenstellen
const stage = join(root, 'target', 'stage', product);
rmSync(stage, { recursive: true, force: true });
mkdirSync(join(stage, 'licenses'), { recursive: true });
copyFileSync(join(root, 'target', 'release', 'meldori.exe'), join(stage, 'Meldori.exe'));
copyFileSync(join(root, 'target', 'release', 'meldori-mcp.exe'), join(stage, 'meldori-mcp.exe'));
copyFileSync(join(root, 'target', 'release', 'meldori-aex-host.exe'), join(stage, 'meldori-aex-host.exe'));
const ffbin = join(root, 'third_party', 'ffmpeg', 'bin');
for (const f of readdirSync(ffbin).filter((f) => /^(avcodec|avformat|avutil|swresample|swscale)-\d+\.dll$/i.test(f))) copyFileSync(join(ffbin, f), join(stage, f));
copyFileSync(join(root, 'third_party', 'ffmpeg', 'LICENSE.txt'), join(stage, 'licenses', 'FFmpeg-LICENSE.txt'));
cpSync(join(root, 'plugins-builtin'), join(stage, 'plugins-builtin'), { recursive: true });
// Video-Links: yt-dlp (Unlicense) und Deno (MIT) unter tools/
const yt = join(root, 'third_party', 'yt-dlp');
if (!existsSync(join(yt, 'yt-dlp.exe'))) throw new Error('yt-dlp fehlt – zuerst: node scripts/fetch-ytdlp.mjs');
mkdirSync(join(stage, 'tools'), { recursive: true });
for (const f of ['yt-dlp.exe', 'deno.exe']) if (existsSync(join(yt, f))) copyFileSync(join(yt, f), join(stage, 'tools', f));
for (const f of readdirSync(yt).filter((f) => f.endsWith('-LICENSE.txt'))) copyFileSync(join(yt, f), join(stage, 'licenses', f));

const out = join(root, 'dist-release', version);
if (!test && existsSync(out)) throw new Error(`dist-release/${version} gibt es schon – veröffentlichte Versionen nie überschreiben (Version erhöhen)`);
mkdirSync(out, { recursive: true });
const setupName = `${product}_${version}_x64-setup.exe`;
const setup = join(out, setupName);
execFileSync(makensis, ['/V2', `/DVERSION=${version}`, `/DPRODUCT=${product}`, `/DSRC=${stage}`, `/DOUT=${setup}`, `/DICON=${join(root, 'app', 'icons', 'icon.ico')}`, join(root, 'app', 'installer', 'meldori.nsi')], { stdio: 'inherit' });

// Signieren (minisign, wie der Tauri-Updater es erwartet)
const tauri = join(root, 'node_modules', '.bin', process.platform === 'win32' ? 'tauri.cmd' : 'tauri');
execFileSync(tauri, ['signer', 'sign', '-f', `"${key}"`, '-p', '""', `"${setup}"`], { cwd: root, stdio: 'inherit', shell: process.platform === 'win32' });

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
  platforms: { 'windows-x86_64': { signature: readFileSync(`${setup}.sig`, 'utf8').trim(), url } },
};
writeFileSync(join(out, 'latest.json'), JSON.stringify(latest, null, 2) + '\n');
console.log(`Fertig: ${setup}\n        ${join(out, 'latest.json')}`);
