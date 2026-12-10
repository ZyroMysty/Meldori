<script lang="ts">
  import { isPack, requestInstall } from './plugins.svelte';
  import { open } from '@tauri-apps/plugin-dialog';
  import { getCurrentWebview } from '@tauri-apps/api/webview';
  import { formatTime, mediaRemove, mediaThumbnail, seconds, type MediaAsset } from './api';
  import { editor, importPaths, toast } from './store.svelte';
  import { startDrag, targetAt } from './dnd.svelte';
  import { openMenu, sep } from './menu.svelte';
  import { revealItemInDir } from '@tauri-apps/plugin-opener';
  import { t } from './i18n/index.svelte';

  let { onappend, oninsert }: { onappend: (id: string) => void; oninsert: (id: string) => void } = $props();

  const used = (id: string) => (editor.view?.project.timeline.tracks ?? []).some((tr) => tr.clips.some((c) => c.mediaId === id));

  async function removeMedia(a: MediaAsset) {
    try {
      editor.view = await mediaRemove(a.id);
    } catch (e) {
      toast(String(e));
    }
  }

  function itemMenu(e: MouseEvent, a: MediaAsset) {
    openMenu(e, [
      { label: t('menu.appendEnd'), icon: '⇥', disabled: a.missing, action: () => onappend(a.id) },
      { label: t('menu.insertPlayhead'), icon: '▾', disabled: a.missing, action: () => oninsert(a.id) },
      sep,
      { label: t('menu.reveal'), icon: '📁', disabled: a.missing, action: () => revealItemInDir(a.path) },
      { label: used(a.id) ? t('menu.removeMediaUsed') : t('menu.removeMedia'), icon: '🗑', danger: true, disabled: used(a.id), action: () => removeMedia(a) },
    ]);
  }

  const EXTENSIONS = ['mp4', 'mov', 'mkv', 'webm', 'avi', 'm4v', 'mp3', 'wav', 'aac', 'flac', 'ogg', 'm4a', 'png', 'jpg', 'jpeg', 'webp', 'bmp'];

  const assets = $derived((editor.view?.project.media ?? []).filter((m) => !m.generated));
  let thumbs = $state<Record<string, string | null>>({});
  let dragOver = $state(false);
  let busy = $state(false);

  // Vorschaubilder für neue Medien nachladen
  $effect(() => {
    for (const a of assets) if (!(thumbKey(a) in thumbs)) loadThumb(a);
  });

  /** IDs beginnen in jedem Projekt neu – Vorschaubilder deshalb nach ID und Pfad merken */
  const thumbKey = (a: MediaAsset) => `${a.id}|${a.path}`;

  async function loadThumb(a: MediaAsset) {
    thumbs[thumbKey(a)] = null;
    if (!a.info.video || a.missing) return;
    try {
      const buf = await mediaThumbnail(a.id);
      thumbs[thumbKey(a)] = URL.createObjectURL(new Blob([buf], { type: 'image/jpeg' }));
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
    const unlisten = getCurrentWebview().onDragDropEvent(async (e) => {
      if (e.payload.type === 'over' || e.payload.type === 'enter') dragOver = true;
      else if (e.payload.type === 'leave') dragOver = false;
      else if (e.payload.type === 'drop') {
        dragOver = false;
        // Plugin-Pakete installieren, alles andere als Medien importieren
        const packs = e.payload.paths.filter(isPack);
        if (packs[0]) requestInstall(packs[0]);
        const media = e.payload.paths.filter((p) => !isPack(p));
        if (!media.length) return;
        // Über der Timeline losgelassen: importieren und genau dort ablegen
        const dpr = window.devicePixelRatio || 1;
        const [cx, cy] = [e.payload.position.x / dpr, e.payload.position.y / dpr];
        const target = targetAt(cx, cy);
        busy = true;
        try {
          const ids = await importPaths(media);
          if (target?.dropMedia && ids.length) await target.dropMedia(ids, cx, cy);
        } finally {
          busy = false;
        }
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

<aside class:drag={dragOver} oncontextmenu={(e) => openMenu(e, [{ label: t('media.importMenu'), icon: '＋', action: pickFiles }])}>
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
          title={`${a.path}\n${t('media.hint')}`}
          onpointerdown={(e) => !a.missing && startDrag(e, { kind: 'media', id: a.id }, a.name, a.info.video ? '🎞' : '♪')}
          ondblclick={() => !a.missing && onappend(a.id)}
          oncontextmenu={(e) => itemMenu(e, a)}
        >
          <div class="thumb">
            {#if thumbs[thumbKey(a)]}<img src={thumbs[thumbKey(a)]} alt="" draggable="false" />{:else}<span>{a.info.video ? '' : '♪'}</span>{/if}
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
