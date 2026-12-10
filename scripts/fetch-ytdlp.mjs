// Holt yt-dlp (für Video-Links) und Deno (JavaScript-Laufzeit, braucht yt-dlp für YouTube) nach
// third_party/yt-dlp. Beide werden mit Meldori ausgeliefert; yt-dlp aktualisiert sich danach selbst.
import { execFileSync } from 'node:child_process';
import { existsSync, mkdirSync, rmSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';

const dir = join(import.meta.dirname, '..', 'third_party', 'yt-dlp');
mkdirSync(dir, { recursive: true });

async function get(url, file) {
  const r = await fetch(url, { redirect: 'follow' });
  if (!r.ok) throw new Error(`${url}: ${r.status}`);
  writeFileSync(file, Buffer.from(await r.arrayBuffer()));
}

const force = process.argv.includes('--force');
if (force || !existsSync(join(dir, 'yt-dlp.exe'))) {
  console.log('fetch-ytdlp: lade yt-dlp …');
  await get('https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp.exe', join(dir, 'yt-dlp.exe'));
  await get('https://raw.githubusercontent.com/yt-dlp/yt-dlp/master/LICENSE', join(dir, 'yt-dlp-LICENSE.txt'));
}
if (force || !existsSync(join(dir, 'deno.exe'))) {
  console.log('fetch-ytdlp: lade Deno …');
  const zip = join(dir, 'deno.zip');
  await get('https://github.com/denoland/deno/releases/latest/download/deno-x86_64-pc-windows-msvc.zip', zip);
  execFileSync('powershell', ['-NoProfile', '-Command', `Expand-Archive -Force -LiteralPath '${zip}' -DestinationPath '${dir}'`], { stdio: 'inherit' });
  rmSync(zip);
  await get('https://raw.githubusercontent.com/denoland/deno/main/LICENSE.md', join(dir, 'deno-LICENSE.txt'));
}
console.log('fetch-ytdlp: yt-dlp und Deno sind vorhanden.');
