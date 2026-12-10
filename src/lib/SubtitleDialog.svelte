<script lang="ts">
  import Dialog from './Dialog.svelte';
  import { cancelSubtitles, downloadModel, mb, models, startSubtitles, subs } from './subtitles.svelte';
  import { label, manager } from './plugins.svelte';
  import { t } from './i18n/index.svelte';

  const list = $derived(models());
  let modelId = $state('');
  let language = $state('auto');
  // Bevorzugt ein geladenes „Genau“-Modell, sonst das erste geladene
  $effect(() => {
    if (!list.some((m) => m.id === modelId)) {
      const ready = list.filter((m) => m.modelReady);
      modelId = (ready.find((m) => m.id.endsWith('genau') && !m.id.endsWith('sehr-genau')) ?? ready[0] ?? list[0])?.id ?? '';
    }
  });
  const chosen = $derived(list.find((m) => m.id === modelId));
  const languages = ['auto', 'de', 'en', 'fr', 'es', 'it', 'nl', 'pl', 'tr', 'pt', 'ru', 'uk', 'ar'];

  function findInCatalog() {
    subs.dialog = false;
    manager.open = true;
  }
</script>

<Dialog title={t('subs.title')} onclose={() => !subs.running && (subs.dialog = false)} width={460} closable={!subs.running}>
  <p class="hint">{subs.clipIds.length ? t('subs.scopeClips').replace('{n}', String(subs.clipIds.length)) : t('subs.scopeAll')} {t('subs.local')}</p>

  {#if !list.length}
    <p class="warn">{t('subs.noModel')}</p>
    <div class="row"><button class="primary" onclick={findInCatalog}>{t('subs.findModel')}</button></div>
  {:else}
    <label class="field">{t('subs.model')}
      <select bind:value={modelId} disabled={subs.running}>
        {#each list as m}
          <option value={m.id}>{label(m.name)} · {mb(m.modelSize)}{m.modelReady ? '' : ` · ${t('subs.notLoaded')}`}</option>
        {/each}
      </select>
    </label>
    {#if chosen && !chosen.modelReady}
      {#if chosen.id in subs.downloads}
        <div class="bar"><div style:width="{subs.downloads[chosen.id] * 100}%"></div></div>
        <p class="hint">{t('subs.downloading')} {Math.round(subs.downloads[chosen.id] * 100)} % · {mb(chosen.modelSize)}</p>
      {:else}
        <p class="hint">{t('subs.needDownload').replace('{size}', mb(chosen.modelSize))}</p>
        <div class="row"><button onclick={() => downloadModel(chosen.id)}>{t('subs.download')}</button></div>
      {/if}
    {/if}
    <label class="field">{t('subs.language')}
      <select bind:value={language} disabled={subs.running}>
        {#each languages as l}<option value={l}>{t(`lang.${l}`)}</option>{/each}
      </select>
    </label>
    {#if subs.running}
      <div class="bar"><div style:width="{subs.progress * 100}%"></div></div>
      <p class="hint">{t('subs.working')} {Math.round(subs.progress * 100)} %</p>
    {/if}
    {#if subs.error}<p class="err">{subs.error}</p>{/if}
  {/if}

  {#snippet actions()}
    {#if subs.running}
      <button onclick={cancelSubtitles}>{t('common.cancel')}</button>
    {:else}
      <button onclick={() => (subs.dialog = false)}>{t('common.close')}</button>
      {#if list.length}<button class="primary" disabled={!chosen?.modelReady} onclick={() => startSubtitles(modelId, language)}>{t('subs.start')}</button>{/if}
    {/if}
  {/snippet}
</Dialog>

<style>
  .hint { margin: 0; color: var(--muted); font-size: 12px; }
  .warn { margin: 0; color: var(--cream); font-size: 13px; }
  .err { margin: 0; color: var(--bad); font-size: 13px; word-break: break-word; }
  .field { display: flex; flex-direction: column; gap: 4px; font-size: 13px; }
  select { background: #120f1f; color: var(--text); border: 1px solid var(--border); border-radius: 8px; padding: 5px 8px; font: inherit; font-size: 13px; }
  .row { display: flex; gap: 8px; }
  .bar { height: 8px; border-radius: 4px; background: #120f1f; overflow: hidden; }
  .bar div { height: 100%; background: var(--accent); transition: width 0.2s; }
  .primary { background: var(--accent); color: var(--bg); border-color: var(--accent); font-weight: 600; padding: 7px 18px; }
</style>
