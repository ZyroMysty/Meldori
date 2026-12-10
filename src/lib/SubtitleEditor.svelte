<script lang="ts">
  // Untertitel-Editor: alle Zeilen einer Untertitel-Spur als Liste – Text korrigieren,
  // Zeilen zusammenlegen oder löschen, Stil übernehmen, als SRT speichern.
  import Dialog from './Dialog.svelte';
  import { TICKS_PER_SECOND, clipEnd, playerSeek, type Clip, type Edit, type TextSpec } from './api';
  import { edit, editLive, editor, playhead, redo, selection, undo } from './store.svelte';
  import { fmt, saveSrt, subs } from './subtitles.svelte';
  import { t } from './i18n/index.svelte';

  const track = $derived(editor.view?.project.timeline.tracks.find((tr) => tr.id === subs.editorTrack) ?? null);
  const lines = $derived((track?.clips ?? []).filter((c) => c.generator?.type === 'text'));
  const spec = (c: Clip) => c.generator as TextSpec & { type: 'text' };

  let group = 0;
  function setText(c: Clip, text: string) {
    const { type: _type, ...rest } = spec(c);
    editLive({ type: 'setText', clipId: c.id, text: { ...rest, text } }, `subs-${c.id}-${group}`);
  }

  function jump(c: Clip) {
    const s = c.start / TICKS_PER_SECOND;
    playhead.position = s;
    playerSeek(s);
    selection.clips = [c.id];
  }

  /** Mit der nächsten Zeile zusammenlegen: Text verbinden, Zeitraum bis zum Ende der nächsten */
  function merge(i: number) {
    const [a, b] = [lines[i], lines[i + 1]];
    if (!a || !b) return;
    const { type: _t, ...rest } = spec(a);
    const edits: Edit[] = [
      { type: 'deleteClips', clipIds: [b.id], ripple: false },
      { type: 'trimClip', clipId: a.id, start: a.start, sourceIn: a.sourceIn, sourceOut: a.sourceIn + (clipEnd(b) - a.start) },
      { type: 'setText', clipId: a.id, text: { ...rest, text: wrap(`${rest.text} ${spec(b).text}`) } },
    ];
    edit({ type: 'batch', edits });
  }

  /** Stil (Schrift, Größe, Farben, Kasten) der gewählten Zeile auf alle übertragen */
  function applyStyle(from: Clip) {
    const { type: _t, text: _x, ...style } = spec(from);
    edit({
      type: 'batch',
      edits: lines.map((c) => ({ type: 'setText' as const, clipId: c.id, text: { ...style, text: spec(c).text } })),
    });
  }
  /** Zeilenumbruch wie bei der Erkennung: höchstens ~42 Zeichen je Zeile, auf zwei Zeilen verteilt */
  function wrap(text: string, max = 42) {
    const flat = text.replace(/\s+/g, ' ').trim();
    if (flat.length <= max) return flat;
    const words = flat.split(' ');
    let best = flat;
    let bestDiff = Infinity;
    for (let i = 1; i < words.length; i++) {
      const [a, b] = [words.slice(0, i).join(' '), words.slice(i).join(' ')];
      const diff = Math.abs(a.length - b.length);
      if (diff < bestDiff) [best, bestDiff] = [`${a}\n${b}`, diff];
    }
    return best;
  }

  // Rückgängig/Wiederholen auch hier (außerhalb der Textfelder; dort gilt das Rückgängig des Felds)
  function onkey(e: KeyboardEvent) {
    if (!track || !(e.ctrlKey || e.metaKey)) return;
    if (e.target instanceof Element && e.target.closest('input, textarea')) return;
    const k = e.key.toLowerCase();
    if (k === 'z') e.shiftKey ? redo() : undo();
    else if (k === 'y') redo();
    else return;
    e.preventDefault();
  }

  const current = $derived(lines.find((c) => selection.clips.includes(c.id)) ?? lines[0]);
</script>

<svelte:window onkeydown={onkey} />

{#if track}
  <Dialog title={t('subs.editorTitle').replace('{n}', String(lines.length))} onclose={() => (subs.editorTrack = null)} width={620} height="80vh">
    {#snippet tools()}
      <button onclick={() => saveSrt(track.id)}>{t('subs.saveSrt')}</button>
    {/snippet}
    <p class="hint">{t('subs.editorHint')}</p>
    <ol class="lines">
      {#each lines as c, i (c.id)}
        <li class:active={selection.clips.includes(c.id)} class:now={playhead.position * TICKS_PER_SECOND >= c.start && playhead.position * TICKS_PER_SECOND < clipEnd(c)}>
          <button class="time" onclick={() => jump(c)} title={t('subs.jump')}>{fmt(c.start)}<br /><span>{fmt(clipEnd(c))}</span></button>
          <textarea rows="2" value={spec(c).text} onfocus={() => { group++; selection.clips = [c.id]; }}
            oninput={(e) => setText(c, (e.target as HTMLTextAreaElement).value)}></textarea>
          <div class="acts">
            <button disabled={i === lines.length - 1} onclick={() => merge(i)} title={t('subs.merge')} aria-label={t('subs.merge')}>⤓</button>
            <button onclick={() => edit({ type: 'deleteClips', clipIds: [c.id], ripple: false })} title={t('subs.delete')} aria-label={t('subs.delete')}>✕</button>
          </div>
        </li>
      {/each}
    </ol>
    {#snippet actions()}
      {#if current}<button onclick={() => applyStyle(current)}>{t('subs.applyStyle')}</button>{/if}
      <button class="primary" onclick={() => (subs.editorTrack = null)}>{t('subs.close')}</button>
    {/snippet}
  </Dialog>
{/if}

<style>
  .hint { margin: 0; color: var(--muted); font-size: 12px; }
  .lines { list-style: none; margin: 0; padding: 0; overflow-y: auto; flex: 1; min-height: 0; display: flex; flex-direction: column; gap: 4px; }
  li { display: flex; gap: 8px; align-items: stretch; padding: 4px; border-radius: 8px; background: #241f3a; border: 1px solid transparent; }
  li.active { border-color: var(--accent); }
  li.now { background: #2f2752; }
  .time { font: 11px Consolas, monospace; padding: 4px 6px; min-width: 62px; text-align: left; }
  .time span { color: var(--muted); }
  textarea { flex: 1; resize: vertical; background: #120f1f; color: var(--text); border: 1px solid var(--border); border-radius: 6px; padding: 4px 8px; font: inherit; font-size: 13px; }
  .acts { display: flex; flex-direction: column; gap: 4px; }
  .acts button { padding: 2px 8px; font-size: 12px; }
  .primary { background: var(--accent); color: var(--bg); border-color: var(--accent); font-weight: 600; }
</style>
