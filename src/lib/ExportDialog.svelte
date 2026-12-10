<script lang="ts">
  import Dialog from './Dialog.svelte';
  import { settings } from './settings.svelte';
  import { save } from '@tauri-apps/plugin-dialog';
  import { revealItemInDir } from '@tauri-apps/plugin-opener';
  import * as api from './api';
  import { editor, playhead, toast } from './store.svelte';
  import { exporting } from './export.svelte';
  import { t } from './i18n/index.svelte';

  type Preset = { id: string; container: api.Container; codec: api.VideoCodec; short: number; quality: api.Quality; aspect?: [number, number] };
  const presets: Preset[] = [
    { id: 'youtube', container: 'mp4', codec: 'h264', short: 1080, quality: 'high', aspect: [16, 9] },
    { id: 'youtube4k', container: 'mp4', codec: 'h264', short: 2160, quality: 'high', aspect: [16, 9] },
    { id: 'vertical', container: 'mp4', codec: 'h264', short: 1080, quality: 'medium', aspect: [9, 16] },
    { id: 'instagram', container: 'mp4', codec: 'h264', short: 1080, quality: 'medium', aspect: [4, 5] },
    { id: 'hq', container: 'mp4', codec: 'hevc', short: 2160, quality: 'high' },
    { id: 'small', container: 'mp4', codec: 'h264', short: 720, quality: 'low' },
    { id: 'webm', container: 'webm', codec: 'vp9', short: 1080, quality: 'medium' },
    { id: 'av1', container: 'mp4', codec: 'av1', short: 1080, quality: 'medium' },
    { id: 'mp3', container: 'mp3', codec: 'h264', short: 1080, quality: 'medium' },
    { id: 'wav', container: 'wav', codec: 'h264', short: 1080, quality: 'medium' },
  ];

  const project = $derived(editor.view?.project ?? null);
  const duration = $derived(project ? api.timelineDuration(project) / api.TICKS_PER_SECOND : 0);

  let presetId = $state('youtube');
  let normalize = $state(true);
  let target = $state(-14);
  let container = $state<api.Container>('mp4');
  let codec = $state<api.VideoCodec>('h264');
  let short = $state(1080);
  let quality = $state<api.Quality>('high');
  let hardware = $state(true);
  let wholeRange = $state(true);
  let from = $state(0);
  let to = $state(0);

  const preset = $derived(presets.find((p) => p.id === presetId)!);
  const hasVideo = $derived(container === 'mp4' || container === 'mov' || container === 'webm');
  const size = $derived(project ? api.sizeFor(project, short) : [0, 0]);
  const aspectMismatch = $derived.by(() => {
    if (!project || !preset.aspect || !hasVideo) return false;
    const [a, b] = preset.aspect;
    return Math.abs(project.settings.width / project.settings.height - a / b) > 0.01;
  });
  const codecsFor = (c: api.Container): api.VideoCodec[] => (c === 'webm' ? ['vp9', 'av1'] : c === 'mov' ? ['h264', 'hevc'] : ['h264', 'hevc', 'av1']);

  function applyPreset(id: string) {
    presetId = id;
    const p = presets.find((x) => x.id === id)!;
    [container, codec, short, quality] = [p.container, p.codec, p.short, p.quality];
  }
  $effect(() => {
    if (to === 0 && duration > 0) to = Math.round(duration * 100) / 100;
  });
  $effect(() => {
    if (!codecsFor(container).includes(codec)) codec = codecsFor(container)[0];
  });

  async function fixAspect() {
    if (!project || !preset.aspect) return;
    const [a, b] = preset.aspect;
    const w = a >= b ? Math.round((1080 * a) / b) : 1080;
    const h = a >= b ? 1080 : Math.round((1080 * b) / a);
    editor.view = await api.projectSetFormat(w, h, project.settings.frameRate.num, project.settings.frameRate.den);
  }

  const baseName = () => (editor.view?.file?.split(/[\\/]/).pop()?.replace(/\.meld$/i, '') ?? 'Meldori-Export');

  async function start() {
    if (!project) return;
    const path = await save({ defaultPath: `${baseName()}.${container}`, filters: [{ name: container.toUpperCase(), extensions: [container] }] });
    if (!path) return;
    const T = api.TICKS_PER_SECOND;
    const settings: api.ExportSettings = {
      path,
      container,
      videoCodec: codec,
      width: size[0],
      height: size[1],
      quality,
      hardware,
      range: wholeRange ? null : [Math.round(from * T), Math.round(to * T)],
      loudnessTarget: normalize ? target : null,
    };
    Object.assign(exporting, { running: true, progress: null, report: null, error: null });
    try {
      await api.exportStart(settings);
    } catch (e) {
      Object.assign(exporting, { running: false, error: String(e) });
    }
  }

  async function savePng() {
    const path = await save({ defaultPath: `${baseName()}.png`, filters: [{ name: 'PNG', extensions: ['png'] }] });
    if (!path) return;
    try {
      await api.exportFramePng(path, playhead.position, short);
      toast(t('export.pngSaved'));
    } catch (e) {
      toast(String(e));
    }
  }

  const pct = $derived(exporting.progress ? Math.floor((exporting.progress.done / Math.max(1, exporting.progress.total)) * 100) : 0);
  const mmss = (s: number) => `${Math.floor(s / 60)}:${String(Math.round(s % 60)).padStart(2, '0')}`;
</script>

<Dialog title={t('export.title')} onclose={() => (exporting.dialogOpen = false)} width={460}>

    {#if exporting.running}
      <div class="progress">
        <div class="bar"><div style="width:{pct}%"></div></div>
        <p>{pct} % · {t('export.remaining')} {mmss(exporting.progress?.etaSecs ?? 0)} · {exporting.progress?.encoder ?? '…'}</p>
        <button onclick={() => api.exportCancel()}>{t('export.cancel')}</button>
      </div>
    {:else}
      {#if exporting.report}
        <div class="done">
          <p>✓ {t('export.done')} ({Math.round(exporting.report.elapsedSecs)} s, {exporting.report.videoEncoder ?? exporting.report.audioEncoder})</p>
          <p class="path">{exporting.report.path}</p>
          <button onclick={() => revealItemInDir(exporting.report!.path)}>{t('export.reveal')}</button>
        </div>
      {/if}
      {#if exporting.error}<p class="err">{exporting.error}</p>{/if}

      <label class="field">
        <span>{t('export.preset')}</span>
        <select value={presetId} onchange={(e) => applyPreset((e.target as HTMLSelectElement).value)}>
          {#each presets as p}<option value={p.id}>{t(`export.p.${p.id}`)}</option>{/each}
        </select>
      </label>
      {#if aspectMismatch}
        <p class="warn">{t('export.aspectHint')} <button onclick={fixAspect}>{t('export.aspectFix')}</button></p>
      {/if}

      {#if !settings.proMode}
        <p class="muted">{container.toUpperCase()}{hasVideo ? ` · ${({ h264: 'H.264', hevc: 'H.265', av1: 'AV1', vp9: 'VP9' })[codec]} · ${size[0]} × ${size[1]}` : ''} · {api.formatTime(duration)}</p>
      {:else}
      <div class="grid">
        <label class="field"><span>{t('export.container')}</span>
          <select bind:value={container}>{#each ['mp4', 'mov', 'webm', 'mp3', 'wav'] as c}<option value={c}>{c.toUpperCase()}</option>{/each}</select>
        </label>
        {#if hasVideo}
          <label class="field"><span>{t('export.codec')}</span>
            <select bind:value={codec}>{#each codecsFor(container) as c}<option value={c}>{({ h264: 'H.264', hevc: 'H.265 (HEVC)', av1: 'AV1', vp9: 'VP9' })[c]}</option>{/each}</select>
          </label>
          <label class="field"><span>{t('export.resolution')}</span>
            <select bind:value={short}>{#each [480, 720, 1080, 1440, 2160] as r}<option value={r}>{r}p</option>{/each}</select>
          </label>
          <label class="field"><span>{t('export.quality')}</span>
            <select bind:value={quality}>{#each ['low', 'medium', 'high'] as q}<option value={q}>{t(`export.q.${q}`)}</option>{/each}</select>
          </label>
        {/if}
      </div>
      {#if hasVideo}
        <p class="muted">{size[0]} × {size[1]} · {project ? Math.round((project.settings.frameRate.num / project.settings.frameRate.den) * 100) / 100 : 0} fps</p>
        <label class="check"><input type="checkbox" bind:checked={hardware} /> {t('export.hardware')}</label>
      {/if}

      <div class="range">
        <label class="check"><input type="radio" bind:group={wholeRange} value={true} /> {t('export.whole')} ({api.formatTime(duration)})</label>
        <label class="check"><input type="radio" bind:group={wholeRange} value={false} /> {t('export.part')}</label>
        {#if !wholeRange}
          <input type="number" min="0" step="0.1" bind:value={from} /> – <input type="number" min="0" step="0.1" bind:value={to} /> s
        {/if}
      </div>
      {/if}

      <label class="check">
        <input type="checkbox" bind:checked={normalize} /> {t('export.normalize')}
        {#if settings.proMode && normalize}
          <select bind:value={target}>{#each [-14, -16, -23] as v}<option value={v}>{v} LUFS{v === -14 ? ' (YouTube/TikTok)' : v === -23 ? ' (TV)' : ''}</option>{/each}</select>
        {/if}
      </label>

      <footer>
        {#if hasVideo}<button onclick={savePng}>{t('export.png')}</button>{/if}
        <span class="spacer"></span>
        <button class="primary" disabled={duration <= 0} onclick={start}>{t('export.start')}</button>
      </footer>
    {/if}
</Dialog>

<style>
  .field { display: flex; flex-direction: column; gap: 4px; font-size: 12px; color: var(--muted); }
  select, .range input[type='number'] { background: #120f1f; color: var(--text); border: 1px solid var(--border); border-radius: 8px; padding: 5px 8px; font: inherit; font-size: 13px; }
  .range input[type='number'] { width: 70px; }
  .grid { display: grid; grid-template-columns: 1fr 1fr; gap: 10px; }
  .check { display: flex; align-items: center; gap: 6px; font-size: 13px; }
  .range { display: flex; flex-wrap: wrap; align-items: center; gap: 10px; font-size: 13px; }
  .muted { margin: 0; color: var(--muted); font-size: 12px; }
  .warn { margin: 0; color: var(--cream); font-size: 12px; display: flex; align-items: center; gap: 8px; }
  .warn button { font-size: 12px; padding: 2px 8px; }
  .err { color: var(--bad); margin: 0; font-size: 13px; }
  footer { display: flex; gap: 8px; margin-top: 4px; }
  .spacer { flex: 1; }
  .primary { background: var(--accent); color: var(--bg); border-color: var(--accent); font-weight: 600; padding: 7px 18px; }
  .progress { display: flex; flex-direction: column; gap: 8px; align-items: flex-start; }
  .bar { width: 100%; height: 10px; border-radius: 5px; background: #120f1f; overflow: hidden; }
  .bar div { height: 100%; background: var(--accent); transition: width 0.2s; }
  .progress p { margin: 0; font-size: 13px; color: var(--muted); }
  .done { display: flex; flex-direction: column; gap: 4px; align-items: flex-start; font-size: 13px; color: var(--ok); }
  .done p { margin: 0; }
  .path { color: var(--muted); font-size: 12px; word-break: break-all; }
</style>
