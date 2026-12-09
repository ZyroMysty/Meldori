<script lang="ts">
  import { closeInstall, confirmInstall, installing, label } from './plugins.svelte';
  import { t } from './i18n/index.svelte';

  const p = $derived(installing.preview);
  const file = $derived(installing.path?.split(/[\\/]/).pop() ?? '');
  const kindLabel = (k: string) => t(`plugins.kind.${k}`);
</script>

<div class="backdrop" role="presentation" onclick={(e) => e.target === e.currentTarget && !installing.busy && closeInstall()}>
  <div class="dialog" role="dialog" aria-modal="true" aria-labelledby="install-title">
    <header>
      <h2 id="install-title">{t('plugins.installTitle')}</h2>
      <button class="x" onclick={closeInstall} disabled={installing.busy} aria-label={t('common.close')}>✕</button>
    </header>

    {#if installing.busy && !p}
      <p class="muted">{t('plugins.checking')} {file}</p>
    {:else if !p}
      <p class="err">{installing.error}</p>
      <p class="muted">{file}</p>
    {:else}
      <div class="info">
        <strong>{label(p.manifest.name)}</strong>
        <span class="muted">{kindLabel(p.manifest.kind)} · {t('plugins.version')} {p.manifest.version} · {p.manifest.author.name}</span>
        <code>{p.manifest.id}</code>
      </div>

      {#if p.trust.level === 'catalog'}
        <p class="trust signed">✔ {t('catalog.trustCatalog')} <code>{p.trust.fingerprint}</code></p>
      {:else if p.trust.level === 'developer'}
        <p class="trust signed">✔ {t('plugins.trustDeveloper')} <code>{p.trust.fingerprint}</code></p>
        <p class="note">{t('plugins.notReviewed')}</p>
      {:else}
        <p class="trust unsigned">⚠ {t('plugins.trustUnsigned')}</p>
        <p class="note">{t('plugins.notReviewed')}</p>
      {/if}
      <p class="note">{t('plugins.sandbox')}</p>

      {#if p.installed}
        <p class="note">
          {p.installedOrigin === 'builtin'
            ? t('plugins.replacesBuiltin').replace('{v}', p.installed)
            : t('plugins.replaces').replace('{v}', p.installed)}
        </p>
      {/if}
      {#if installing.error}<p class="err">{installing.error}</p>{/if}

      <footer>
        <span class="spacer"></span>
        <button onclick={closeInstall} disabled={installing.busy}>{t('common.cancel')}</button>
        <button class="primary" onclick={confirmInstall} disabled={installing.busy}>
          {installing.busy ? t('plugins.installing') : t('plugins.install')}
        </button>
      </footer>
    {/if}
  </div>
</div>

<style>
  .backdrop { position: fixed; inset: 0; background: rgba(8, 6, 16, 0.6); display: grid; place-items: center; z-index: 30; }
  .dialog { width: 440px; max-width: 95vw; background: var(--panel); border: 1px solid var(--border); border-radius: 14px; padding: 18px 20px; display: flex; flex-direction: column; gap: 10px; }
  header { display: flex; align-items: center; }
  h2 { margin: 0; font-size: 17px; flex: 1; }
  .x { border: none; background: none; }
  .info { display: flex; flex-direction: column; gap: 3px; }
  .info strong { font-size: 16px; }
  code { font-size: 11px; color: var(--muted); }
  .muted { margin: 0; color: var(--muted); font-size: 12px; }
  .trust { margin: 0; font-size: 13px; }
  .signed { color: var(--ok); }
  .unsigned { color: var(--cream); }
  .note { margin: 0; color: var(--muted); font-size: 12px; }
  .err { color: var(--bad); margin: 0; font-size: 13px; word-break: break-word; }
  footer { display: flex; gap: 8px; margin-top: 4px; }
  .spacer { flex: 1; }
  .primary { background: var(--accent); color: var(--bg); border-color: var(--accent); font-weight: 600; padding: 7px 18px; }
</style>
