// Baut die mitgelieferten WASM-Plugins (plugins-src/) und kopiert sie nach plugins-builtin/<name>/plugin.wasm.
// Braucht einmalig: rustup target add wasm32-unknown-unknown
import { execFileSync } from 'node:child_process';
import { copyFileSync, readdirSync, statSync } from 'node:fs';
import { join } from 'node:path';

const root = join(import.meta.dirname, '..');
const src = join(root, 'plugins-src');
execFileSync('cargo', ['build', '--release', '--target', 'wasm32-unknown-unknown'], { cwd: src, stdio: 'inherit' });
const out = join(src, 'target', 'wasm32-unknown-unknown', 'release');
for (const name of readdirSync(src)) {
  if (!statSync(join(src, name)).isDirectory() || name === 'target') continue;
  const wasm = join(out, `meldori_${name.replace(/-/g, '_')}.wasm`);
  const dest = join(root, 'plugins-builtin', name, 'plugin.wasm');
  copyFileSync(wasm, dest);
  console.log(`${name}: ${(statSync(dest).size / 1024).toFixed(1)} KB`);
}
