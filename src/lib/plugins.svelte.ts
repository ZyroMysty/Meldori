// Geladene Plugins und Hilfen zum Anwenden auf Clips.
import * as api from './api';
import { edit, toast } from './store.svelte';
import { i18n, t } from './i18n/index.svelte';

export const plugins = $state<api.PluginList>({ plugins: [], errors: [], safeMode: false });

export async function loadPlugins() {
  Object.assign(plugins, await api.pluginsList());
  if (plugins.safeMode) toast(t('plugins.safeMode'));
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
