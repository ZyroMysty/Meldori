// Hintergrundarbeiten an Clips (z. B. umgedrehte Kopie für „Rückwärts“) mit Fortschritt.
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { refresh, toast } from './store.svelte';
import { t } from './i18n/index.svelte';

/** Fortschritt 0–1 je Clip-ID, solange gerechnet wird. */
export const clipJobs = $state<Record<string, number>>({});

let listening = false;
function ensureListening() {
  if (listening) return;
  listening = true;
  listen<{ clipId: string; done: number; total: number }>('reverse-progress', (e) => {
    clipJobs[e.payload.clipId] = e.payload.done / Math.max(1, e.payload.total);
  });
  listen<{ clipId: string; error: string | null }>('reverse-done', async (e) => {
    delete clipJobs[e.payload.clipId];
    await refresh();
    toast(e.payload.error ? `${t('reverse.failed')}: ${e.payload.error}` : t('reverse.done'));
  });
}

/** Rückwärts an/aus. Anschalten rechnet im Hintergrund, Ausschalten geht sofort. */
export async function toggleReverse(clipId: string, isReversed: boolean) {
  ensureListening();
  if (!isReversed) clipJobs[clipId] = 0;
  try {
    await invoke('clip_reverse', { clipId });
    if (isReversed) await refresh();
  } catch (e) {
    delete clipJobs[clipId];
    toast(String(e));
  }
}
