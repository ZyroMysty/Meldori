// Werkzeuge für den Rust-Build finden, ohne Systemeinstellungen zu ändern:
// CMake (für whisper.cpp) bringt Visual Studio mit, es liegt aber oft nicht im Suchpfad.
// Aufruf als Programm: node scripts/tools.mjs <befehl …>  → startet den Befehl mit ergänztem PATH.
import { execFileSync, spawn } from 'node:child_process';
import { existsSync } from 'node:fs';
import { delimiter, join } from 'node:path';
import { pathToFileURL } from 'node:url';

function has(cmd) {
  try {
    execFileSync(process.platform === 'win32' ? 'where' : 'which', [cmd], { stdio: 'ignore' });
    return true;
  } catch {
    return false;
  }
}

/** Umgebung mit CMake (aus Visual Studio) im PATH, falls nötig. */
export function toolEnv(env = process.env) {
  const out = { ...env };
  if (process.platform !== 'win32' || has('cmake')) return out;
  const vswhere = join(env['ProgramFiles(x86)'] ?? 'C:\\Program Files (x86)', 'Microsoft Visual Studio', 'Installer', 'vswhere.exe');
  if (!existsSync(vswhere)) return out;
  try {
    const vs = execFileSync(vswhere, ['-latest', '-products', '*', '-property', 'installationPath'], { encoding: 'utf8' }).trim();
    const cmake = join(vs, 'Common7', 'IDE', 'CommonExtensions', 'Microsoft', 'CMake', 'CMake', 'bin');
    if (existsSync(join(cmake, 'cmake.exe'))) out.PATH = `${cmake}${delimiter}${env.PATH ?? env.Path ?? ''}`;
  } catch {
    /* ohne CMake schlägt der Build mit einer klaren Meldung fehl */
  }
  return out;
}

if (import.meta.url === pathToFileURL(process.argv[1]).href) {
  const [cmd, ...args] = process.argv.slice(2);
  const child = spawn(cmd, args, { stdio: 'inherit', shell: true, env: toolEnv() });
  child.on('exit', (code) => process.exit(code ?? 1));
}
