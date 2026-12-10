<script lang="ts">
  // Dialoge der Automatik: nach einem Formatwechsel „Clips anpassen?“ und (Profi-Modus)
  // Einstellungen für „Bei Sprache leiser“.
  import Dialog from './Dialog.svelte';
  import { autoUi, blurBackground, duckMusic, fillFrame, DUCK_DEFAULTS } from './automatik.svelte';
  import { t } from './i18n/index.svelte';

  let busy = $state(false);
  let duck = $state({ ...DUCK_DEFAULTS });
  const sens = [
    { label: 'auto.sensLow', v: 90 },
    { label: 'auto.sensMid', v: 60 },
    { label: 'auto.sensHigh', v: 35 },
  ];

  async function run(f: () => Promise<unknown>) {
    busy = true;
    try {
      await f();
    } finally {
      busy = false;
      autoUi.adapt = false;
      autoUi.duckIds = null;
    }
  }
</script>

{#if autoUi.adapt}
  <Dialog title={t('auto.adaptTitle')} onclose={() => (autoUi.adapt = false)} width={440} closable={!busy}>
    <p class="hint">{t('auto.adaptHint')}</p>
    <div class="choices">
      <button class="choice" disabled={busy} onclick={() => run(() => blurBackground())}><strong>{t('auto.blur')}</strong><span>{t('auto.blurHint')}</span></button>
      <button class="choice" disabled={busy} onclick={() => run(() => fillFrame())}><strong>{t('auto.fill')}</strong><span>{t('auto.fillHint')}</span></button>
      <button class="choice" disabled={busy} onclick={() => (autoUi.adapt = false)}><strong>{t('auto.keep')}</strong><span>{t('auto.keepHint')}</span></button>
    </div>
  </Dialog>
{/if}

{#if autoUi.duckIds}
  <Dialog title={t('auto.duckTitle')} onclose={() => (autoUi.duckIds = null)} width={420} closable={!busy}>
    <label class="field">{t('auto.duckAmount')} <strong>{duck.amount} dB</strong>
      <input type="range" min="3" max="30" step="1" bind:value={duck.amount} />
    </label>
    <label class="field">{t('auto.duckSens')}
      <select bind:value={duck.threshold}>{#each sens as s}<option value={s.v}>{t(s.label)}</option>{/each}</select>
    </label>
    <label class="field">{t('auto.duckAttack')} <strong>{duck.attack.toFixed(2)} s</strong>
      <input type="range" min="0.05" max="1.5" step="0.05" bind:value={duck.attack} />
    </label>
    <label class="field">{t('auto.duckRelease')} <strong>{duck.release.toFixed(2)} s</strong>
      <input type="range" min="0.1" max="3" step="0.05" bind:value={duck.release} />
    </label>
    {#snippet actions()}
      <button onclick={() => (autoUi.duckIds = null)} disabled={busy}>{t('common.cancel')}</button>
      <button class="primary" disabled={busy} onclick={() => run(() => duckMusic(autoUi.duckIds!, duck))}>{t('auto.apply')}</button>
    {/snippet}
  </Dialog>
{/if}

<style>
  .hint { margin: 0; color: var(--muted); font-size: 13px; }
  .choices { display: flex; flex-direction: column; gap: 8px; }
  .choice { display: flex; flex-direction: column; align-items: flex-start; gap: 2px; text-align: left; padding: 10px 12px; }
  .choice span { color: var(--muted); font-size: 12px; }
  .field { display: flex; flex-direction: column; gap: 4px; font-size: 13px; }
  .field strong { font-weight: 600; color: var(--cream); }
  select { background: #120f1f; color: var(--text); border: 1px solid var(--border); border-radius: 8px; padding: 5px 8px; font: inherit; }
  input[type='range'] { accent-color: var(--accent); }
  .primary { background: var(--accent); color: var(--bg); border-color: var(--accent); font-weight: 600; padding: 7px 18px; }
</style>
