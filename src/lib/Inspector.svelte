<script lang="ts">
  // Eigenschaften des ausgewählten Clips. Werte gelten am Abspielkopf; ist eine Eigenschaft
  // animiert, setzt jede Änderung dort einen Keyframe.
  import { TICKS_PER_SECOND, clipEnd, paramAt, sourceTime, type Clip, type ParamName } from './api';
  import { edit, editLive, editor, playhead, selection } from './store.svelte';
  import { t } from './i18n/index.svelte';

  type Row = { name: ParamName; label: string; min: number; max: number; step: number; unit: string; factor: number };

  const project = $derived(editor.view?.project ?? null);
  const clip = $derived.by((): Clip | null => {
    if (selection.clips.length !== 1 || !project) return null;
    for (const tr of project.timeline.tracks) for (const c of tr.clips) if (c.id === selection.clips[0]) return c;
    return null;
  });
  const media = $derived(clip ? project?.media.find((m) => m.id === clip.mediaId) : undefined);
  const frameTicks = $derived(project ? (TICKS_PER_SECOND * project.settings.frameRate.den) / project.settings.frameRate.num : 0);

  // Zeitpunkt für Werte/Keyframes: Abspielkopf, begrenzt auf den Clip
  const at = $derived(clip ? Math.min(Math.max(Math.round(playhead.position * TICKS_PER_SECOND), clip.start), clipEnd(clip) - 1) : 0);
  const inside = $derived(clip ? playhead.position * TICKS_PER_SECOND >= clip.start && playhead.position * TICKS_PER_SECOND < clipEnd(clip) : false);

  const rows = $derived.by((): Row[] => {
    const r: Row[] = [];
    if (media?.info.video) {
      const w = project?.settings.width ?? 1920;
      r.push(
        { name: 'x', label: t('inspector.x'), min: -w, max: w, step: 1, unit: 'px', factor: 1 },
        { name: 'y', label: t('inspector.y'), min: -w, max: w, step: 1, unit: 'px', factor: 1 },
        { name: 'scale', label: t('inspector.scale'), min: 1, max: 400, step: 1, unit: '%', factor: 100 },
        { name: 'rotation', label: t('inspector.rotation'), min: -180, max: 180, step: 1, unit: '°', factor: 1 },
        { name: 'opacity', label: t('inspector.opacity'), min: 0, max: 100, step: 1, unit: '%', factor: 100 },
      );
    }
    if (media?.info.audio) r.push({ name: 'volume', label: t('inspector.volume'), min: 0, max: 200, step: 1, unit: '%', factor: 100 });
    return r;
  });

  const value = (c: Clip, n: ParamName) => paramAt(c.props[n], sourceTime(c, at));
  const keyframeHere = (c: Clip, n: ParamName) =>
    (c.props[n].keyframes ?? []).some((k) => Math.abs(k.time - sourceTime(c, at)) <= frameTicks / 2);

  // Jede Reglerbewegung gehört zu einer Gruppe (ein Rückgängig-Schritt pro Ziehen)
  let group = 0;
  function set(c: Clip, row: Row, display: number, live: boolean) {
    if (!Number.isFinite(display)) return;
    const e = { type: 'setParam' as const, clipId: c.id, param: row.name, value: display / row.factor, at };
    if (live) editLive(e, `${c.id}-${row.name}-${group}`);
    else edit(e);
  }

  function toggleKeyframe(c: Clip, n: ParamName) {
    edit({ type: keyframeHere(c, n) ? 'removeKeyframe' : 'addKeyframe', clipId: c.id, param: n, at });
  }

  function setSpeed(c: Clip, speed: number) {
    if (Number.isFinite(speed) && speed > 0) edit({ type: 'setSpeed', clipId: c.id, speed: Math.round(speed * 100) / 100 });
  }

  const round = (v: number) => Math.round(v * 10) / 10;
</script>

<aside>
  <h2>{t('inspector.title')}</h2>
  {#if !clip}
    <p class="muted">{selection.clips.length > 1 ? t('inspector.multi') : t('inspector.none')}</p>
  {:else}
    <p class="name" title={media?.path}>{media?.name}</p>
    {#if !inside}<p class="muted small">{t('inspector.outside')}</p>{/if}

    {#each rows as row (row.name)}
      {@const v = value(clip, row.name) * row.factor}
      {@const animated = !!clip.props[row.name].keyframes?.length}
      <div class="row">
        <div class="label">
          <button
            class="kf"
            class:on={keyframeHere(clip, row.name)}
            class:animated
            title={keyframeHere(clip, row.name) ? t('inspector.removeKey') : t('inspector.addKey')}
            onclick={() => toggleKeyframe(clip, row.name)}
          >◆</button>
          <span>{row.label}</span>
          <input
            type="number" step={row.step} value={round(v)}
            onchange={(e) => set(clip, row, Number((e.target as HTMLInputElement).value), false)}
          />
          <span class="unit">{row.unit}</span>
        </div>
        <input
          type="range" min={row.min} max={row.max} step={row.step} value={v}
          onpointerdown={() => group++}
          oninput={(e) => set(clip, row, Number((e.target as HTMLInputElement).value), true)}
        />
      </div>
    {/each}

    <div class="row">
      <div class="label">
        <span class="kf-space"></span>
        <span>{t('inspector.speed')}</span>
        <input type="number" step="0.1" min="0.1" max="10" value={clip.speed}
          onchange={(e) => setSpeed(clip, Number((e.target as HTMLInputElement).value))} />
        <span class="unit">×</span>
      </div>
      <div class="presets">
        {#each [0.5, 1, 1.5, 2, 4] as s}
          <button class:active={clip.speed === s} onclick={() => setSpeed(clip, s)}>{s}×</button>
        {/each}
      </div>
    </div>
  {/if}
</aside>

<style>
  aside { padding: 16px; background: var(--panel); border-left: 1px solid var(--border); overflow-y: auto; display: flex; flex-direction: column; gap: 10px; }
  h2 { margin: 0; font-size: 15px; font-weight: 600; }
  .muted { color: var(--muted); font-size: 13px; margin: 0; }
  .small { font-size: 12px; }
  .name { margin: 0; font-size: 13px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .row { display: flex; flex-direction: column; gap: 4px; }
  .label { display: flex; align-items: center; gap: 6px; font-size: 13px; }
  .label span:nth-of-type(1) { flex: 1; }
  .label input { width: 64px; background: #120f1f; color: var(--text); border: 1px solid var(--border); border-radius: 6px; padding: 2px 6px; font: 12px Consolas, monospace; }
  .unit { width: 18px; color: var(--muted); font-size: 12px; flex: none !important; }
  .kf { padding: 0 4px; border: none; background: none; color: #4a4466; font-size: 12px; line-height: 1; }
  .kf.animated { color: #9a8fc4; }
  .kf.on { color: var(--cream); }
  .kf-space { width: 20px; flex: none !important; }
  input[type='range'] { accent-color: var(--accent); width: 100%; }
  .presets { display: flex; gap: 4px; }
  .presets button { flex: 1; padding: 2px 0; font-size: 12px; }
  .presets button.active { border-color: var(--accent); }
</style>
