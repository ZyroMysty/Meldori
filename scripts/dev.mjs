// Startet Meldori im Entwicklungsmodus (cargo run), mit den FFmpeg-DLLs im Suchpfad.
// Weitere Argumente gehen an cargo, z. B.: npm run dev -- --release
import { spawn } from 'node:child_process';
import { delimiter, join } from 'node:path';
import { toolEnv } from './tools.mjs';

const root = join(import.meta.dirname, '..');
const env = toolEnv();
env.PATH = `${join(root, 'third_party', 'ffmpeg', 'bin')}${delimiter}${env.PATH ?? env.Path ?? ''}`;
const child = spawn('cargo', ['run', '-p', 'meldori', ...process.argv.slice(2)], { cwd: root, stdio: 'inherit', shell: true, env });
child.on('exit', (code) => process.exit(code ?? 1));
