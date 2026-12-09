// App-Updates (Tauri-Updater): suchen, herunterladen, installieren, neu starten.
import { check, type Update } from '@tauri-apps/plugin-updater';
import { relaunch } from '@tauri-apps/plugin-process';
import { ask } from '@tauri-apps/plugin-dialog';
import { editor, saveProject, toast } from './store.svelte';
import { t } from './i18n/index.svelte';

export const updater = $state<{
  available: { version: string; notes: string; date: string | null } | null;
  checking: boolean;
  dialogOpen: boolean;
  progress: { done: number; total: number | null } | null;
  error: string | null;
}>({ available: null, checking: false, dialogOpen: false, progress: null, error: null });

let pending: Update | null = null;

/** Nach Updates suchen. `quiet`: keine Meldung, wenn alles aktuell ist oder kein Netz da ist. */
export async function checkForUpdate(quiet = false) {
  updater.checking = true;
  updater.error = null;
  try {
    pending = await check();
    updater.available = pending ? { version: pending.version, notes: pending.body ?? '', date: pending.date ?? null } : null;
    if (pending) updater.dialogOpen = true;
    else if (!quiet) toast(t('update.none'));
  } catch (e) {
    if (!quiet) updater.error = String(e);
  } finally {
    updater.checking = false;
  }
}

export async function installUpdate() {
  if (!pending) return;
  // Ungespeicherte Arbeit zuerst sichern – der Installer beendet die App.
  if (editor.view?.history.dirty && (await ask(t('update.saveFirst'), { title: 'Meldori', kind: 'warning' }))) {
    await saveProject();
    if (editor.view?.history.dirty) return; // Speichern abgebrochen
  }
  updater.error = null;
  updater.progress = { done: 0, total: null };
  try {
    await pending.downloadAndInstall((ev) => {
      if (ev.event === 'Started') updater.progress = { done: 0, total: ev.data.contentLength ?? null };
      else if (ev.event === 'Progress' && updater.progress) updater.progress.done += ev.data.chunkLength;
    });
    await relaunch();
  } catch (e) {
    updater.error = String(e);
    updater.progress = null;
  }
}
