// Erzeugt kleine, freie Testdateien in test-media/ (mit dem FFmpeg aus third_party).
import { execFileSync } from 'node:child_process';
import { existsSync, mkdirSync } from 'node:fs';
import { join } from 'node:path';

const root = join(import.meta.dirname, '..');
const ffmpeg = join(root, 'third_party', 'ffmpeg', 'bin', 'ffmpeg.exe');
const out = join(root, 'test-media');
mkdirSync(out, { recursive: true });

const files = {
  // 1080p30 H.264 + AAC-Stereo, GOP 60 (Suchen muss bis zu 2 s vorwärts decodieren)
  'h264_1080p30_aac.mp4': [
    '-f', 'lavfi', '-i', 'testsrc2=size=1920x1080:rate=30:duration=10',
    '-f', 'lavfi', '-i', 'sine=frequency=440:sample_rate=44100:duration=10',
    '-c:v', 'libopenh264', '-b:v', '6M', '-g', '60', '-pix_fmt', 'yuv420p',
    '-c:a', 'aac', '-ac', '2', '-shortest',
  ],
  // 720p, 29,97 fps, VP9, ohne Ton
  'vp9_720p2997_noaudio.webm': [
    '-f', 'lavfi', '-i', 'testsrc2=size=1280x720:rate=30000/1001:duration=5',
    '-c:v', 'libvpx-vp9', '-b:v', '1M', '-deadline', 'realtime', '-cpu-used', '8',
  ],
  // Einzelbild
  'still_640x360.png': ['-f', 'lavfi', '-i', 'testsrc2=size=640x360:rate=1:duration=1', '-frames:v', '1'],
  // Wird gleichmäßig heller und lauter (zum Prüfen von „Rückwärts“)
  'ramp_5s.mp4': [
    '-f', 'lavfi', '-i', "color=c=black:s=320x180:r=30:d=5,geq=lum=T*50:cb=128:cr=128",
    '-f', 'lavfi', '-i', "aevalsrc='0.9*t/5*sin(2*PI*440*t)':s=48000:d=5",
    '-c:v', 'libopenh264', '-b:v', '1M', '-g', '30', '-pix_fmt', 'yuv420p', '-c:a', 'aac', '-ac', '2', '-shortest',
  ],
  // Drei Szenen à 2 s mit harten Schnitten (für die Szenenerkennung)
  'scenes_6s.mp4': [
    '-filter_complex', 'testsrc2=s=320x180:r=30:d=2[a];color=c=0x8030c0:s=320x180:r=30:d=2,noise=alls=20:allf=t[b];mandelbrot=s=320x180:r=30,trim=duration=2[c];[a][b][c]concat=n=3:v=1:a=0[v]',
    '-map', '[v]', '-c:v', 'libopenh264', '-b:v', '1M', '-g', '30', '-pix_fmt', 'yuv420p',
  ],
  // Wackelnde Kamera (bekannte Bewegung, für das Stabilisieren)
  'shaky_4s.mp4': [
    '-f', 'lavfi', '-i', "mandelbrot=s=400x260:r=30:start_scale=0.4:end_scale=0.4:outer=normalized_iteration_count,trim=duration=4,crop=320:180:x='40+20*sin(t*13)':y='40+15*sin(t*17+1)'",
    '-c:v', 'libopenh264', '-b:v', '2M', '-g', '30', '-pix_fmt', 'yuv420p',
  ],
  // Klicks mit 120 BPM, erster Schlag bei 0,1 s (für die Takt-Erkennung)
  'beats_120.wav': ['-f', 'lavfi', '-i', "aevalsrc='if(lt(mod(t+0.4\\,0.5)\\,0.03)\\,0.8*sin(2*PI*150*t)\\,0)+0.02*sin(2*PI*330*t)':s=48000:d=8"],
  // Nur Ton (WAV, 48 kHz Mono)
  'tone_48k_mono.wav': ['-f', 'lavfi', '-i', 'sine=frequency=880:sample_rate=48000:duration=3'],
};

for (const [name, args] of Object.entries(files)) {
  const target = join(out, name);
  if (existsSync(target)) continue;
  execFileSync(ffmpeg, ['-hide_banner', '-loglevel', 'error', '-y', ...args, target], { stdio: 'inherit' });
  console.log('erzeugt', name);
}
