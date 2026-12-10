<script lang="ts">
  import { getVersion } from '@tauri-apps/api/app';
  import { openUrl, revealItemInDir } from '@tauri-apps/plugin-opener';
  import { invoke } from '@tauri-apps/api/core';
  import { saveSettings, settings, type PreviewQuality } from './settings.svelte';
  import { checkForUpdate, updater } from './updater.svelte';
  import { i18n, setLocale, t } from './i18n/index.svelte';
  import { ffmpegInfo } from './api';
  import Dialog from './Dialog.svelte';

  let version = $state('');
  getVersion().then((v) => (version = v));
  let ffmpeg = $state<{ version: string; license: string } | null>(null);
  ffmpegInfo().then((i) => (ffmpeg = { version: i.avcodecVersion, license: i.license }));

  let crashLog = $state<string | null>(null);
  invoke<string | null>('crash_log_path').then((p) => (crashLog = p));

  const qualities: PreviewQuality[] = ['full', 'half', 'quarter'];
  const autosaveSteps = [0, 15, 30, 60, 120, 300];
  const FFMPEG_SOURCE = 'https://github.com/BtbN/FFmpeg-Builds/releases/tag/autobuild-2026-12-08-12-40';
</script>

<Dialog title={t('settings.title')} onclose={() => (settings.open = false)} width={480}>
  <div class="tabs" role="tablist">
    <button role="tab" aria-selected={settings.tab === 'general'} class:active={settings.tab === 'general'} onclick={() => (settings.tab = 'general')}>{t('settings.general')}</button>
    <button role="tab" aria-selected={settings.tab === 'about'} class:active={settings.tab === 'about'} onclick={() => (settings.tab = 'about')}>{t('settings.about')}</button>
  </div>

  {#if settings.tab === 'general'}
    <label class="check pro">
      <input type="checkbox" checked={settings.proMode} onchange={(e) => saveSettings({ proMode: (e.target as HTMLInputElement).checked })} />
      <span><strong>{t('settings.proMode')}</strong><br /><span class="hint">{t('settings.proModeHint')}</span></span>
    </label>
    <label class="field">
      {t('settings.language')}
      <select value={i18n.locale} onchange={(e) => setLocale((e.target as HTMLSelectElement).value as 'de' | 'en')}>
        <option value="de">Deutsch</option>
        <option value="en">English</option>
      </select>
    </label>
    <label class="field">
      {t('settings.preview')}
      <select value={settings.previewQuality} onchange={(e) => saveSettings({ previewQuality: (e.target as HTMLSelectElement).value as PreviewQuality })}>
        {#each qualities as q}<option value={q}>{t(`settings.preview.${q}`)}</option>{/each}
      </select>
      <span class="hint">{t('settings.previewHint')}</span>
    </label>
    <label class="field">
      {t('settings.autosave')}
      <select value={settings.autosaveSeconds} onchange={(e) => saveSettings({ autosaveSeconds: Number((e.target as HTMLSelectElement).value) })}>
        {#each autosaveSteps as s}
          <option value={s}>{s === 0 ? t('settings.off') : s < 60 ? `${s} s` : `${s / 60} min`}</option>
        {/each}
      </select>
    </label>
    <label class="check">
      <input type="checkbox" checked={settings.checkUpdates} onchange={(e) => saveSettings({ checkUpdates: (e.target as HTMLInputElement).checked })} />
      {t('settings.checkUpdates')}
    </label>
    <div class="row">
      <button onclick={() => checkForUpdate(false)} disabled={updater.checking}>{updater.checking ? t('update.checking') : t('update.checkNow')}</button>
      {#if updater.error}<span class="err">{updater.error}</span>{/if}
    </div>
  {:else}
    <div class="about">
      <p><strong>Meldori</strong> {version}</p>
      <p class="hint">{t('settings.aboutText')}</p>
      <h3>{t('settings.thirdParty')}</h3>
      <p class="hint">
        FFmpeg {ffmpeg?.version ?? ''} ({ffmpeg?.license ?? 'LGPL'}) – {t('settings.ffmpegNote')}
      </p>
      <div class="row">
        <button onclick={() => openUrl(FFMPEG_SOURCE)}>{t('settings.ffmpegSource')}</button>
        <button onclick={() => openUrl('https://www.ffmpeg.org/legal.html')}>{t('settings.ffmpegLegal')}</button>
      </div>
      <p class="hint">{t('settings.otherLibs')}</p>
      {#if crashLog}
        <h3>{t('settings.crashLog')}</h3>
        <p class="hint">{t('settings.crashLogHint')}</p>
        <div class="row"><button onclick={() => revealItemInDir(crashLog!)}>{t('settings.crashLogShow')}</button></div>
      {/if}
    </div>
  {/if}
</Dialog>

<style>
  .tabs { display: flex; gap: 6px; }
  .tabs .active { border-color: var(--accent); color: var(--accent); }
  .field { display: flex; flex-direction: column; gap: 4px; font-size: 13px; }
  select { background: #120f1f; color: var(--text); border: 1px solid var(--border); border-radius: 8px; padding: 5px 8px; font: inherit; font-size: 13px; }
  .hint { color: var(--muted); font-size: 12px; margin: 0; }
  .check { display: flex; align-items: center; gap: 6px; font-size: 13px; }
  .row { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; }
  .err { color: var(--bad); font-size: 12px; word-break: break-word; }
  .about p { margin: 0 0 6px; }
  h3 { font-size: 13px; margin: 10px 0 4px; }
  .pro { align-items: flex-start; background: #120f1f; border-radius: 10px; padding: 10px 12px; }
  .pro input { margin-top: 3px; }
</style>
