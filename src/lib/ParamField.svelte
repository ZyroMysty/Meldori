<script lang="ts">
  // Ein Regler, erzeugt aus der Parameterbeschreibung eines Plugins.
  import type { ParamSpec } from './api';
  import { label } from './plugins.svelte';
  import { settings } from './settings.svelte';
  import { t } from './i18n/index.svelte';

  let {
    spec,
    values,
    keyframeHere = false,
    animated = false,
    keyframes = true,
    onchange,
    onkeyframe,
  }: {
    spec: ParamSpec;
    values: number[];
    keyframeHere?: boolean;
    animated?: boolean;
    keyframes?: boolean;
    onchange: (component: number, value: number, live: boolean, group: number) => void;
    onkeyframe?: () => void;
  } = $props();

  let group = 0;
  const hex = (v: number[]) => '#' + v.slice(0, 3).map((c) => Math.round(Math.min(1, Math.max(0, c)) * 255).toString(16).padStart(2, '0')).join('');
  const fromHex = (h: string) => [1, 3, 5].map((i) => parseInt(h.slice(i, i + 2), 16) / 255);
  const round = (v: number) => Math.round(v * 100) / 100;
  const canKey = $derived(settings.proMode && keyframes && spec.animatable !== false && spec.type !== 'bool' && spec.type !== 'enum');
</script>

<div class="field">
  <div class="label">
    {#if canKey}
      <button class="kf" class:on={keyframeHere} class:animated onclick={onkeyframe} title="Keyframe" aria-label="Keyframe" aria-pressed={keyframeHere}>◆</button>
    {:else}<span class="kf-space"></span>{/if}
    <span class="name">{label(spec.label)}</span>
    {#if !settings.proMode && animated}<span class="anim" title={t('inspector.animatedHint')}>{t('inspector.animated')}</span>{/if}
    {#if (spec.type === 'float' || spec.type === 'int' || spec.type === 'angle') && settings.proMode}
      <input type="number" value={round(values[0] ?? 0)} step={spec.type === 'int' ? 1 : spec.type === 'angle' ? 1 : (spec.step ?? 0.01)}
        onchange={(e) => onchange(0, Number((e.target as HTMLInputElement).value), false, group)} />
    {:else if spec.type === 'bool'}
      <input type="checkbox" checked={(values[0] ?? 0) >= 0.5} onchange={(e) => onchange(0, (e.target as HTMLInputElement).checked ? 1 : 0, false, group)} />
    {:else if spec.type === 'color'}
      <input type="color" value={hex(values)} oninput={(e) => fromHex((e.target as HTMLInputElement).value).forEach((v, i) => onchange(i, v, true, group))} onpointerdown={() => group++} />
    {/if}
  </div>
  {#if spec.type === 'float' || spec.type === 'int'}
    <input type="range" min={spec.min} max={spec.max} step={spec.type === 'int' ? 1 : (spec.step ?? (spec.max - spec.min) / 200)} value={values[0] ?? 0}
      onpointerdown={() => group++} oninput={(e) => onchange(0, Number((e.target as HTMLInputElement).value), true, group)} />
  {:else if spec.type === 'angle'}
    <input type="range" min={-180} max={180} step={1} value={values[0] ?? 0}
      onpointerdown={() => group++} oninput={(e) => onchange(0, Number((e.target as HTMLInputElement).value), true, group)} />
  {:else if spec.type === 'enum'}
    <select value={Math.round(values[0] ?? 0)} onchange={(e) => onchange(0, Number((e.target as HTMLSelectElement).value), false, group)}>
      {#each spec.options as o, i}<option value={i}>{label(o.label)}</option>{/each}
    </select>
  {:else if spec.type === 'point'}
    <div class="point">
      {#each ['X', 'Y'] as axis, i}
        <label>{axis} <input type="number" step="1" value={Math.round((values[i] ?? 0) * 100)}
          onchange={(e) => onchange(i, Number((e.target as HTMLInputElement).value) / 100, false, group)} /> %</label>
      {/each}
    </div>
  {/if}
</div>

<style>
  .field { display: flex; flex-direction: column; gap: 3px; }
  .label { display: flex; align-items: center; gap: 6px; font-size: 12px; }
  .name { flex: 1; }
  .label input[type='number'], .point input { width: 60px; background: #120f1f; color: var(--text); border: 1px solid var(--border); border-radius: 6px; padding: 1px 5px; font: 12px Consolas, monospace; }
  input[type='color'] { width: 40px; height: 22px; padding: 0; border: 1px solid var(--border); background: none; }
  input[type='range'] { accent-color: var(--accent); width: 100%; }
  select { background: #120f1f; color: var(--text); border: 1px solid var(--border); border-radius: 6px; padding: 3px; font: inherit; font-size: 12px; }
  .point { display: flex; gap: 10px; font-size: 12px; color: var(--muted); }
  .kf { padding: 0 4px; border: none; background: none; color: #4a4466; font-size: 11px; line-height: 1; }
  .kf.animated { color: #9a8fc4; }
  .kf.on { color: var(--cream); }
  .kf-space { width: 19px; }
  .anim { font-size: 10px; color: var(--cream); border: 1px solid var(--cream); border-radius: 4px; padding: 0 4px; margin-left: auto; }
</style>
