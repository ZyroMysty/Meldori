// Plugin-Katalog (Meldori Hub): entdecken, installieren, aktualisieren.
import { listen } from '@tauri-apps/api/event';
import * as api from './api';
import { toast } from './store.svelte';
import { label } from './plugins.svelte';
import { t } from './i18n/index.svelte';

export const catalog = $state<api.CatalogView & { busy: string | null; loading: boolean }>({
  location: null,
  autoUpdate: false,
  generated: null,
  plugins: [],
  updates: [],
  error: null,
  busy: null,
  loading: false,
});

export async function loadCatalog() {
  Object.assign(catalog, await api.catalogGet());
}

export function listenCatalog() {
  loadCatalog();
  listen('catalog-changed', () => loadCatalog());
  // Nach Installieren/Entfernen ändern sich die verfügbaren Updates
  listen('plugins-changed', () => loadCatalog());
}

export const catalogEntry = (id: string) => catalog.plugins.find((p) => p.id === id);

export async function refreshCatalog() {
  catalog.loading = true;
  try {
    await api.catalogRefresh();
  } catch {
    // Fehler steht in catalog.error
  } finally {
    catalog.loading = false;
    await loadCatalog();
  }
}

export async function setCatalogLocation(location: string | null) {
  catalog.loading = true;
  try {
    await api.catalogSetLocation(location);
  } catch {
    // Fehler steht in catalog.error
  } finally {
    catalog.loading = false;
    await loadCatalog();
  }
}

export async function setAutoUpdate(enabled: boolean) {
  await api.catalogSetAutoUpdate(enabled);
  catalog.autoUpdate = enabled;
}

/** Installiert oder aktualisiert ein Plugin aus dem Katalog. */
export async function installFromCatalog(id: string) {
  catalog.busy = id;
  try {
    const info = await api.catalogInstall(id);
    toast(t('catalog.installed').replace('{name}', label(info.manifest.name)).replace('{v}', info.manifest.version));
  } catch (e) {
    toast(String(e));
  } finally {
    catalog.busy = null;
    await loadCatalog();
  }
}

/** Bilder aus dem Katalog als Blob-Adresse (einmal geladen, dann gemerkt). */
const assets = new Map<string, Promise<string | null>>();
export function catalogImage(url: string | null): Promise<string | null> {
  if (!url) return Promise.resolve(null);
  if (!assets.has(url)) {
    const type = url.toLowerCase().endsWith('.webp') ? 'image/webp' : url.toLowerCase().endsWith('.png') ? 'image/png' : 'image/jpeg';
    assets.set(url, api.catalogAsset(url).then((b) => URL.createObjectURL(new Blob([b], { type }))).catch(() => null));
  }
  return assets.get(url)!;
}
