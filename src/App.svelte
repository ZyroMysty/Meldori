<script lang="ts">
  import { ffmpegInfo, type FfmpegInfo } from './lib/api';
  import { i18n, setLocale, t } from './lib/i18n/index.svelte';

  let info = $state<FfmpegInfo | null>(null);
  let error = $state<string | null>(null);

  const isGpl = $derived(
    info !== null && /GPL/i.test(info.license) && !/LGPL/i.test(info.license),
  );

  ffmpegInfo()
    .then((i) => (info = i))
    .catch((e) => (error = String(e)));
</script>

<main>
  <header>
    <div>
      <h1>Lumacut</h1>
      <p class="muted">{t('app.subtitle')}</p>
    </div>
    <button onclick={() => setLocale(i18n.locale === 'de' ? 'en' : 'de')}>{t('lang.switch')}</button>
  </header>

  <section class="card">
    {#if error}
      <p class="bad">{t('status.error')}</p>
      <pre>{error}</pre>
    {:else if !info}
      <p class="muted">{t('status.loading')}</p>
    {:else}
      <p class={isGpl ? 'bad' : 'ok'}>{isGpl ? t('status.gpl') : t('status.ok')}</p>
      <dl>
        <dt>{t('info.versions')}</dt>
        <dd>avutil {info.avutilVersion} · avcodec {info.avcodecVersion} · avformat {info.avformatVersion}</dd>
        <dt>{t('info.license')}</dt>
        <dd>{info.license}</dd>
        <dt>{t('info.encoders')}</dt>
        <dd class="tags">
          {#each info.encoders as enc}<span>{enc}</span>{:else}{t('info.none')}{/each}
        </dd>
      </dl>
    {/if}
  </section>
</main>

<style>
  main { max-width: 760px; margin: 0 auto; padding: 40px 24px; }
  header { display: flex; justify-content: space-between; align-items: center; margin-bottom: 24px; }
  h1 { margin: 0; font-size: 26px; font-weight: 600; }
  p { margin: 4px 0 0; }
  .muted { color: var(--muted); }
  .ok { color: var(--ok); }
  .bad { color: var(--bad); }
  .card { background: var(--panel); border: 1px solid var(--border); border-radius: 12px; padding: 20px 24px; }
  dl { display: grid; grid-template-columns: max-content 1fr; gap: 10px 20px; margin: 16px 0 0; }
  dt { color: var(--muted); }
  dd { margin: 0; }
  .tags { display: flex; flex-wrap: wrap; gap: 6px; }
  .tags span { background: #2a2540; color: #c4b5fd; border-radius: 6px; padding: 2px 8px; font-family: Consolas, monospace; font-size: 12px; }
  button { background: transparent; color: var(--text); border: 1px solid var(--border); border-radius: 8px; padding: 6px 12px; cursor: pointer; font: inherit; }
  button:hover { border-color: var(--accent); }
  pre { white-space: pre-wrap; color: var(--muted); }
</style>
