// Filmstreifen und Wellenformen für die Timeline. Werden pro Medium einmal geladen (der Rust-Teil
// speichert sie zwischen) und nacheinander abgeholt, damit die App nicht ins Stocken gerät.
import { invoke } from '@tauri-apps/api/core';
import type { MediaAsset } from './api';

export interface Strip {
  img: ImageBitmap;
  times: Float32Array;
  w: number;
  h: number;
}

export const PEAKS_PER_SECOND = 100;

const strips = new Map<string, Strip | null>();
const waves = new Map<string, Uint8Array | null>();
/** Zählt hoch, sobald neue Daten da sind (die Timeline zeichnet dann neu). */
export const overview = $state({ version: 0 });

const queue: (() => Promise<void>)[] = [];
let running = false;

async function pump() {
  if (running) return;
  running = true;
  while (queue.length) await queue.shift()!().catch(() => {});
  running = false;
}

/** Zwischenspeicher-Schlüssel: IDs beginnen in jedem Projekt neu, deshalb mit Pfad. */
const keyOf = (m: MediaAsset) => `${m.id}|${m.path}`;

const asBuffer = (raw: ArrayBuffer | number[]) => (raw instanceof ArrayBuffer ? raw : new Uint8Array(raw).buffer);

function load(m: MediaAsset) {
  if (m.missing) return;
  if (m.info.video && !strips.has(keyOf(m))) {
    strips.set(keyOf(m), null);
    queue.push(async () => {
      const buf = asBuffer(await invoke<ArrayBuffer | number[]>('media_filmstrip', { id: m.id }));
      const dv = new DataView(buf);
      const [n, w, h] = [dv.getUint32(0, true), dv.getUint32(4, true), dv.getUint32(8, true)];
      const times = new Float32Array(buf.slice(12, 12 + n * 4));
      const img = await createImageBitmap(new Blob([buf.slice(12 + n * 4)], { type: 'image/jpeg' }));
      strips.set(keyOf(m), { img, times, w, h });
      overview.version++;
    });
  }
  if (m.info.audio && !waves.has(keyOf(m))) {
    waves.set(keyOf(m), null);
    queue.push(async () => {
      waves.set(keyOf(m), new Uint8Array(asBuffer(await invoke<ArrayBuffer | number[]>('media_waveform', { id: m.id }))));
      overview.version++;
    });
  }
  pump();
}

/** Filmstreifen eines Mediums (lädt ihn beim ersten Aufruf im Hintergrund). */
export function stripFor(m: MediaAsset): Strip | null {
  load(m);
  return strips.get(keyOf(m)) ?? null;
}

export function waveFor(m: MediaAsset): Uint8Array | null {
  load(m);
  return waves.get(keyOf(m)) ?? null;
}

/** Wellenform sicher laden (wartet, bis sie da ist). */
export async function loadWave(m: MediaAsset): Promise<Uint8Array | null> {
  if (m.missing || !m.info.audio) return null;
  const have = waves.get(keyOf(m));
  if (have) return have;
  try {
    const w = new Uint8Array(asBuffer(await invoke<ArrayBuffer | number[]>('media_waveform', { id: m.id })));
    waves.set(keyOf(m), w);
    overview.version++;
    return w;
  } catch {
    return null;
  }
}

/** Index des letzten Bildes mit Zeit ≤ `t` (Sekunden). */
export function frameIndex(times: Float32Array, t: number): number {
  let lo = 0;
  let hi = times.length - 1;
  while (lo < hi) {
    const mid = (lo + hi + 1) >> 1;
    if (times[mid] <= t) lo = mid;
    else hi = mid - 1;
  }
  return lo;
}
