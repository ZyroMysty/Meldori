<script lang="ts">
  // Bearbeitet einen Textclip. Jede Änderung schickt die komplette Beschreibung (SetText).
  import { TICKS_PER_SECOND as T, fontsList, type Clip, type TextAnimation, type TextSpec } from './api';
  import { edit, editLive } from './store.svelte';
  import { t } from './i18n/index.svelte';

  let { clip, spec }: { clip: Clip; spec: TextSpec } = $props();

  let fonts = $state<string[]>([]);
  fontsList().then((f) => (fonts = f));

  let group = 0;
  function update(patch: Partial<TextSpec>, live = false) {
    const text = { ...spec, ...patch };
    // nur die Felder der Beschreibung schicken (ohne „type“)
    delete (text as Record<string, unknown>).type;
    const e = { type: 'setText' as const, clipId: clip.id, text };
    if (live) editLive(e, `${clip.id}-text-${group}`);
    else edit(e);
  }

  const hex = (v: number[]) => '#' + v.slice(0, 3).map((c) => Math.round(c * 255).toString(16).padStart(2, '0')).join('');
  const fromHex = (h: string, a: number) => [...[1, 3, 5].map((i) => parseInt(h.slice(i, i + 2), 16) / 255), a];
  const animations: TextAnimation[] = ['none', 'fade', 'slideUp', 'slideLeft', 'pop', 'typewriter'];
</script>

<div class="text">
  <textarea rows="3" value={spec.text} onfocus={() => group++} oninput={(e) => update({ text: (e.target as HTMLTextAreaElement).value }, true)}></textarea>

  <div class="row">
    <input class="font" list="meldori-fonts" value={spec.font} onchange={(e) => update({ font: (e.target as HTMLInputElement).value })} />
    <datalist id="meldori-fonts">{#each fonts as f}<option value={f}></option>{/each}</datalist>
    <input class="num" type="number" min="4" max="1000" value={spec.size} title={t('text.size')}
      onchange={(e) => update({ size: Number((e.target as HTMLInputElement).value) })} />
  </div>

  <div class="row">
    <button class:on={spec.bold} onclick={() => update({ bold: !spec.bold })} title={t('text.bold')}><b>F</b></button>
    <button class:on={spec.italic} onclick={() => update({ italic: !spec.italic })} title={t('text.italic')}><i>K</i></button>
    {#each [['left', '⯇'], ['center', '≡'], ['right', '⯈']] as [a, icon]}
      <button class:on={spec.align === a} onclick={() => update({ align: a as TextSpec['align'] })}>{icon}</button>
    {/each}
    <input type="color" value={hex(spec.color)} title={t('text.color')} onpointerdown={() => group++}
      oninput={(e) => update({ color: fromHex((e.target as HTMLInputElement).value, spec.color[3]) }, true)} />
  </div>

  <label class="row">
    <span>{t('text.outline')}</span>
    <input type="color" value={hex(spec.outlineColor)} onpointerdown={() => group++}
      oninput={(e) => update({ outlineColor: fromHex((e.target as HTMLInputElement).value, 1) }, true)} />
    <input type="range" min="0" max="20" step="0.5" value={spec.outlineWidth} onpointerdown={() => group++}
      oninput={(e) => update({ outlineWidth: Number((e.target as HTMLInputElement).value) }, true)} />
  </label>

  <label class="row">
    <span>{t('text.box')}</span>
    <input type="color" value={hex(spec.boxColor)} onpointerdown={() => group++}
      oninput={(e) => update({ boxColor: fromHex((e.target as HTMLInputElement).value, spec.boxColor[3] || 0.6) }, true)} />
    <input type="range" min="0" max="1" step="0.05" value={spec.boxColor[3]} onpointerdown={() => group++}
      oninput={(e) => update({ boxColor: [...spec.boxColor.slice(0, 3), Number((e.target as HTMLInputElement).value)] }, true)} />
  </label>

  <div class="row">
    <span>{t('text.animIn')}</span>
    <select value={spec.animationIn} onchange={(e) => update({ animationIn: (e.target as HTMLSelectElement).value as TextAnimation })}>
      {#each animations as a}<option value={a}>{t(`text.anim.${a}`)}</option>{/each}
    </select>
  </div>
  <div class="row">
    <span>{t('text.animOut')}</span>
    <select value={spec.animationOut} onchange={(e) => update({ animationOut: (e.target as HTMLSelectElement).value as TextAnimation })}>
      {#each animations as a}<option value={a}>{t(`text.anim.${a}`)}</option>{/each}
    </select>
  </div>
  <div class="row">
    <span>{t('text.animDuration')}</span>
    <input class="num" type="number" min="0.1" step="0.1" value={Math.round((spec.animationDuration / T) * 10) / 10}
      onchange={(e) => update({ animationDuration: Math.round(Number((e.target as HTMLInputElement).value) * T) })} /> s
  </div>
</div>

<style>
  .text { display: flex; flex-direction: column; gap: 8px; }
  textarea { width: 100%; resize: vertical; background: #120f1f; color: var(--text); border: 1px solid var(--border); border-radius: 8px; padding: 6px 8px; font: inherit; }
  .row { display: flex; align-items: center; gap: 6px; font-size: 12px; }
  .row > span { flex: 1; color: var(--muted); }
  .font { flex: 1; min-width: 0; }
  .font, .num, select { background: #120f1f; color: var(--text); border: 1px solid var(--border); border-radius: 6px; padding: 3px 6px; font: inherit; font-size: 12px; }
  .num { width: 64px; }
  .row button { padding: 2px 9px; font-size: 12px; }
  .row button.on { border-color: var(--accent); background: #3a3166; }
  input[type='color'] { width: 34px; height: 22px; padding: 0; border: 1px solid var(--border); background: none; }
  input[type='range'] { flex: 1; accent-color: var(--accent); }
</style>
