<script lang="ts">
  import { chooseDevFolder, label, manager, pickPack, plugins, setDevFolder, uninstall } from './plugins.svelte';
  import { t } from './i18n/index.svelte';
  import type { PluginInfo } from './api';

  const groups = $derived(
    (['dev', 'user', 'builtin'] as const)
      .map((origin) => ({ origin, list: plugins.plugins.filter((p) => p.origin === origin).sort((a, b) => label(a.name).localeCompare(label(b.name))) }))
      .filter((g) => g.list.length),
  );

  function trust(p: PluginInfo) {
    switch (p.trust.level) {
      case 'developer':
        return `✔ ${t('plugins.signedShort')}`;
      case 'unsigned':
        return `⚠ ${t('plugins.unsignedShort')}`;
      default:
        return '';
    }
  }
</script>

<div class="backdrop" role="presentation" onclick={(e) => e.target === e.currentTarget && (manager.open = false)}>
  <div class="dialog" role="dialog" aria-modal="true" aria-labelledby="pm-title">
    <header>
      <h2 id="pm-title">{t('plugins.manage')}</h2>
      <button onclick={pickPack}>{t('plugins.installFile')}</button>
      <button class="x" onclick={() => (manager.open = false)} aria-label={t('common.close')}>✕</button>
    </header>

    {#if plugins.safeMode}<p class="warn">{t('plugins.safeMode')}</p>{/if}

    <section class="dev">
      <div class="row">
        <strong>{t('plugins.devFolder')}</strong>
        <span class="spacer"></span>
        <button onclick={chooseDevFolder}>{plugins.devFolder ? t('plugins.devChange') : t('plugins.devChoose')}</button>
        {#if plugins.devFolder}<button onclick={() => setDevFolder(null)}>{t('plugins.devOff')}</button>{/if}
      </div>
      {#if plugins.devFolder}
        <code>{plugins.devFolder}</code>
        <p class="muted">{t('plugins.devActive')}</p>
      {:else}
        <p class="muted">{t('plugins.devHint')}</p>
      {/if}
    </section>

    <div class="list">
      {#each groups as g (g.origin)}
        <h3>{t(`plugins.origin.${g.origin}`)} <span class="muted">({g.list.length})</span></h3>
        <ul>
          {#each g.list as p (p.id)}
            <li>
              <div class="name">
                <span>{label(p.name)}</span>
                <span class="muted">{t(`plugins.kind.${p.kind}`)} · {p.version} · {p.author}</span>
              </div>
              <span class="trust" class:unsigned={p.trust.level === 'unsigned'}>{trust(p)}</span>
              {#if p.origin === 'user'}
                <button class="small" onclick={() => uninstall(p)} title={p.id}>{t('plugins.remove')}</button>
              {/if}
            </li>
          {/each}
        </ul>
      {/each}

      {#if plugins.errors.length}
        <h3 class="bad">{t('plugins.errors').replace('{n}', String(plugins.errors.length))}</h3>
        {#each plugins.errors as e}
          <p class="error"><strong>{e.id ?? e.dir.split(/[\\/]/).pop()}</strong>: {e.message}</p>
        {/each}
      {/if}
    </div>
  </div>
</div>

<style>
  .backdrop { position: fixed; inset: 0; background: rgba(8, 6, 16, 0.6); display: grid; place-items: center; z-index: 20; }
  .dialog { width: 560px; max-width: 95vw; max-height: 85vh; background: var(--panel); border: 1px solid var(--border); border-radius: 14px; padding: 18px 20px; display: flex; flex-direction: column; gap: 12px; }
  header { display: flex; align-items: center; gap: 8px; }
  h2 { margin: 0; font-size: 17px; flex: 1; }
  h3 { margin: 10px 0 4px; font-size: 13px; }
  .x { border: none; background: none; }
  .dev { background: #120f1f; border-radius: 10px; padding: 10px 12px; display: flex; flex-direction: column; gap: 6px; }
  .row { display: flex; align-items: center; gap: 8px; font-size: 13px; }
  .spacer { flex: 1; }
  code { font-size: 11px; color: var(--cream); word-break: break-all; }
  .muted { margin: 0; color: var(--muted); font-size: 12px; font-weight: normal; }
  .warn { margin: 0; color: var(--cream); font-size: 12px; }
  .list { overflow-y: auto; min-height: 0; }
  ul { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 4px; }
  li { display: flex; align-items: center; gap: 10px; padding: 6px 10px; border-radius: 8px; background: #2a2445; font-size: 13px; }
  .name { display: flex; flex-direction: column; min-width: 0; flex: 1; }
  .name span:first-child { white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .trust { font-size: 11px; color: var(--ok); white-space: nowrap; }
  .trust.unsigned { color: var(--cream); }
  .small { font-size: 12px; padding: 2px 8px; }
  .bad { color: var(--bad); }
  .error { color: var(--bad); font-size: 12px; margin: 2px 0; word-break: break-word; }
</style>
