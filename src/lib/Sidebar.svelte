<script lang="ts">
  import MediaPool from './MediaPool.svelte';
  import PluginBrowser from './PluginBrowser.svelte';
  import TextLibrary from './TextLibrary.svelte';
  import { t } from './i18n/index.svelte';
  import type { PluginInfo } from './api';

  let { onappend, oninsert, onapplyplugin }: { onappend: (id: string) => void; oninsert: (id: string) => void; onapplyplugin: (p: PluginInfo) => void } = $props();

  let tab = $state<'media' | 'text' | 'video-effect' | 'transition' | 'audio-effect'>('media');
</script>

<div class="side">
  <nav>
    <button class:active={tab === 'media'} onclick={() => (tab = 'media')}>{t('media.title')}</button>
    <button class:active={tab === 'text'} onclick={() => (tab = 'text')}>{t('text.tab')}</button>
    <button class:active={tab === 'video-effect'} onclick={() => (tab = 'video-effect')}>{t('plugins.effects')}</button>
    <button class:active={tab === 'transition'} onclick={() => (tab = 'transition')}>{t('plugins.transitions')}</button>
    <button class:active={tab === 'audio-effect'} onclick={() => (tab = 'audio-effect')}>{t('plugins.audio')}</button>
  </nav>
  {#if tab === 'media'}
    <MediaPool {onappend} {oninsert} />
  {:else if tab === 'text'}
    <div class="pad"><TextLibrary /></div>
  {:else}
    <div class="pad"><PluginBrowser kind={tab} onapply={onapplyplugin} /></div>
  {/if}
</div>

<style>
  .side { display: flex; flex-direction: column; min-height: 0; background: var(--panel); border-right: 1px solid var(--border); }
  nav { display: flex; gap: 4px; padding: 10px 10px 0; }
  nav button { flex: 1; padding: 5px 0; font-size: 12px; background: transparent; border-color: transparent; }
  nav button.active { background: #2d2650; border-color: var(--accent); }
  .side :global(aside) { border-right: none; flex: 1; }
  .pad { padding: 12px 16px; overflow-y: auto; overflow-x: hidden; }
</style>
