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
  video: { width: number; height: number; frameRate: { num: number; den: number }; codec: string; still: boolean } | null;
  audio: { sampleRate: number; channels: number; codec: string } | null;
}

export interface MediaAsset {
  id: string;
  path: string;
  name: string;
  info: MediaInfo;
  missing?: boolean;
}

export type TrackKind = 'video' | 'audio';

export type Easing = 'linear' | 'easeIn' | 'easeOut' | 'easeInOut' | 'hold';
export interface Keyframe { time: number; value: number; easing: Easing }
export interface Param { value: number; keyframes?: Keyframe[] }
export type ParamName = 'x' | 'y' | 'scale' | 'rotation' | 'opacity' | 'volume';

export interface Clip {
  id: string;
  mediaId: string;
  start: number;
  sourceIn: number;
  sourceOut: number;
  speed: number;
  props: Record<ParamName, Param>;
}

export interface Track {
  id: string;
  kind: TrackKind;
  muted: boolean;
  clips: Clip[];
}

export interface Project {
  schemaVersion: number;
  settings: { width: number; height: number; frameRate: { num: number; den: number }; sampleRate: number };
  media: MediaAsset[];
  timeline: { tracks: Track[] };
  nextId: number;
}

export interface ProjectView {
  project: Project;
  history: { undo: string | null; redo: string | null; dirty: boolean; revision: number };
  file: string | null;
}

export type Edit =
  | { type: 'addClip'; trackId: string; mediaId: string; start: number; sourceIn?: number | null; sourceOut?: number | null }
  | { type: 'moveClip'; clipId: string; trackId: string; start: number }
  | { type: 'trimClip'; clipId: string; start: number; sourceIn: number; sourceOut: number }
  | { type: 'splitClip'; clipId: string; at: number }
  | { type: 'deleteClips'; clipIds: string[]; ripple: boolean }
  | { type: 'setParam'; clipId: string; param: ParamName; value: number; at: number }
  | { type: 'addKeyframe'; clipId: string; param: ParamName; at: number }
  | { type: 'removeKeyframe'; clipId: string; param: ParamName; at: number }
  | { type: 'setSpeed'; clipId: string; speed: number }
  | { type: 'addTrack'; kind: TrackKind }
  | { type: 'removeTrack'; trackId: string }
  | { type: 'batch'; edits: Edit[] };

export interface ImportResult {
  view: ProjectView;
  imported: string[];
  failed: { path: string; error: string }[];
}

export const ffmpegInfo = () => invoke<FfmpegInfo>('ffmpeg_info');
export const projectGet = () => invoke<ProjectView>('project_get');
export const importMedia = (paths: string[]) => invoke<ImportResult>('import_media', { paths });
export const applyEdit = (edit: Edit, group: string | null = null) => invoke<ProjectView>('edit', { edit, group });
export const undo = () => invoke<ProjectView>('undo');
export const redo = () => invoke<ProjectView>('redo');
export const projectNew = () => invoke<ProjectView>('project_new');
export const projectOpen = (path: string) => invoke<ProjectView>('project_open', { path });
export const projectSave = (path: string | null) => invoke<ProjectView>('project_save', { path });
export const recoveryAvailable = () => invoke<boolean>('recovery_available');
export const recoveryRestore = () => invoke<ProjectView>('recovery_restore');
export const recoveryDiscard = () => invoke<void>('recovery_discard');
export const mediaThumbnail = (id: string) => invoke<ArrayBuffer>('media_thumbnail', { id });

export const playerPlay = () => invoke<void>('player_play');
export const playerPause = () => invoke<void>('player_pause');
export const playerSeek = (seconds: number) => invoke<void>('player_seek', { seconds });

/** Länge auf der Timeline (Quellausschnitt geteilt durch Tempo), wie editor-core. */
export const clipDuration = (c: Clip) => Math.round((c.sourceOut - c.sourceIn) / (c.speed ?? 1));
/** Quellzeit zu einem Timeline-Zeitpunkt. */
export const sourceTime = (c: Clip, t: number) => c.sourceIn + Math.round((t - c.start) * (c.speed ?? 1));

const ease: Record<Easing, (x: number) => number> = {
  linear: (x) => x,
  easeIn: (x) => x * x * x,
  easeOut: (x) => 1 - (1 - x) ** 3,
  easeInOut: (x) => (x < 0.5 ? 4 * x * x * x : 1 - (-2 * x + 2) ** 3 / 2),
  hold: () => 0,
};

/** Wert eines Parameters zur Quellzeit `t` (gleiche Regeln wie editor-core/anim.rs). */
export function paramAt(p: Param, t: number): number {
  const k = p.keyframes ?? [];
  if (!k.length) return p.value;
  const i = k.findIndex((kf) => kf.time > t);
  if (i === -1) return k[k.length - 1].value;
  if (i === 0) return k[0].value;
  const [a, b] = [k[i - 1], k[i]];
  const x = Math.min(1, Math.max(0, (t - a.time) / (b.time - a.time)));
  return a.value + (b.value - a.value) * ease[a.easing ?? 'linear'](x);
}
export const clipEnd = (c: Clip) => c.start + clipDuration(c);
export const timelineDuration = (p: Project) =>
  Math.max(0, ...p.timeline.tracks.flatMap((t) => t.clips.map(clipEnd)));
export const ticks = (s: number) => Math.round(s * TICKS_PER_SECOND);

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
