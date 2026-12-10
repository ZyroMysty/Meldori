// App-Einstellungen (im Backend gespeichert) und Dialog-Zustand.
import { invoke } from '@tauri-apps/api/core';

export type PreviewQuality = 'full' | 'half' | 'quarter';
export interface AppSettings {
  previewQuality: PreviewQuality;
  autosaveSeconds: number;
  checkUpdates: boolean;
  proMode: boolean;
  proHintShown: boolean;
}

export const settings = $state<AppSettings & { open: boolean; tab: 'general' | 'about' }>({
  previewQuality: 'half',
  autosaveSeconds: 30,
  checkUpdates: true,
  proMode: false,
  proHintShown: false,
  open: false,
  tab: 'general',
});

export async function loadSettings() {
  Object.assign(settings, await invoke<AppSettings>('settings_get'));
}

export async function saveSettings(change: Partial<AppSettings>) {
  Object.assign(settings, change);
  const { previewQuality, autosaveSeconds, checkUpdates, proMode, proHintShown } = settings;
  await invoke('settings_set', { value: { previewQuality, autosaveSeconds, checkUpdates, proMode, proHintShown } });
}
