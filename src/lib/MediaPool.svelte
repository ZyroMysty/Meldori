<script lang="ts">
  import { isPack, requestInstall } from './plugins.svelte';
  import { open } from '@tauri-apps/plugin-dialog';
  import { getCurrentWebview } from '@tauri-apps/api/webview';
  import { formatTime, mediaThumbnail, seconds, type MediaAsset } from './api';
  import { editor, importPaths } from './store.svelte';
  import { t } from './i18n/index.svelte';

  let { ondragmedia, onappend }: { ondragmedia: (id: string | null) => void; onappend: (id: string) => void } = $props();

  const EXTENSIONS = ['mp4', 'mov', 'mkv', 'webm', 'avi', 'm4v', 'mp3', 'wav', 'aac', 'flac', 'ogg', 'm4a', 'png', 'jpg', 'jpeg', 'webp', 'bmp'];

  const assets = $derived(editor.view?.project.media ?? []);
  let thumbs = $state<Record<string, string | null>>({});
  let dragOver = $state(false);
  let busy = $state(false);

  // Vorschaubilder für neue Medien nachladen
  $effect(() => {
    for (const a of assets) if (!(a.id in thumbs)) loadThumb(a);
  });

  async function loadThumb(a: MediaAsset) {
    thumbs[a.id] = null;
    if (!a.info.video || a.missing) return;
    try {
      const buf = await mediaThumbnail(a.id);
      thumbs[a.id] = URL.createObjectURL(new Blob([buf], { type: 'image/jpeg' }));
    } catch {
      /* kein Vorschaubild */
    }
  }

  async function doImport(paths: string[]) {
    busy = true;
    try {
      await importPaths(paths);
    } finally {
      busy = false;
    }
  }

  async function pickFiles() {
    const picked = await open({ multiple: true, filters: [{ name: t('media.filter'), extensions: EXTENSIONS }] });
    if (picked) await doImport(Array.isArray(picked) ? picked : [picked]);
  }

  $effect(() => {
    const unlisten = getCurrentWebview().onDragDropEvent((e) => {
      if (e.payload.type === 'over' || e.payload.type === 'enter') dragOver = true;
      else if (e.payload.type === 'leave') dragOver = false;
      else if (e.payload.type === 'drop') {
        dragOver = false;
        // Plugin-Pakete installieren, alles andere als Medien importieren
        const packs = e.payload.paths.filter(isPack);
        if (packs[0]) requestInstall(packs[0]);
        const media = e.payload.paths.filter((p) => !isPack(p));
        if (media.length) doImport(media);
      }
    });
    return () => void unlisten.then((f) => f());
  });

  function describe(a: MediaAsset) {
    if (a.missing) return t('media.missing');
    const v = a.info.video;
    if (v?.still) return `${t('media.image')} · ${v.width}×${v.height}`;
    const dur = formatTime(seconds(a.info.duration));
    return v ? `${dur} · ${v.width}×${v.height}` : `${dur} · ${t('media.audio')}`;
  }
</script>

<aside class:drag={dragOver}>
  <div class="head">
    <span></span>
    <button onclick={pickFiles} disabled={busy}>{busy ? t('media.importing') : t('media.import')}</button>
  </div>

  {#if assets.length === 0}
    <p class="empty">{t('media.empty')}</p>
  {/if}

  <ul>
    {#each assets as a (a.id)}
      <li>
        <div
          class="card"
          class:missing={a.missing}
          role="button"
          tabindex="0"
          draggable={!a.missing}
          title={`${a.path}\n${t('media.hint')}`}
          ondragstart={(e) => {
            e.dataTransfer?.setData('text/plain', a.id);
            ondragmedia(a.id);
          }}
          ondragend={() => ondragmedia(null)}
          ondblclick={() => !a.missing && onappend(a.id)}
        >
          <div class="thumb">
            {#if thumbs[a.id]}<img src={thumbs[a.id]} alt="" draggable="false" />{:else}<span>{a.info.video ? '' : '♪'}</span>{/if}
          </div>
          <div class="meta">
            <span class="name">{a.name}</span>
            <span class="sub">{describe(a)}</span>
          </div>
        </div>
      </li>
    {/each}
  </ul>
</aside>

<style>
  aside { display: flex; flex-direction: column; gap: 12px; padding: 16px; background: var(--panel); border-right: 1px solid var(--border); overflow-y: auto; transition: background 0.15s; }
  aside.drag { background: #2d2550; outline: 2px dashed var(--accent); outline-offset: -8px; }
  .head { display: flex; justify-content: space-between; align-items: center; }
  .empty { color: var(--muted); font-size: 13px; line-height: 1.5; }
  ul { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 6px; }
  .card { display: flex; gap: 10px; align-items: center; padding: 6px; border-radius: 10px; border: 1px solid transparent; cursor: grab; user-select: none; }
  .card:hover { background: #2a2445; }
  .card.missing { opacity: 0.6; cursor: default; }
  .thumb { width: 96px; height: 54px; flex: none; border-radius: 6px; background: #120f1f; display: grid; place-items: center; overflow: hidden; color: var(--cream); font-size: 22px; }
  .thumb img { width: 100%; height: 100%; object-fit: cover; }
  .meta { display: flex; flex-direction: column; min-width: 0; }
  .name { white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .sub { color: var(--muted); font-size: 12px; }
  .missing .sub { color: var(--bad); }
</style>
