<script lang="ts">
  import logo from '../assets/logo.svg';
  import MediaPool from './lib/MediaPool.svelte';
  import Preview from './lib/Preview.svelte';
  import { ffmpegInfo, playerLoad, seconds, type MediaAsset } from './lib/api';
  import { i18n, setLocale, t } from './lib/i18n/index.svelte';

  let selectedId = $state<string | null>(null);
  let duration = $state(0);
  let ready = $state(false);
  let loadError = $state<string | null>(null);
  let gplWarning = $state(false);

  // Sicherheitsnetz: FFmpeg darf nie unter GPL gebaut sein (siehe PLAN.md).
  ffmpegInfo().then((i) => (gplWarning = /GPL/i.test(i.license) && !/LGPL/i.test(i.license)));

  async function select(a: MediaAsset) {
    selectedId = a.id;
    ready = false;
    loadError = null;
    try {
      const info = await playerLoad(a.id);
      duration = seconds(info.duration);
      ready = true;
    } catch (e) {
      loadError = String(e);
    }
  }
</script>

<div class="app">
  <header>
    <img src={logo} alt="" />
    <h1>Meldori</h1>
    {#if gplWarning}<span class="warn">{t('status.gpl')}</span>{/if}
    {#if loadError}<span class="warn">{loadError}</span>{/if}
    <span class="spacer"></span>
    <button class="ghost" onclick={() => setLocale(i18n.locale === 'de' ? 'en' : 'de')}>{t('lang.switch')}</button>
  </header>
  <main>
    <MediaPool {selectedId} onselect={select} />
    <Preview {duration} {ready} />
  </main>
</div>

<style>
  .app { display: grid; grid-template-rows: auto 1fr; height: 100%; }
  header { display: flex; align-items: center; gap: 10px; padding: 8px 16px; border-bottom: 1px solid var(--border); background: var(--panel); }
  header img { width: 26px; height: 26px; }
  h1 { margin: 0; font-size: 16px; font-weight: 600; }
  .spacer { flex: 1; }
  .warn { color: var(--bad); font-size: 13px; }
  main { display: grid; grid-template-columns: 300px 1fr; min-height: 0; }
</style>
