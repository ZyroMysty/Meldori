// Gemeinsamer Zustand: geöffnetes Projekt, Abspielposition, Meldungen.
import { ask, open, save } from '@tauri-apps/plugin-dialog';
import * as api from './api';
import { t } from './i18n/index.svelte';

export const editor = $state<{ view: api.ProjectView | null; toast: string | null }>({ view: null, toast: null });
export const playhead = $state({ position: 0, playing: false });

let toastTimer: ReturnType<typeof setTimeout> | undefined;
export function toast(msg: string) {
  editor.toast = msg;
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => (editor.toast = null), 3500);
}

async function run(p: Promise<api.ProjectView>): Promise<boolean> {
  try {
    editor.view = await p;
    return true;
  } catch (e) {
    toast(String(e));
    return false;
  }
}

export const refresh = () => run(api.projectGet());
export const edit = (e: api.Edit) => run(api.applyEdit(e));
export const undo = () => run(api.undo());
export const redo = () => run(api.redo());

export async function importPaths(paths: string[]): Promise<string[]> {
  if (paths.length === 0) return [];
  const r = await api.importMedia(paths);
  editor.view = r.view;
  if (r.failed.length) toast(`${t('media.failed')} ${r.failed.map((f) => f.path.split(/[\/]/).pop()).join(', ')}`);
  return r.imported;
}

/** Fragt bei ungespeicherten Änderungen nach. `true` = weitermachen. */
export async function confirmDiscard(): Promise<boolean> {
  if (!editor.view?.history.dirty) return true;
  return ask(t('file.discard'), { title: 'Meldori', kind: 'warning' });
}

const FILTER = [{ name: 'Meldori', extensions: ['meld'] }];

export async function newProject() {
  if (await confirmDiscard()) await run(api.projectNew());
}

export async function openProject() {
  if (!(await confirmDiscard())) return;
  const path = await open({ filters: FILTER });
  if (typeof path === 'string') await run(api.projectOpen(path));
}

export async function saveProject(as = false) {
  let path: string | null = null;
  if (as || !editor.view?.file) {
    path = await save({ filters: FILTER, defaultPath: 'Projekt.meld' });
    if (!path) return;
  }
  if (await run(api.projectSave(path))) toast(t('file.saved'));
}

export async function checkRecovery() {
  if (!(await api.recoveryAvailable())) return;
  if (await ask(t('file.recover'), { title: 'Meldori', kind: 'info' })) await run(api.recoveryRestore());
  else await api.recoveryDiscard();
}
