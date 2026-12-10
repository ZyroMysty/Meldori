<script lang="ts">
  import Dialog from './Dialog.svelte';
  import { open } from '@tauri-apps/plugin-dialog';
  import { chooseDevFolder, label, manager, pickPack, pluginById, plugins, setDevFolder, uninstall } from './plugins.svelte';
  import { catalog, catalogImage, installFromCatalog, refreshCatalog, setAutoUpdate, setCatalogLocation } from './catalog.svelte';
  import { t } from './i18n/index.svelte';
  import { settings } from './settings.svelte';
  import type { CatalogEntry, PluginInfo } from './api';
  import { downloadModel, mb, subs } from './subtitles.svelte';

  let tab = $state<'discover' | 'installed'>(catalog.location ? 'discover' : 'installed');
  let search = $state('');
  let kind = $state<'' | PluginInfo['kind']>('');
  let locationInput = $state(catalog.location ?? '');

  const groups = $derived(
    (['dev', 'user', 'builtin'] as const)
      .map((origin) => ({ origin, list: plugins.plugins.filter((p) => p.origin === origin).sort((a, b) => label(a.name).localeCompare(label(b.name))) }))
      .filter((g) => g.list.length),
  );

  const found = $derived(
    catalog.plugins
      .filter((e) => !kind || e.kind === kind)
      .filter((e) => {
        const q = search.trim().toLowerCase();
        if (!q) return true;
        return [label(e.name), e.author, e.id, ...e.tags, label(e.description ?? undefined)].some((s) => s.toLowerCase().includes(q));
      })
      .sort((a, b) => label(a.name).localeCompare(label(b.name))),
  );

  function trust(p: PluginInfo) {
    switch (p.trust.level) {
      case 'catalog':
        return `✔ ${t('catalog.reviewed')}`;
      case 'developer':
        return `✔ ${t('plugins.signedShort')}`;
      case 'unsigned':
        return `⚠ ${t('plugins.unsignedShort')}`;
      default:
        return '';
    }
  }

  /** Zustand eines Katalog-Eintrags gegenüber dem, was installiert ist. */
  function entryState(e: CatalogEntry): 'install' | 'update' | 'installed' | 'builtin' {
    const p = pluginById(e.id);
    if (!p) return 'install';
    if (catalog.updates.includes(e.id)) return 'update';
    return p.origin === 'builtin' ? 'builtin' : 'installed';
  }

  async function chooseCatalogFolder() {
    const picked = await open({ directory: true });
    if (typeof picked === 'string') {
      locationInput = picked;
      await setCatalogLocation(picked);
    }
  }
</script>

<Dialog title={t('plugins.manage')} labelId="pm-title" onclose={() => (manager.open = false)} width={620} height="85vh">
  {#snippet tools()}<button onclick={pickPack}>{t('plugins.installFile')}</button>{/snippet}

    <nav class="tabs">
      <button class:active={tab === 'discover'} onclick={() => (tab = 'discover')}>{t('catalog.discover')}</button>
      <button class:active={tab === 'installed'} onclick={() => (tab = 'installed')}>
        {t('catalog.installedTab')}{#if catalog.updates.length}<span class="badge">{catalog.updates.length}</span>{/if}
      </button>
    </nav>

    {#if plugins.safeMode}<p class="warn">{t('plugins.safeMode')}</p>{/if}

    {#if tab === 'discover'}
      {#if !catalog.location}
        <p class="muted">{t('catalog.none')}</p>
      {:else}
        <div class="filters">
          <input type="search" placeholder={t('plugins.search')} bind:value={search} />
          <select bind:value={kind} aria-label={t('catalog.kind')}>
            <option value="">{t('catalog.allKinds')}</option>
            {#each ['video-effect', 'transition', 'generator', 'audio-effect', 'model'] as k}
              <option value={k}>{t(`plugins.kind.${k}`)}</option>
            {/each}
          </select>
          <button onclick={refreshCatalog} disabled={catalog.loading} title={t('catalog.refresh')} aria-label={t('catalog.refresh')}>↻</button>
        </div>
        {#if catalog.error}<p class="error">{catalog.error}</p>{/if}
        <div class="list">
          {#if !found.length && !catalog.loading}<p class="muted">{t('catalog.empty')}</p>{/if}
          <ul class="cards">
            {#each found as e (e.id)}
              {@const st = entryState(e)}
              <li class="card">
                <div class="thumb">
                  {#await catalogImage(e.icon) then src}
                    {#if src}<img {src} alt="" />{:else}<span>{e.kind === 'audio-effect' ? '♪' : e.kind === 'transition' ? '⇄' : e.kind === 'model' ? '💬' : '✦'}</span>{/if}
                  {/await}
                  {#if e.preview}
                    {#await catalogImage(e.preview) then src}{#if src}<img class="preview" {src} alt="" />{/if}{/await}
                  {/if}
                </div>
                <div class="name">
                  <strong>{label(e.name)}</strong>
                  <span class="muted">{t(`plugins.kind.${e.kind}`)} · {e.latest} · {e.author}{e.verifiedAuthor ? ' ✔' : ''}{e.downloadSize ? ` · ${t('plugins.download')} ${mb(e.downloadSize)}` : ''}</span>
                  {#if e.description}<span class="desc">{label(e.description)}</span>{/if}
                </div>
                {#if st === 'install' || st === 'update'}
                  <button class="primary" disabled={catalog.busy !== null} onclick={() => installFromCatalog(e.id)}>
                    {catalog.busy === e.id ? t('plugins.installing') : st === 'update' ? t('catalog.update') : t('plugins.install')}
                  </button>
                {:else}
                  <span class="ok">✔ {st === 'builtin' ? t('plugins.origin.builtin') : t('catalog.isInstalled')}</span>
                {/if}
              </li>
            {/each}
          </ul>
        </div>
      {/if}

      <section class="box">
        <div class="row">
          <strong>{t('catalog.location')}</strong>
          <span class="spacer"></span>
          <button onclick={chooseCatalogFolder}>{t('catalog.folder')}</button>
        </div>
        <div class="row">
          <input class="loc" placeholder="https://… / C:\…" bind:value={locationInput} onchange={() => setCatalogLocation(locationInput.trim() || null)} />
        </div>
        <label class="check">
          <input type="checkbox" checked={catalog.autoUpdate} onchange={(e) => setAutoUpdate((e.target as HTMLInputElement).checked)} />
          {t('catalog.autoUpdate')}
        </label>
        {#if catalog.generated}<p class="muted">{t('catalog.generated').replace('{d}', catalog.generated)}</p>{/if}
      </section>
    {:else}
      {#if settings.proMode || plugins.devFolder}
      <section class="box">
        <div class="row">
          <strong>{t('plugins.devFolder')}</strong>
          <span class="spacer"></span>
          <button onclick={chooseDevFolder}>{plugins.devFolder ? t('plugins.devChange') : t('plugins.devChoose')}</button>
          {#if plugins.devFolder}<button onclick={() => setDevFolder(null)}>{t('plugins.devOff')}</button>{/if}
        </div>
        {#if plugins.devFolder}
          <code>{plugins.devFolder}</code>
          <p class="muted">{t('plugins.devActive')}</p>
        {:else}
          <p class="muted">{t('plugins.devHint')}</p>
        {/if}
      </section>
      {/if}

      <div class="list">
        {#each groups as g (g.origin)}
          <h3>{t(`plugins.origin.${g.origin}`)} <span class="muted">({g.list.length})</span></h3>
          <ul>
            {#each g.list as p (p.id)}
              <li>
                <div class="name">
                  <span>{label(p.name)}</span>
                  <span class="muted">{t(`plugins.kind.${p.kind}`)} · {p.version} · {p.author}</span>
                </div>
                {#if p.kind === 'model' && !p.modelReady}
                  {#if p.id in subs.downloads}
                    <span class="muted">{t('subs.downloading')} {Math.round(subs.downloads[p.id] * 100)} %</span>
                  {:else}
                    <button class="small" onclick={() => downloadModel(p.id)}>{t('subs.download')} ({mb(p.modelSize)})</button>
                  {/if}
                {/if}
                <span class="trust" class:unsigned={p.trust.level === 'unsigned'}>{trust(p)}</span>
                {#if catalog.updates.includes(p.id)}
                  <button class="small primary" disabled={catalog.busy !== null} onclick={() => installFromCatalog(p.id)}>{t('catalog.update')}</button>
                {/if}
                {#if p.origin === 'user'}
                  <button class="small" onclick={() => uninstall(p)} title={p.id}>{t('plugins.remove')}</button>
                {/if}
              </li>
            {/each}
          </ul>
        {/each}

        {#if plugins.errors.length}
          <h3 class="bad">{t('plugins.errors').replace('{n}', String(plugins.errors.length))}</h3>
          {#each plugins.errors as e}
            <p class="error"><strong>{e.id ?? e.dir.split(/[\\/]/).pop()}</strong>: {e.message}</p>
          {/each}
        {/if}
      </div>
    {/if}
</Dialog>

<style>
  h3 { margin: 10px 0 4px; font-size: 13px; }
  .tabs { display: flex; gap: 6px; }
  .tabs button { border-radius: 8px; }
  .tabs .active { border-color: var(--accent); color: var(--accent); }
  .badge { margin-left: 6px; background: var(--pink, #ff8ea8); color: var(--bg); border-radius: 8px; padding: 0 6px; font-size: 11px; font-weight: 700; }
  .filters { display: flex; gap: 6px; }
  .filters input { flex: 1; }
  input[type='search'], select, .loc { background: #120f1f; color: var(--text); border: 1px solid var(--border); border-radius: 8px; padding: 5px 8px; font: inherit; font-size: 13px; }
  .loc { width: 100%; }
  .box { background: #120f1f; border-radius: 10px; padding: 10px 12px; display: flex; flex-direction: column; gap: 6px; }
  .row { display: flex; align-items: center; gap: 8px; font-size: 13px; }
  .check { display: flex; align-items: center; gap: 6px; font-size: 12px; color: var(--muted); }
  .spacer { flex: 1; }
  code { font-size: 11px; color: var(--cream); word-break: break-all; }
  .muted { margin: 0; color: var(--muted); font-size: 12px; font-weight: normal; }
  .warn { margin: 0; color: var(--cream); font-size: 12px; }
  .list { overflow-y: auto; min-height: 0; flex: 1; }
  ul { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 4px; }
  li { display: flex; align-items: center; gap: 10px; padding: 6px 10px; border-radius: 8px; background: #2a2445; font-size: 13px; }
  .card { padding: 8px 10px; }
  .thumb { position: relative; width: 44px; height: 44px; flex: none; border-radius: 8px; background: #19152a; display: grid; place-items: center; font-size: 20px; color: var(--cream); }
  .thumb img { width: 100%; height: 100%; object-fit: cover; border-radius: 8px; }
  .thumb .preview { display: none; position: absolute; left: 50px; top: -20px; width: 240px; height: auto; z-index: 2; border: 1px solid var(--border); }
  .card:hover .preview { display: block; }
  .name { display: flex; flex-direction: column; min-width: 0; flex: 1; }
  .name span:first-child, .name strong { white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .desc { font-size: 12px; color: var(--text); opacity: 0.8; }
  .trust, .ok { font-size: 11px; color: var(--ok); white-space: nowrap; }
  .trust.unsigned { color: var(--cream); }
  .small { font-size: 12px; padding: 2px 8px; }
  .primary { background: var(--accent); color: var(--bg); border-color: var(--accent); font-weight: 600; }
  .bad { color: var(--bad); }
  .error { color: var(--bad); font-size: 12px; margin: 2px 0; word-break: break-word; }
</style>
