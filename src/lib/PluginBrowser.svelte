<script lang="ts">
  import { label, manager, plugins } from './plugins.svelte';
  import { openMenu, sep } from './menu.svelte';
  import { t } from './i18n/index.svelte';
  import type { PluginInfo } from './api';

  import { startDrag } from './dnd.svelte';

  let { kind, onapply }: { kind: PluginInfo['kind']; onapply: (p: PluginInfo) => void } = $props();
  const icon = (k: PluginInfo['kind']) => (k === 'transition' ? '⇄' : k === 'audio-effect' ? '♪' : k === 'generator' ? '◆' : '✦');

  let search = $state('');
  const list = $derived(
    plugins.plugins
      .filter((p) => p.kind === kind)
      .filter((p) => !search || label(p.name).toLowerCase().includes(search.toLowerCase()))
      .sort((a, b) => label(a.name).localeCompare(label(b.name))),
  );
  const errors = $derived(plugins.errors);
</script>

<div class="browser">
  <input class="search" type="search" placeholder={t('plugins.search')} bind:value={search} />
  <p class="hint">{kind === 'transition' ? t('plugins.hintTransition') : kind === 'audio-effect' ? t('plugins.hintAudio') : t('plugins.hintEffect')}</p>
  <ul>
    {#each list as p (p.id)}
      <li
        onpointerdown={(e) => startDrag(e, { kind: 'plugin', plugin: p }, label(p.name), icon(p.kind))}
        ondblclick={() => onapply(p)}
        oncontextmenu={(e) =>
          openMenu(e, [
            { label: p.kind === 'generator' ? t('menu.addToTimeline') : t('menu.applyToSelection'), icon: icon(p.kind), action: () => onapply(p) },
            sep,
            { label: `${p.id} · ${p.version}`, disabled: true, action: () => {} },
            { label: t('plugins.manage'), action: () => (manager.open = true) },
          ])}
        title={`${p.id} ${p.version}`}
      >
        <span class="icon">{icon(p.kind)}</span>
        <span>{label(p.name)}</span>
        {#if p.origin !== 'builtin'}<span class="tag">{p.origin === 'dev' ? 'dev' : t('plugins.user')}</span>{/if}
      </li>
    {/each}
  </ul>
  {#if errors.length}
    <details class="errors">
      <summary>{t('plugins.errors').replace('{n}', String(errors.length))}</summary>
      {#each errors as e}<p><strong>{e.id ?? e.dir.split(/[\\/]/).pop()}</strong>: {e.message}</p>{/each}
    </details>
  {/if}
</div>

<style>
  .browser { display: flex; flex-direction: column; gap: 8px; min-height: 0; }
  .search { background: #120f1f; color: var(--text); border: 1px solid var(--border); border-radius: 8px; padding: 6px 10px; font: inherit; }
  .hint { margin: 0; color: var(--muted); font-size: 12px; }
  ul { list-style: none; margin: 0; padding: 0; display: grid; grid-template-columns: minmax(0, 1fr) minmax(0, 1fr); gap: 6px; }
  li { display: flex; align-items: center; gap: 6px; padding: 8px; min-width: 0; overflow: hidden; border-radius: 8px; background: #2a2445; cursor: grab; font-size: 13px; user-select: none; border: 1px solid transparent; }
  li:hover { border-color: var(--accent); }
  .icon { color: var(--cream); flex: none; }
  li span:nth-child(2) { white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .tag { margin-left: auto; font-size: 10px; color: var(--muted); }
  .errors { color: var(--bad); font-size: 12px; }
  .errors p { margin: 4px 0; word-break: break-word; }
</style>
