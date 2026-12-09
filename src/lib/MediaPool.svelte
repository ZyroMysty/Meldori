<script lang="ts">
  import { open } from '@tauri-apps/plugin-dialog';
  import { getCurrentWebview } from '@tauri-apps/api/webview';
  import { formatTime, importMedia, mediaThumbnail, seconds, type MediaAsset } from './api';
  import { t } from './i18n/index.svelte';

  let { selectedId, onselect }: { selectedId: string | null; onselect: (a: MediaAsset) => void } = $props();

  const EXTENSIONS = ['mp4', 'mov', 'mkv', 'webm', 'avi', 'm4v', 'mp3', 'wav', 'aac', 'flac', 'ogg', 'm4a', 'png', 'jpg', 'jpeg', 'gif'];

  let assets = $state<MediaAsset[]>([]);
  let thumbs = $state<Record<string, string | null>>({});
  let failed = $state<{ path: string; error: string }[]>([]);
  let dragOver = $state(false);
  let busy = $state(false);

  async function importPaths(paths: string[]) {
    if (paths.length === 0) return;
    busy = true;
    try {
      const r = await importMedia(paths);
      assets = [...assets, ...r.imported];
      failed = r.failed;
      for (const a of r.imported) loadThumb(a);
      if (!selectedId && r.imported[0]) onselect(r.imported[0]);
    } finally {
      busy = false;
    }
  }

  async function loadThumb(a: MediaAsset) {
    if (!a.info.video) return (thumbs[a.id] = null);
    try {
      const buf = await mediaThumbnail(a.id);
      thumbs[a.id] = URL.createObjectURL(new Blob([buf], { type: 'image/jpeg' }));
    } catch {
      thumbs[a.id] = null;
    }
  }

  async function pickFiles() {
    const picked = await open({ multiple: true, filters: [{ name: t('media.filter'), extensions: EXTENSIONS }] });
    if (picked) await importPaths(Array.isArray(picked) ? picked : [picked]);
  }

  $effect(() => {
    const unlisten = getCurrentWebview().onDragDropEvent((e) => {
      if (e.payload.type === 'over' || e.payload.type === 'enter') dragOver = true;
      else if (e.payload.type === 'leave') dragOver = false;
      else if (e.payload.type === 'drop') {
        dragOver = false;
        importPaths(e.payload.paths);
      }
    });
    if (import.meta.env.DEV) (window as any).__meldoriTest = { importPaths };
    return () => void unlisten.then((f) => f());
  });

  function describe(a: MediaAsset) {
    const v = a.info.video;
    const dur = formatTime(seconds(a.info.duration));
    return v ? `${dur} · ${v.width}×${v.height}` : `${dur} · ${t('media.audio')}`;
  }
</script>

<aside class:drag={dragOver}>
  <div class="head">
    <h2>{t('media.title')}</h2>
    <button onclick={pickFiles} disabled={busy}>{busy ? t('media.importing') : t('media.import')}</button>
  </div>

  {#if assets.length === 0}
    <p class="empty">{t('media.empty')}</p>
  {/if}

  <ul>
    {#each assets as a (a.id)}
      <li>
        <button class="card" class:active={a.id === selectedId} onclick={() => onselect(a)} title={a.path}>
          <div class="thumb">
            {#if thumbs[a.id]}<img src={thumbs[a.id]} alt="" />{:else}<span>{a.info.video ? '' : '♪'}</span>{/if}
          </div>
          <div class="meta">
            <span class="name">{a.name}</span>
            <span class="sub">{describe(a)}</span>
          </div>
        </button>
      </li>
    {/each}
  </ul>

  {#if failed.length}
    <div class="failed">
      <strong>{t('media.failed')}</strong>
      {#each failed as f}<div title={f.error}>{f.path.split(/[\\/]/).pop()}</div>{/each}
    </div>
  {/if}
</aside>

<style>
  aside { display: flex; flex-direction: column; gap: 12px; padding: 16px; background: var(--panel); border-right: 1px solid var(--border); overflow-y: auto; transition: background 0.15s; }
  aside.drag { background: #2d2550; outline: 2px dashed var(--accent); outline-offset: -8px; }
  .head { display: flex; justify-content: space-between; align-items: center; }
  h2 { margin: 0; font-size: 15px; font-weight: 600; }
  .empty { color: var(--muted); font-size: 13px; line-height: 1.5; }
  ul { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 6px; }
  .card { display: flex; gap: 10px; align-items: center; width: 100%; padding: 6px; border-radius: 10px; border: 1px solid transparent; background: transparent; color: inherit; text-align: left; cursor: pointer; font: inherit; }
  .card:hover { background: #2a2445; }
  .card.active { border-color: var(--accent); background: #2a2445; }
  .thumb { width: 96px; height: 54px; flex: none; border-radius: 6px; background: #120f1f; display: grid; place-items: center; overflow: hidden; color: var(--cream); font-size: 22px; }
  .thumb img { width: 100%; height: 100%; object-fit: cover; }
  .meta { display: flex; flex-direction: column; min-width: 0; }
  .name { white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .sub { color: var(--muted); font-size: 12px; }
  .failed { color: var(--bad); font-size: 12px; }
</style>
