// Bauen/Testen mit knapper Ausgabe: nur Fehler (gekürzt) und eine Zusammenfassung.
// Aufruf:  node scripts/check.mjs            → cargo build --workspace --tests
//          node scripts/check.mjs test       → zusätzlich alle Tests (Anzahl bestanden/fehlgeschlagen)
//          node scripts/check.mjs -p meldori → nur ein Paket
// Volle Ausgabe steht danach in target/check.log.
import { spawnSync } from 'node:child_process';
import { mkdirSync, writeFileSync } from 'node:fs';
import { delimiter, join } from 'node:path';
import { toolEnv } from './tools.mjs';

const root = join(import.meta.dirname, '..');
const args = process.argv.slice(2);
const test = args.includes('test');
const pkg = args.includes('-p') ? ['-p', args[args.indexOf('-p') + 1]] : ['--workspace'];
const env = toolEnv();
env.PATH = `${join(root, 'third_party', 'ffmpeg', 'bin')}${delimiter}${env.PATH ?? env.Path ?? ''}`;

function run(cargoArgs) {
  const r = spawnSync('cargo', cargoArgs, { cwd: root, env, encoding: 'utf8', shell: true, maxBuffer: 1 << 28 });
  return { code: r.status ?? 1, out: (r.stdout ?? '') + (r.stderr ?? '') };
}

/** Fehlerblöcke („error…“ bis zur nächsten Leerzeile), höchstens `max` Stück, je 14 Zeilen. */
function errors(out, max = 6) {
  const lines = out.split(/\r?\n/);
  const blocks = [];
  for (let i = 0; i < lines.length && blocks.length < max; i++) {
    if (!/^error(\[E\d+\])?:/.test(lines[i]) || /could not compile|aborting due/.test(lines[i])) continue;
    const b = [];
    for (let j = i; j < lines.length && b.length < 14 && (j === i || lines[j].trim() !== ''); j++) b.push(lines[j]);
    blocks.push(b.join('\n'));
  }
  return blocks;
}

mkdirSync(join(root, 'target'), { recursive: true });
let log = '';
const build = run(['build', '--tests', ...pkg]);
log += build.out;
const warnings = (build.out.match(/^warning: /gm) ?? []).length;
if (build.code !== 0) {
  for (const b of errors(build.out)) console.log(b + '\n');
  console.log(`BAU FEHLGESCHLAGEN (${errors(build.out, 999).length} Fehler, ${warnings} Warnungen)`);
} else if (!test) {
  console.log(`Bau ok (${warnings} Warnungen)`);
} else {
  const t = run(['test', ...pkg]);
  log += t.out;
  let passed = 0;
  let failed = 0;
  for (const m of t.out.matchAll(/test result: \w+\. (\d+) passed; (\d+) failed/g)) {
    passed += Number(m[1]);
    failed += Number(m[2]);
  }
  const fails = [...t.out.matchAll(/^test (\S+) \.\.\. FAILED/gm)].map((m) => m[1]);
  const panics = [...t.out.matchAll(/panicked at ([^\n]+)\n([^\n]+)/g)].slice(0, 4).map((m) => `  ${m[1]}\n    ${m[2]}`);
  if (t.code !== 0 && passed + failed === 0) for (const b of errors(t.out)) console.log(b + '\n');
  console.log(`Tests: ${passed} bestanden, ${failed} fehlgeschlagen${fails.length ? ' – ' + fails.join(', ') : ''}`);
  if (panics.length) console.log(panics.join('\n'));
}
writeFileSync(join(root, 'target', 'check.log'), log);
process.exit(build.code);
