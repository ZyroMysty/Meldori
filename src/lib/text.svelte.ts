// Textvorlagen und Hinzufügen von Generator-Clips (Text, Farbfläche, Form …).
import { TICKS_PER_SECOND as T, clipEnd, type Edit, type Generator, type Project, type TextSpec } from './api';
import { edit, editor, playhead, selection } from './store.svelte';
import { pluginById } from './plugins.svelte';
import { t } from './i18n/index.svelte';

const base: TextSpec = {
  text: 'Titel',
  font: 'Segoe UI',
  size: 120,
  color: [1, 1, 1, 1],
  bold: true,
  italic: false,
  align: 'center',
  outlineColor: [0, 0, 0, 1],
  outlineWidth: 0,
  boxColor: [0, 0, 0, 0],
  animationIn: 'fade',
  animationOut: 'fade',
  animationDuration: T / 2,
};

/** Stil für automatisch erstellte Untertitel */
export const subtitleStyle: TextSpec = { ...base, text: '', size: 54, bold: false, boxColor: [0, 0, 0, 0.55], animationIn: 'none', animationOut: 'none' };

export interface TextPreset { id: string; label: () => string; spec: TextSpec; x?: number; y?: number }

export const presets: TextPreset[] = [
  { id: 'title', label: () => t('text.presetTitle'), spec: { ...base, text: t('text.presetTitle') } },
  { id: 'subtitle', label: () => t('text.presetSubtitle'), y: 400, spec: { ...base, text: t('text.presetSubtitle'), size: 54, bold: false, boxColor: [0, 0, 0, 0.55] } },
  { id: 'lower', label: () => t('text.presetLower'), x: -520, y: 330, spec: { ...base, text: 'Name\nFunktion', size: 50, align: 'left', boxColor: [0.67, 0.55, 1, 0.9], color: [0.1, 0.08, 0.16, 1], animationIn: 'slideLeft', animationOut: 'slideLeft' } },
  { id: 'typewriter', label: () => t('text.presetTypewriter'), spec: { ...base, text: t('text.presetTypewriter'), font: 'Consolas', size: 72, bold: false, animationIn: 'typewriter', animationDuration: 2 * T } },
  { id: 'outline', label: () => t('text.presetOutline'), spec: { ...base, text: 'WOW!', size: 180, color: [1, 0.9, 0.74, 1], outlineWidth: 8, outlineColor: [0.1, 0.08, 0.16, 1], animationIn: 'pop' } },
];

/** Oberste Videospur, die bei [start, start+dur) frei ist (sonst null = neue Spur). */
function freeTrack(p: Project, start: number, dur: number): string | null {
  for (const tr of p.timeline.tracks) {
    if (tr.kind !== 'video') continue;
    if (tr.clips.every((c) => clipEnd(c) <= start || c.start >= start + dur)) return tr.id;
  }
  return null;
}

/** Legt einen Generator-Clip am Abspielkopf (oder an `start`/`trackId`) ab, in einem Rückgängig-Schritt. */
export async function addGenerator(generator: Generator, opts: { start?: number; trackId?: string | null; x?: number; y?: number } = {}) {
  const p = editor.view?.project;
  if (!p) return;
  const start = Math.round(opts.start ?? playhead.position * T);
  const duration = 5 * T;
  let trackId = opts.trackId !== undefined ? opts.trackId : freeTrack(p, start, duration);
  // IDs vergibt der Kern fortlaufend: neue Spur (falls nötig), dann der Clip
  let next = p.nextId;
  if (trackId === null) next++;
  const clipId = `c${next + 1}`;
  const edits: Edit[] = [{ type: 'addGenerator', trackId, start, duration, generator }];
  for (const [param, v] of [['x', opts.x], ['y', opts.y]] as const) {
    if (v) edits.push({ type: 'setParam', clipId, param, value: v, at: start });
  }
  if (await edit({ type: 'batch', edits })) selection.clips = [clipId];
  else if (trackId !== null) {
    // Stelle doch belegt → auf eine neue Spur
    trackId = null;
    await addGenerator(generator, { ...opts, trackId: null });
  }
}

export const addTextPreset = (preset: TextPreset, start?: number, trackId?: string | null) =>
  addGenerator({ type: 'text', ...preset.spec }, { start, trackId, x: preset.x, y: preset.y });

export function addPluginGenerator(pluginId: string, start?: number, trackId?: string | null) {
  const pl = pluginById(pluginId);
  if (!pl) return;
  const params = Object.fromEntries(Object.entries(pl.defaults).map(([k, v]) => [k, v.map((x) => ({ value: x }))]));
  return addGenerator({ type: 'plugin', pluginId, pluginVersion: pl.version, params }, { start, trackId });
}
