// Automatische Untertitel: Modell wählen, erstellen lassen, Ergebnis als Untertitel-Spur anlegen.
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { save } from '@tauri-apps/plugin-dialog';
import { TICKS_PER_SECOND } from './api';
import { edit, editor, toast } from './store.svelte';
import { plugins } from './plugins.svelte';
import { subtitleStyle } from './text.svelte';
import { t } from './i18n/index.svelte';

export const subs = $state<{
  dialog: boolean;
  /** Clips, aus deren Ton erstellt wird (leer = ganze Timeline) */
  clipIds: string[];
  running: boolean;
  progress: number;
  error: string | null;
  editorTrack: string | null;
  /** Modell-Downloads: Plugin-ID → 0–1 */
  downloads: Record<string, number>;
}>({ dialog: false, clipIds: [], running: false, progress: 0, error: null, editorTrack: null, downloads: {} });

export const models = () => plugins.plugins.filter((p) => p.kind === 'model');

let listening = false;
export function listenSubtitles() {
  if (listening) return;
  listening = true;
  listen<number>('subtitles-progress', (e) => (subs.progress = e.payload / 100));
  listen<{ lines: { start: number; end: number; text: string }[]; language: string; error: string | null }>('subtitles-done', async (e) => {
    subs.running = false;
    if (e.payload.error) {
      if (!/abgebrochen|cancel/i.test(e.payload.error)) subs.error = e.payload.error;
      return;
    }
    if (!e.payload.lines.length) {
      subs.error = t('subs.nothing');
      return;
    }
    const p = editor.view?.project;
    const y = Math.round((p?.settings.height ?? 1080) * 0.37);
    if (await edit({ type: 'addSubtitles', lines: e.payload.lines, style: subtitleStyle, y })) {
      subs.dialog = false;
      subs.editorTrack = editor.view?.project.timeline.tracks.find((tr) => tr.subtitles)?.id ?? null;
      toast(t('subs.done').replace('{n}', String(e.payload.lines.length)).replace('{lang}', e.payload.language));
    }
  });
  listen<{ id: string; done: number; total: number }>('model-progress', (e) => (subs.downloads[e.payload.id] = e.payload.done / Math.max(1, e.payload.total)));
  listen<{ id: string; error: string | null }>('model-done', (e) => {
    delete subs.downloads[e.payload.id];
    toast(e.payload.error ? `${t('subs.downloadFailed')}: ${e.payload.error}` : t('subs.downloaded'));
  });
}

export function openSubtitles(clipIds: string[] = []) {
  listenSubtitles();
  Object.assign(subs, { dialog: true, clipIds, error: null, progress: 0 });
}

export async function startSubtitles(modelId: string, language: string) {
  Object.assign(subs, { running: true, progress: 0, error: null });
  try {
    await invoke('subtitles_start', { modelId, language: language === 'auto' ? null : language, clipIds: subs.clipIds });
  } catch (e) {
    Object.assign(subs, { running: false, error: String(e) });
  }
}

export const cancelSubtitles = () => invoke('subtitles_cancel');

export async function downloadModel(id: string) {
  listenSubtitles();
  subs.downloads[id] = 0;
  try {
    await invoke('model_download', { id });
  } catch (e) {
    delete subs.downloads[id];
    toast(String(e));
  }
}

export async function saveSrt(trackId: string) {
  const path = await save({ defaultPath: 'Untertitel.srt', filters: [{ name: 'SRT', extensions: ['srt'] }] });
  if (!path) return;
  try {
    await invoke('subtitles_srt', { trackId, path });
    toast(t('subs.srtSaved'));
  } catch (e) {
    toast(String(e));
  }
}

export const mb = (bytes: number | null | undefined) => `${Math.round((bytes ?? 0) / 1_000_000)} MB`;
export const fmt = (ticks: number) => {
  const s = ticks / TICKS_PER_SECOND;
  return `${Math.floor(s / 60)}:${(s % 60).toFixed(1).padStart(4, '0')}`;
};
