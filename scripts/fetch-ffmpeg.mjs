// Lädt den festgelegten FFmpeg-LGPL-Shared-Build nach third_party/ffmpeg.
// LGPL ist wichtig: siehe PLAN.md, Abschnitt 2 (keine GPL-Komponenten wie x264/x265).
import { createHash } from 'node:crypto';
import { existsSync, mkdirSync, readFileSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { execFileSync } from 'node:child_process';

const TAG = 'autobuild-2026-12-08-12-40';
const ASSET = 'ffmpeg-n9.1-15-gf808c539ae-win64-lgpl-shared-9.1';
const SHA256 = '72de42f51f1010389e26b61e3691c322a8c04350065fabe1e8a26496e114c95d';
const URL = `https://github.com/BtbN/FFmpeg-Builds/releases/download/${TAG}/${ASSET}.zip`;

const root = join(import.meta.dirname, '..');
const thirdParty = join(root, 'third_party');
const target = join(thirdParty, 'ffmpeg');
const marker = join(target, '.build-id');

if (process.platform !== 'win32') {
  console.log('fetch-ffmpeg: nur Windows wird bisher unterstützt, überspringe.');
  process.exit(0);
}
if (existsSync(marker) && readFileSync(marker, 'utf8').trim() === ASSET) {
  console.log(`fetch-ffmpeg: ${ASSET} ist bereits vorhanden.`);
  process.exit(0);
}

console.log(`fetch-ffmpeg: lade ${URL}`);
const res = await fetch(URL);
if (!res.ok) throw new Error(`Download fehlgeschlagen: HTTP ${res.status}`);
const data = Buffer.from(await res.arrayBuffer());
const hash = createHash('sha256').update(data).digest('hex');
if (hash !== SHA256) throw new Error(`Prüfsumme stimmt nicht: ${hash}`);

mkdirSync(thirdParty, { recursive: true });
const zip = join(thirdParty, `${ASSET}.zip`);
writeFileSync(zip, data);
rmSync(target, { recursive: true, force: true });
rmSync(join(thirdParty, ASSET), { recursive: true, force: true });
// tar (bsdtar) ist seit Windows 10 eingebaut und kann ZIP entpacken.
execFileSync('tar', ['-xf', zip, '-C', thirdParty], { stdio: 'inherit' });
renameSync(join(thirdParty, ASSET), target);
rmSync(zip);
writeFileSync(marker, ASSET);
console.log('fetch-ffmpeg: fertig →', target);
