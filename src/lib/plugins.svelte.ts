// Geladene Plugins und Hilfen zum Anwenden auf Clips.
import * as api from './api';
import { edit, toast } from './store.svelte';
import { i18n, t } from './i18n/index.svelte';

import { listen } from '@tauri-apps/api/event';
import { open } from '@tauri-apps/plugin-dialog';

export const plugins = $state<api.PluginList>({ plugins: [], errors: [], safeMode: false, devFolder: null });

/** Plugin-Verwaltung und laufende Installation (Dialoge). */
export const manager = $state({ open: false });
export const installing = $state<{ path: string | null; preview: api.InstallPreview | null; error: string | null; busy: boolean }>({
  path: null,
  preview: null,
  error: null,
  busy: false,
});

let shownDevErrors = new Set<string>();

async function refreshList() {
  Object.assign(plugins, await api.pluginsList());
  // Fehler im Entwickler-Ordner sofort zeigen (z. B. Tippfehler im Shader beim Speichern)
  const norm = (p: string) => p.replace(/\\/g, '/').toLowerCase();
  const dev = plugins.devFolder && norm(plugins.devFolder);
  const devErrors = dev ? plugins.errors.filter((e) => norm(e.dir).startsWith(dev)).map((e) => `${e.id ?? e.dir.split(/[\\/]/).pop()}: ${e.message}`) : [];
  const fresh = devErrors.filter((m) => !shownDevErrors.has(m));
  if (fresh.length) toast(fresh[0]);
  shownDevErrors = new Set(devErrors);
}

export async function loadPlugins() {
  await refreshList();
  if (plugins.safeMode) toast(t('plugins.safeMode'));
  listen('plugins-changed', () => refreshList());
  listen<string[]>('open-packs', (e) => e.payload[0] && requestInstall(e.payload[0]));
  // Beim Start per Doppelklick übergebenes Paket
  const pending = await api.pendingPacks();
  if (pending[0]) requestInstall(pending[0]);
}

export const isPack = (path: string) => /\.meldpack$/i.test(path);

/** Paket prüfen und den Installationsdialog öffnen. */
export async function requestInstall(path: string) {
  Object.assign(installing, { path, preview: null, error: null, busy: true });
  try {
    installing.preview = await api.pluginInspect(path);
  } catch (e) {
    installing.error = String(e);
  } finally {
    installing.busy = false;
  }
}

export async function pickPack() {
  const picked = await open({ multiple: false, filters: [{ name: t('plugins.packFilter'), extensions: ['meldpack'] }] });
  if (typeof picked === 'string') await requestInstall(picked);
}

export async function confirmInstall() {
  if (!installing.path) return;
  installing.busy = true;
  try {
    const info = await api.pluginInstall(installing.path);
    closeInstall();
    toast(t('plugins.installed').replace('{name}', label(info.manifest.name)));
  } catch (e) {
    installing.error = String(e);
    installing.busy = false;
  }
}

export function closeInstall() {
  Object.assign(installing, { path: null, preview: null, error: null, busy: false });
}

export async function uninstall(p: api.PluginInfo) {
  try {
    await api.pluginUninstall(p.id);
    toast(t('plugins.removed').replace('{name}', label(p.name)));
  } catch (e) {
    toast(String(e));
  }
}

export async function chooseDevFolder() {
  const picked = await open({ directory: true });
  if (typeof picked === 'string') await setDevFolder(picked);
}

export async function setDevFolder(path: string | null) {
  try {
    await api.devFolderSet(path);
  } catch (e) {
    toast(String(e));
  }
}

export const pluginById = (id: string) => plugins.plugins.find((p) => p.id === id);
export const label = (l: api.Localized | undefined) => (l ? (l[i18n.locale] ?? l.en ?? Object.values(l)[0] ?? '') : '');
export const pluginName = (id: string) => label(pluginById(id)?.name) || id;

export function addEffect(clipId: string, pluginId: string) {
  const p = pluginById(pluginId);
  if (!p) return;
  return edit({ type: 'addEffect', clipId, pluginId, pluginVersion: p.version, params: p.defaults });
}

/** Übergang von `clip`s Vorgänger; Dauer 1 s, höchstens so lang wie der kürzere Clip. */
export function setTransition(clip: api.Clip, pluginId: string, prevDuration: number, duration = api.TICKS_PER_SECOND) {
  const p = pluginById(pluginId);
  if (!p) return;
  const d = Math.min(duration, prevDuration, api.clipDuration(clip));
  return edit({ type: 'setTransition', clipId: clip.id, pluginId, pluginVersion: p.version, duration: Math.round(d), params: p.defaults });
}
