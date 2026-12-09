// Typisierte Wrapper um die Tauri-Befehle aus src-tauri/src.
import { invoke } from '@tauri-apps/api/core';

export interface FfmpegInfo {
  avutilVersion: string;
  avcodecVersion: string;
  avformatVersion: string;
  license: string;
  encoders: string[];
}

/** Zeit in Ticks (705 600 000 pro Sekunde), siehe editor-core/src/time.rs */
export const TICKS_PER_SECOND = 705_600_000;

export interface MediaInfo {
  duration: number;
  video: { width: number; height: number; frameRate: { num: number; den: number }; codec: string } | null;
  audio: { sampleRate: number; channels: number; codec: string } | null;
}

export interface MediaAsset {
  id: string;
  path: string;
  name: string;
  info: MediaInfo;
}

export interface ImportResult {
  imported: MediaAsset[];
  failed: { path: string; error: string }[];
}

export const ffmpegInfo = () => invoke<FfmpegInfo>('ffmpeg_info');
export const importMedia = (paths: string[]) => invoke<ImportResult>('import_media', { paths });
export const mediaThumbnail = (id: string) => invoke<ArrayBuffer>('media_thumbnail', { id });

export const playerLoad = (id: string) => invoke<MediaInfo>('player_load', { id });
export const playerPlay = () => invoke<void>('player_play');
export const playerPause = () => invoke<void>('player_pause');
export const playerSeek = (seconds: number) => invoke<void>('player_seek', { seconds });

export interface PlayerFrame {
  position: number;
  playing: boolean;
  image: ImageData | null;
}

/** Holt Position und ggf. ein neues Bild (Binärformat siehe playback.rs). */
export async function playerFrame(): Promise<PlayerFrame> {
  const buf = await invoke<ArrayBuffer>('player_frame');
  const dv = new DataView(buf);
  const flags = dv.getUint32(8, true);
  let image: ImageData | null = null;
  if (flags & 2) {
    const w = dv.getUint32(12, true);
    const h = dv.getUint32(16, true);
    image = new ImageData(new Uint8ClampedArray(buf, 24, w * h * 4), w, h);
  }
  return { position: dv.getFloat64(0, true), playing: (flags & 1) !== 0, image };
}

export const seconds = (ticks: number) => ticks / TICKS_PER_SECOND;

/** 0:03.25 bzw. 1:02:03.25 */
export function formatTime(s: number): string {
  const sign = s < 0 ? '-' : '';
  s = Math.abs(s);
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const sec = (s % 60).toFixed(2).padStart(5, '0');
  return h > 0 ? `${sign}${h}:${String(m).padStart(2, '0')}:${sec}` : `${sign}${m}:${sec}`;
}
