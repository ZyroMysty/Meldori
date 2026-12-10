<script lang="ts">
  import { projectSetFormat } from './api';
  import { editor } from './store.svelte';
  import { t } from './i18n/index.svelte';
  import { autoUi } from './automatik.svelte';

  const formats: [string, number, number][] = [
    ['16:9', 1920, 1080],
    ['9:16', 1080, 1920],
    ['1:1', 1080, 1080],
    ['4:5', 1080, 1350],
    ['4:3', 1440, 1080],
    ['21:9', 2560, 1080],
  ];
  const rates: [string, number, number][] = [
    ['24', 24, 1],
    ['25', 25, 1],
    ['29,97', 30000, 1001],
    ['30', 30, 1],
    ['50', 50, 1],
    ['60', 60, 1],
  ];
  const s = $derived(editor.view?.project.settings);
  const current = $derived(s ? (formats.find(([, w, h]) => w === s.width && h === s.height)?.[0] ?? `${s.width}×${s.height}`) : '');
  const rate = $derived(s ? (rates.find(([, n, d]) => n === s.frameRate.num && d === s.frameRate.den)?.[0] ?? '') : '');

  async function set(w: number, h: number, n: number, d: number) {
    const before = s ? s.width / s.height : 0;
    editor.view = await projectSetFormat(w, h, n, d);
    const p = editor.view.project;
    const hasVideo = p.timeline.tracks.some((tr) => tr.kind === 'video' && tr.clips.some((c) => !c.generator && p.media.find((m) => m.id === c.mediaId)?.info.video));
    if (hasVideo && Math.abs(before - w / h) > 0.01) autoUi.adapt = true;
  }
</script>

{#if s}
  <div class="fmt" title={t('format.title')}>
    <select value={current} onchange={(e) => { const f = formats.find(([n]) => n === (e.target as HTMLSelectElement).value); if (f) set(f[1], f[2], s.frameRate.num, s.frameRate.den); }}>
      {#if !formats.some(([n]) => n === current)}<option value={current}>{current}</option>{/if}
      {#each formats as [name, w, h]}<option value={name}>{name} · {w}×{h}</option>{/each}
    </select>
    <select value={rate} onchange={(e) => { const r = rates.find(([n]) => n === (e.target as HTMLSelectElement).value); if (r) set(s.width, s.height, r[1], r[2]); }}>
      {#each rates as [name]}<option value={name}>{name} fps</option>{/each}
    </select>
  </div>
{/if}

<style>
  .fmt { display: flex; gap: 4px; }
  select { background: #2d2650; color: var(--text); border: 1px solid var(--border); border-radius: 8px; padding: 4px 6px; font: inherit; font-size: 12px; }
</style>
