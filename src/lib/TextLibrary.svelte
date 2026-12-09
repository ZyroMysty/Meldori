<script lang="ts">
  import PluginBrowser from './PluginBrowser.svelte';
  import { addPluginGenerator, addTextPreset, presets, type TextPreset } from './text.svelte';
  import { t } from './i18n/index.svelte';
  import type { PluginInfo } from './api';

  let { ondrag }: { ondrag: (item: { preset?: TextPreset; plugin?: PluginInfo } | null) => void } = $props();
</script>

<div class="lib">
  <p class="hint">{t('text.hint')}</p>
  <ul>
    {#each presets as p (p.id)}
      <li
        draggable="true"
        ondragstart={(e) => {
          e.dataTransfer?.setData('text/plain', p.id);
          ondrag({ preset: p });
        }}
        ondragend={() => ondrag(null)}
        ondblclick={() => addTextPreset(p)}
      ><span class="icon">T</span>{p.label()}</li>
    {/each}
  </ul>
  <h3>{t('text.shapes')}</h3>
  <PluginBrowser kind="generator" ondrag={(p) => ondrag(p ? { plugin: p } : null)} onapply={(p) => addPluginGenerator(p.id)} />
</div>

<style>
  .lib { display: flex; flex-direction: column; gap: 8px; }
  .hint { margin: 0; color: var(--muted); font-size: 12px; }
  ul { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 6px; }
  li { display: flex; gap: 8px; align-items: center; padding: 8px 10px; border-radius: 8px; background: #2a2445; cursor: grab; font-size: 13px; user-select: none; border: 1px solid transparent; }
  li:hover { border-color: var(--accent); }
  .icon { font-weight: 700; color: var(--cream); width: 14px; }
  h3 { margin: 8px 0 0; font-size: 13px; font-weight: 600; }
  .lib :global(.browser .search), .lib :global(.browser .hint) { display: none; }
</style>
