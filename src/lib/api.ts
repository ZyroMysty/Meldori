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
  /** Von Meldori erzeugt (umgedrehte Kopie) – im Medienpool ausgeblendet */
  generated?: boolean;
}

export type TrackKind = 'video' | 'audio';

export type Easing = 'linear' | 'easeIn' | 'easeOut' | 'easeInOut' | 'hold';
export interface Keyframe { time: number; value: number; easing: Easing }
export interface Param { value: number; keyframes?: Keyframe[] }
export type ParamName = 'x' | 'y' | 'scale' | 'rotation' | 'opacity' | 'volume' | 'cropLeft' | 'cropRight' | 'cropTop' | 'cropBottom';

export interface Clip {
  id: string;
  mediaId: string;
  start: number;
  sourceIn: number;
  sourceOut: number;
  speed: number;
  props: Record<ParamName, Param>;
  effects?: EffectInstance[];
  transitionIn?: Transition | null;
  generator?: Generator | null;
  /** Ein-/Ausblenden (Ticks Timeline-Dauer) */
  fadeIn?: number;
  fadeOut?: number;
  /** Standbild: zeigt immer das Bild bei sourceIn */
  hold?: boolean;
  /** Rückwärts: Ursprung der umgedrehten Kopie */
  reversedFrom?: { mediaId: string; sourceIn: number; sourceOut: number } | null;
}

export type TextAnimation = 'none' | 'fade' | 'slideUp' | 'slideLeft' | 'pop' | 'typewriter';
export interface TextSpec {
  text: string;
  font: string;
  size: number;
  color: number[];
  bold: boolean;
  italic: boolean;
  align: 'left' | 'center' | 'right';
  outlineColor: number[];
  outlineWidth: number;
  boxColor: number[];
  animationIn: TextAnimation;
  animationOut: TextAnimation;
  animationDuration: number;
}
export type Generator =
  | ({ type: 'text' } & TextSpec)
  | { type: 'plugin'; pluginId: string; pluginVersion: string; params: Record<string, Param[]> };

export interface EffectInstance { id: string; pluginId: string; pluginVersion: string; enabled: boolean; params: Record<string, Param[]> }
export interface Transition { pluginId: string; pluginVersion: string; duration: number; params: Record<string, Param[]> }

export type Localized = Record<string, string>;
export type ParamSpec = { id: string; label: Localized; animatable?: boolean } & (
  | { type: 'float'; min: number; max: number; default: number; step?: number | null }
  | { type: 'int'; min: number; max: number; default: number }
  | { type: 'bool'; default: boolean }
  | { type: 'enum'; options: { label: Localized }[]; default: number }
  | { type: 'angle'; default: number }
  | { type: 'color'; default: string }
  | { type: 'point'; default: [number, number] }
);
export interface PluginInfo {
  id: string;
  version: string;
  kind: 'video-effect' | 'transition' | 'generator' | 'audio-effect' | 'model';
  /** Modell-Plugins: Größe der Modelldatei, ob sie schon geladen ist */
  modelSize?: number | null;
  modelReady?: boolean;
  name: Localized;
  category: string | null;
  origin: PluginOrigin;
  trust: Trust;
  author: string;
  params: ParamSpec[];
  defaults: Record<string, number[]>;
}
export type PluginOrigin = 'builtin' | 'user' | 'dev';
export type Trust =
  | { level: 'builtin' }
  | { level: 'unsigned' }
  | { level: 'developer'; fingerprint: string }
  | { level: 'catalog'; fingerprint: string }
  | { level: 'dev' };
export interface CatalogVersion { version: string; apiVersion: number; url: string; sha256: string; size: number; published: string }
export interface CatalogEntry {
  id: string;
  name: Localized;
  kind: PluginInfo['kind'];
  category: string | null;
  author: string;
  developer: string;
  verifiedAuthor: boolean;
  description: Localized | null;
  tags: string[];
  latest: string;
  versions: CatalogVersion[];
  icon: string | null;
  preview: string | null;
  downloads: number;
  /** Zusätzlicher Download nach der Installation (Modelle), Bytes */
  downloadSize?: number | null;
}
export interface CatalogView {
  location: string | null;
  autoUpdate: boolean;
  generated: string | null;
  plugins: CatalogEntry[];
  updates: string[];
  error: string | null;
}
export interface PluginList {
  plugins: PluginInfo[];
  errors: { dir: string; id: string | null; message: string }[];
  safeMode: boolean;
  devFolder: string | null;
}
export interface Manifest { id: string; name: Localized; version: string; kind: PluginInfo['kind']; author: { name: string; url?: string | null }; license?: string | null }
export interface PackInfo { manifest: Manifest; trust: Trust; files: number; size: number }
export interface InstallPreview extends PackInfo { installed: string | null; installedOrigin: PluginOrigin | null }

export interface Track {
  id: string;
  kind: TrackKind;
  muted: boolean;
  /** Automatisch erstellte Untertitel */
  subtitles?: boolean;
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
  | { type: 'setTrackMuted'; trackId: string; muted: boolean }
  | { type: 'setFades'; clipId: string; fadeIn: number; fadeOut: number }
  | { type: 'insertFreezeFrame'; clipId: string; at: number; duration: number }
  | { type: 'setKeyframes'; clipId: string; param: ParamName; value: number; keyframes: Keyframe[] }
  | { type: 'addSubtitles'; lines: { start: number; end: number; text: string }[]; style: TextSpec; y: number }
  | { type: 'placeMedia'; mediaId: string; trackId: string; start: number }
  | { type: 'pasteClips'; items: { trackId: string; clip: Clip }[]; start: number; targetTrack?: string | null }
  | { type: 'setKeyframeEasing'; clipId: string; param: ParamName; at: number; easing: Easing }
  | { type: 'removeKeyframe'; clipId: string; param: ParamName; at: number }
  | { type: 'setSpeed'; clipId: string; speed: number }
  | { type: 'addTrack'; kind: TrackKind }
  | { type: 'removeTrack'; trackId: string }
  | { type: 'addEffect'; clipId: string; pluginId: string; pluginVersion: string; params: Record<string, number[]>; index?: number | null }
  | { type: 'removeEffect'; clipId: string; effectId: string }
  | { type: 'moveEffect'; clipId: string; effectId: string; index: number }
  | { type: 'setEffectEnabled'; clipId: string; effectId: string; enabled: boolean }
  | { type: 'setEffectParam'; clipId: string; effectId: string; name: string; component: number; value: number; at: number }
  | { type: 'addEffectKeyframe'; clipId: string; effectId: string; name: string; at: number }
  | { type: 'removeEffectKeyframe'; clipId: string; effectId: string; name: string; at: number }
  | { type: 'setTransition'; clipId: string; pluginId: string; pluginVersion: string; duration: number; params: Record<string, number[]> }
  | { type: 'setTransitionParam'; clipId: string; name: string; component: number; value: number }
  | { type: 'removeTransition'; clipId: string }
  | { type: 'addGenerator'; trackId: string | null; start: number; duration: number; generator: Generator }
  | { type: 'setText'; clipId: string; text: TextSpec }
  | { type: 'setGeneratorParam'; clipId: string; name: string; component: number; value: number }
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
export const pluginsList = () => invoke<PluginList>('plugins_list');
export const pluginInspect = (path: string) => invoke<InstallPreview>('plugin_inspect', { path });
export const pluginInstall = (path: string) => invoke<PackInfo>('plugin_install', { path });
export const pluginUninstall = (id: string) => invoke<void>('plugin_uninstall', { id });
export const devFolderSet = (path: string | null) => invoke<void>('dev_folder_set', { path });
export const pendingFiles = () => invoke<string[]>('pending_files');
export const catalogGet = () => invoke<CatalogView>('catalog_get');
export const catalogRefresh = () => invoke<void>('catalog_refresh');
export const catalogSetLocation = (location: string | null) => invoke<void>('catalog_set_location', { location });
export const catalogSetAutoUpdate = (enabled: boolean) => invoke<void>('catalog_set_auto_update', { enabled });
export const catalogInstall = (id: string) => invoke<PackInfo>('catalog_install', { id });
export const catalogAsset = (url: string) => invoke<ArrayBuffer>('catalog_asset', { url });
export const appReady = () => invoke<void>('app_ready');
export const fontsList = () => invoke<string[]>('fonts_list');

export type Container = 'mp4' | 'mov' | 'webm' | 'mp3' | 'wav';
export type VideoCodec = 'h264' | 'hevc' | 'av1' | 'vp9';
export type Quality = 'low' | 'medium' | 'high';
export interface ExportSettings {
  path: string;
  container: Container;
  videoCodec: VideoCodec;
  width: number;
  height: number;
  quality: Quality;
  hardware: boolean;
  range: [number, number] | null;
  /** Lautheit angleichen (LUFS), null = aus */
  loudnessTarget?: number | null;
}
export interface ExportProgress { done: number; total: number; elapsedSecs: number; etaSecs: number; encoder: string }
export interface ExportReport { path: string; videoEncoder: string | null; audioEncoder: string | null; seconds: number; elapsedSecs: number }
export const exportStart = (settings: ExportSettings) => invoke<void>('export_start', { settings });
export const exportCancel = () => invoke<void>('export_cancel');
export const exportFramePng = (path: string, seconds: number, shortSide: number) => invoke<void>('export_frame_png', { path, seconds, shortSide });
export const projectSetFormat = (width: number, height: number, fpsNum: number, fpsDen: number) =>
  invoke<ProjectView>('project_set_format', { width, height, fpsNum, fpsDen });

/** Ausgabegröße für eine kurze Seite im Projektformat (wie editor-export::size_for). */
export function sizeFor(p: Project, short: number): [number, number] {
  const { width: w, height: h } = p.settings;
  const k = short / Math.min(w, h);
  return [Math.round(w * k) & ~1, Math.round(h * k) & ~1];
}
export const mediaRemove = (id: string) => invoke<ProjectView>('media_remove', { id });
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
  const raw = await invoke<ArrayBuffer | number[]>('player_frame');
  // Normal kommt ein ArrayBuffer; fällt Tauri auf postMessage zurück, eine Zahlenliste.
  const buf = raw instanceof ArrayBuffer ? raw : new Uint8Array(raw).buffer;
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
