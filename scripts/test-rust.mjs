// Führt `cargo test` aus, mit den FFmpeg-DLLs im PATH (sonst starten die Test-Programme nicht).
import { spawnSync } from 'node:child_process';
import { join, delimiter } from 'node:path';
import { toolEnv } from './tools.mjs';

const bin = join(import.meta.dirname, '..', 'third_party', 'ffmpeg', 'bin');
const base = toolEnv(); // CMake für whisper.cpp
const env = { ...base, PATH: `${bin}${delimiter}${base.PATH ?? base.Path}` };
const r = spawnSync('cargo', ['test', '--workspace', ...process.argv.slice(2)], { stdio: 'inherit', env, shell: false });
process.exit(r.status ?? 1);
