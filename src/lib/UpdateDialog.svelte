<script lang="ts">
  import { installUpdate, updater } from './updater.svelte';
  import { t } from './i18n/index.svelte';
  import Dialog from './Dialog.svelte';

  const a = $derived(updater.available);
  const busy = $derived(updater.progress !== null);
  const percent = $derived(updater.progress?.total ? Math.round((updater.progress.done / updater.progress.total) * 100) : null);
</script>

{#if a}
  <Dialog title={t('update.title').replace('{v}', a.version)} onclose={() => (updater.dialogOpen = false)} closable={!busy}>
    {#if a.notes}<pre class="notes">{a.notes}</pre>{/if}
    <p class="hint">{t('update.hint')}</p>
    {#if busy}
      <div class="bar" role="progressbar" aria-valuemin="0" aria-valuemax="100" aria-valuenow={percent ?? undefined}><div style:width="{percent ?? 30}%"></div></div>
      <p class="hint">{t('update.downloading')}{percent !== null ? ` ${percent} %` : ''}</p>
    {/if}
    {#if updater.error}<p class="err">{updater.error}</p>{/if}
    {#snippet actions()}
      <button onclick={() => (updater.dialogOpen = false)} disabled={busy}>{t('update.later')}</button>
      <button class="primary" onclick={installUpdate} disabled={busy}>{t('update.install')}</button>
    {/snippet}
  </Dialog>
{/if}

<style>
  .notes { white-space: pre-wrap; font: inherit; font-size: 13px; background: #120f1f; border-radius: 8px; padding: 10px; margin: 0; max-height: 240px; overflow-y: auto; }
  .hint { color: var(--muted); font-size: 12px; margin: 0; }
  .err { color: var(--bad); font-size: 13px; margin: 0; word-break: break-word; }
  .bar { height: 10px; border-radius: 5px; background: #120f1f; overflow: hidden; }
  .bar div { height: 100%; background: var(--accent); transition: width 0.2s; }
  .primary { background: var(--accent); color: var(--bg); border-color: var(--accent); font-weight: 600; padding: 7px 18px; }
</style>
