<script lang="ts">
  // Eigenschaften des ausgewählten Clips. Werte gelten am Abspielkopf; ist eine Eigenschaft
  // animiert, setzt jede Änderung dort einen Keyframe.
  import { TICKS_PER_SECOND, clipEnd, paramAt, sourceTime, type Clip, type ParamName } from './api';
  import { edit, editLive, editor, playhead, selection } from './store.svelte';
  import ParamField from './ParamField.svelte';
  import TextEditor from './TextEditor.svelte';
  import { label, pluginById, pluginName } from './plugins.svelte';
  import { catalog, catalogEntry, installFromCatalog } from './catalog.svelte';
  import type { EffectInstance, Easing, ParamSpec } from './api';
  import { t } from './i18n/index.svelte';
  import { openMenu, sep } from './menu.svelte';
  import { settings } from './settings.svelte';
  import { preview } from './previewtools.svelte';
  import { clipJobs, toggleReverse } from './clipjobs.svelte';
  const CROPS = ['cropLeft', 'cropRight', 'cropTop', 'cropBottom'] as const;

  function fxMenu(e: MouseEvent, clip: Clip, fx: EffectInstance, i: number) {
    const plugin = pluginById(fx.pluginId);
    const count = clip.effects?.length ?? 0;
    openMenu(e, [
      { label: fx.enabled ? t('menu.disable') : t('menu.enable'), checked: fx.enabled,
        action: () => edit({ type: 'setEffectEnabled', clipId: clip.id, effectId: fx.id, enabled: !fx.enabled }) },
      { label: t('menu.moveUp'), icon: '↑', disabled: i === 0, action: () => edit({ type: 'moveEffect', clipId: clip.id, effectId: fx.id, index: i - 1 }) },
      { label: t('menu.moveDown'), icon: '↓', disabled: i >= count - 1, action: () => edit({ type: 'moveEffect', clipId: clip.id, effectId: fx.id, index: i + 1 }) },
      !!plugin && { label: t('menu.resetEffect'), icon: '↺',
        action: () => edit({ type: 'batch', edits: plugin.params.flatMap((spec) => (plugin.defaults[spec.id] ?? []).map((value, component) =>
          ({ type: 'setEffectParam' as const, clipId: clip.id, effectId: fx.id, name: spec.id, component, value, at }))) }) },
      sep,
      { label: t('inspector.remove'), icon: '🗑', danger: true, action: () => edit({ type: 'removeEffect', clipId: clip.id, effectId: fx.id }) },
    ]);
  }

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
    if (media?.info.video || clip?.generator) {
      const w = project?.settings.width ?? 1920;
      r.push(
        { name: 'x', label: t('inspector.x'), min: -w, max: w, step: 1, unit: 'px', factor: 1 },
        { name: 'y', label: t('inspector.y'), min: -w, max: w, step: 1, unit: 'px', factor: 1 },
        { name: 'scale', label: t('inspector.scale'), min: 1, max: 400, step: 1, unit: '%', factor: 100 },
        { name: 'rotation', label: t('inspector.rotation'), min: -180, max: 180, step: 1, unit: '°', factor: 1 },
        { name: 'opacity', label: t('inspector.opacity'), min: 0, max: 100, step: 1, unit: '%', factor: 100 },
      );
    }
    if (settings.proMode && (media?.info.video || clip?.generator))
      for (const [name, key] of [['cropLeft', 'cropL'], ['cropRight', 'cropR'], ['cropTop', 'cropT'], ['cropBottom', 'cropB']] as const)
        r.push({ name, label: t(`inspector.${key}`), min: 0, max: 95, step: 1, unit: '%', factor: 100 });
    if (media?.info.audio && !clip?.generator) r.push({ name: 'volume', label: t('inspector.volume'), min: 0, max: 200, step: 1, unit: '%', factor: 100 });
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

  const EASINGS: Easing[] = ['linear', 'easeIn', 'easeOut', 'easeInOut', 'hold'];
  const keyframeAt = (c: Clip, n: ParamName) =>
    (c.props[n].keyframes ?? []).find((k) => Math.abs(k.time - sourceTime(c, at)) <= frameTicks / 2);

  function toggleKeyframe(c: Clip, n: ParamName) {
    edit({ type: keyframeHere(c, n) ? 'removeKeyframe' : 'addKeyframe', clipId: c.id, param: n, at });
  }

  function setSpeed(c: Clip, speed: number) {
    if (Number.isFinite(speed) && speed > 0) edit({ type: 'setSpeed', clipId: c.id, speed: Math.round(speed * 100) / 100 });
  }

  const round = (v: number) => Math.round(v * 10) / 10;

  // ---- Effekte
  const fxValues = (c: Clip, fx: EffectInstance, spec: ParamSpec, defaults: number[]) =>
    defaults.map((d, i) => { const p = fx.params[spec.id]?.[i]; return p ? paramAt(p, sourceTime(c, at)) : d; });
  const fxAnimated = (fx: EffectInstance, id: string) => (fx.params[id] ?? []).some((p) => p.keyframes?.length);
  const fxKeyHere = (c: Clip, fx: EffectInstance, id: string) =>
    (fx.params[id] ?? []).some((p) => (p.keyframes ?? []).some((k) => Math.abs(k.time - sourceTime(c, at)) <= frameTicks / 2));

  function clampSpec(spec: ParamSpec, v: number) {
    if (spec.type === 'float' || spec.type === 'int') return Math.min(spec.max, Math.max(spec.min, spec.type === 'int' ? Math.round(v) : v));
    if (spec.type === 'color') return Math.min(1, Math.max(0, v));
    return v;
  }

  function setFx(c: Clip, fx: EffectInstance, spec: ParamSpec, component: number, v: number, live: boolean, g: number) {
    const e = { type: 'setEffectParam' as const, clipId: c.id, effectId: fx.id, name: spec.id, component, value: clampSpec(spec, v), at };
    if (live) editLive(e, `${c.id}-${fx.id}-${spec.id}-${g}`);
    else edit(e);
  }

  function fxKeyframe(c: Clip, fx: EffectInstance, spec: ParamSpec) {
    // Ohne gespeicherte Werte zuerst die Standardwerte festschreiben
    const plugin = pluginById(fx.pluginId);
    const edits = [];
    if (!fx.params[spec.id] && plugin) {
      plugin.defaults[spec.id]?.forEach((v, i) => edits.push({ type: 'setEffectParam' as const, clipId: c.id, effectId: fx.id, name: spec.id, component: i, value: v, at }));
    }
    edits.push({ type: fxKeyHere(c, fx, spec.id) ? ('removeEffectKeyframe' as const) : ('addEffectKeyframe' as const), clipId: c.id, effectId: fx.id, name: spec.id, at });
    edit({ type: 'batch', edits });
  }

  // ---- Übergang
  const prevClip = $derived.by(() => {
    if (!clip || !project) return null;
    for (const tr of project.timeline.tracks) {
      const i = tr.clips.findIndex((c) => c.id === clip.id);
      if (i > 0 && Math.abs(clipEnd(tr.clips[i - 1]) - clip.start) <= 1) return tr.clips[i - 1];
    }
    return null;
  });

  function trValues(spec: ParamSpec, defaults: number[]) {
    return defaults.map((d, i) => clip?.transitionIn?.params[spec.id]?.[i]?.value ?? d);
  }

  function setTrDuration(seconds: number) {
    const tr = clip?.transitionIn;
    if (!clip || !tr || !Number.isFinite(seconds)) return;
    const params = Object.fromEntries(Object.entries(tr.params).map(([k, v]) => [k, v.map((p) => p.value)]));
    edit({ type: 'setTransition', clipId: clip.id, pluginId: tr.pluginId, pluginVersion: tr.pluginVersion, duration: Math.round(seconds * TICKS_PER_SECOND), params });
  }
</script>

<aside>
  <h2>{t('inspector.title')}</h2>
  {#if !clip}
    <p class="muted">{selection.clips.length > 1 ? t('inspector.multi') : t('inspector.none')}</p>
  {:else}
    {#if clip.generator?.type === 'text'}
      <h3 class="first">{t('text.title')}</h3>
      <TextEditor {clip} spec={clip.generator} />
      <h3>{t('inspector.title')}</h3>
    {:else if clip.generator?.type === 'plugin'}
      {@const gen = clip.generator}
      {@const plugin = pluginById(gen.pluginId)}
      <h3 class="first">{pluginName(gen.pluginId)}</h3>
      {#each plugin?.params ?? [] as spec (spec.id)}
        <ParamField {spec} keyframes={false}
          values={(plugin?.defaults[spec.id] ?? [0]).map((d, i) => gen.params[spec.id]?.[i]?.value ?? d)}
          onchange={(comp, v) => edit({ type: 'setGeneratorParam', clipId: clip.id, name: spec.id, component: comp, value: clampSpec(spec, v) })} />
      {/each}
      <h3>{t('inspector.title')}</h3>
    {:else}
      <p class="name" title={media?.path}>{media?.name}</p>
    {/if}
    {#if !inside}<p class="muted small">{t('inspector.outside')}</p>{/if}

    {#each rows as row (row.name)}
      {@const v = value(clip, row.name) * row.factor}
      {@const animated = !!clip.props[row.name].keyframes?.length}
      <div class="row">
        <div class="label">
          {#if settings.proMode}
          <button
            class="kf"
            class:on={keyframeHere(clip, row.name)}
            class:animated
            title={keyframeHere(clip, row.name) ? t('inspector.removeKey') : t('inspector.addKey')}
            aria-label={keyframeHere(clip, row.name) ? t('inspector.removeKey') : t('inspector.addKey')}
            aria-pressed={keyframeHere(clip, row.name)}
            onclick={() => toggleKeyframe(clip, row.name)}
          >◆</button>
          {:else}<span class="kf-space"></span>{/if}
          <span>{row.label}</span>
          {#if settings.proMode}
            <input
              type="number" step={row.step} value={round(v)}
              onchange={(e) => set(clip, row, Number((e.target as HTMLInputElement).value), false)}
            />
            <span class="unit">{row.unit}</span>
          {:else}
            {#if animated}<span class="anim" title={t('inspector.animatedHint')}>{t('inspector.animated')}</span>{/if}
            <span class="value">{Math.round(v)} {row.unit}</span>
          {/if}
        </div>
        <input
          type="range" min={row.min} max={row.max} step={row.step} value={v}
          onpointerdown={() => group++}
          oninput={(e) => set(clip, row, Number((e.target as HTMLInputElement).value), true)}
        />
        {#if settings.proMode && keyframeHere(clip, row.name)}
          {@const kf = keyframeAt(clip, row.name)}
          <div class="easing">
            <span>{t('inspector.easing')}</span>
            <select aria-label={t('inspector.easing')} value={kf?.easing ?? 'linear'}
              onchange={(e) => edit({ type: 'setKeyframeEasing', clipId: clip.id, param: row.name, at, easing: (e.target as HTMLSelectElement).value as Easing })}>
              {#each EASINGS as ez}<option value={ez}>{t(`easing.${ez}`)}</option>{/each}
            </select>
          </div>
        {/if}
      </div>
    {/each}
    {#if media?.info.video || clip.generator}
      <div class="cropbar">
        <button class:active={preview.cropClip === clip.id} onclick={() => (preview.cropClip = preview.cropClip === clip.id ? null : clip.id)}>✂ {t('menu.crop')}</button>
        {#if CROPS.some((n) => value(clip, n) > 0 || clip.props[n]?.keyframes?.length)}
          <button onclick={() => edit({ type: 'batch', edits: CROPS.map((param) => ({ type: 'setParam' as const, clipId: clip.id, param, value: 0, at })) })}>{t('menu.cropReset')}</button>
        {/if}
      </div>
    {/if}

    <div class="row">
      <div class="label">
        <span class="kf-space"></span>
        <span>{t('inspector.speed')}</span>
        {#if settings.proMode}
          <input type="number" step="0.1" min="0.1" max="10" value={clip.speed}
            onchange={(e) => setSpeed(clip, Number((e.target as HTMLInputElement).value))} />
          <span class="unit">×</span>
        {:else}<span class="value">{clip.speed}×</span>{/if}
      </div>
      {#if !clip.generator && !clip.hold && media && !media.info.video?.still}
        <div class="presets">
          <button class:active={!!clip.reversedFrom} disabled={clip.id in clipJobs} onclick={() => toggleReverse(clip.id, !!clip.reversedFrom)}>
            ⏪ {clip.id in clipJobs ? `${Math.round(clipJobs[clip.id] * 100)} %` : t('menu.reverse')}
          </button>
        </div>
      {/if}
      <div class="presets">
        {#each [0.5, 1, 1.5, 2, 4] as s}
          <button class:active={clip.speed === s} onclick={() => setSpeed(clip, s)}>{s}×</button>
        {/each}
      </div>
    </div>

    <h3>{t('inspector.effects')}</h3>
    {#if !clip.effects?.length}<p class="muted small">{t('inspector.noEffects')}</p>{/if}
    {#each clip.effects ?? [] as fx, i (fx.id)}
      {@const plugin = pluginById(fx.pluginId)}
      <section class="fx" class:off={!fx.enabled}>
        <header role="group" aria-label={pluginName(fx.pluginId)} oncontextmenu={(e) => fxMenu(e, clip, fx, i)}>
          <input type="checkbox" checked={fx.enabled} title={t('inspector.enabled')}
            onchange={(e) => edit({ type: 'setEffectEnabled', clipId: clip.id, effectId: fx.id, enabled: (e.target as HTMLInputElement).checked })} />
          <strong>{plugin?.kind === 'audio-effect' ? '♪ ' : ''}{pluginName(fx.pluginId)}</strong>
          <button disabled={i === 0} onclick={() => edit({ type: 'moveEffect', clipId: clip.id, effectId: fx.id, index: i - 1 })} aria-label="↑">↑</button>
          <button disabled={i === (clip.effects?.length ?? 0) - 1} onclick={() => edit({ type: 'moveEffect', clipId: clip.id, effectId: fx.id, index: i + 1 })} aria-label="↓">↓</button>
          <button onclick={() => edit({ type: 'removeEffect', clipId: clip.id, effectId: fx.id })} aria-label={t('inspector.remove')}>✕</button>
        </header>
        {#if !plugin}
          <p class="warn small">{t('inspector.pluginMissing')}</p>
          {#if catalogEntry(fx.pluginId)}
            <button class="small" disabled={catalog.busy !== null} onclick={() => installFromCatalog(fx.pluginId)}>
              {catalog.busy === fx.pluginId ? t('plugins.installing') : t('catalog.installMissing')}
            </button>
          {/if}
        {:else}
          {#each plugin.params as spec (spec.id)}
            <ParamField {spec}
              values={fxValues(clip, fx, spec, plugin.defaults[spec.id] ?? [0])}
              animated={fxAnimated(fx, spec.id)} keyframeHere={fxKeyHere(clip, fx, spec.id)}
              onchange={(comp, v, live, g) => setFx(clip, fx, spec, comp, v, live, g)}
              onkeyframe={() => fxKeyframe(clip, fx, spec)} />
          {/each}
        {/if}
      </section>
    {/each}

    <h3>{t('inspector.transition')}</h3>
    {#if clip.transitionIn}
      {@const tr = clip.transitionIn}
      {@const plugin = pluginById(tr.pluginId)}
      <section class="fx">
        <header>
          <strong>{pluginName(tr.pluginId)}</strong>
          <button onclick={() => edit({ type: 'removeTransition', clipId: clip.id })} aria-label={t('inspector.remove')}>✕</button>
        </header>
        <div class="label">
          <span class="kf-space"></span><span>{t('inspector.duration')}</span>
          <input type="number" step="0.1" min="0.1" value={round(tr.duration / TICKS_PER_SECOND)}
            onchange={(e) => setTrDuration(Number((e.target as HTMLInputElement).value))} />
          <span class="unit">s</span>
        </div>
        {#each plugin?.params ?? [] as spec (spec.id)}
          <ParamField {spec} keyframes={false} values={trValues(spec, plugin?.defaults[spec.id] ?? [0])}
            onchange={(comp, v) => edit({ type: 'setTransitionParam', clipId: clip.id, name: spec.id, component: comp, value: clampSpec(spec, v) })} />
        {/each}
      </section>
    {:else}
      <p class="muted small">{prevClip ? t('inspector.transitionHint') : t('inspector.transitionNone')}</p>
    {/if}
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
  h3 { margin: 8px 0 0; font-size: 13px; font-weight: 600; border-top: 1px solid var(--border); padding-top: 10px; }
  .fx { display: flex; flex-direction: column; gap: 6px; padding: 8px; border-radius: 8px; background: #1d1830; }
  .fx.off { opacity: 0.55; }
  .fx header { display: flex; align-items: center; gap: 4px; font-size: 13px; }
  .fx header strong { flex: 1; font-weight: 600; }
  .fx header button { padding: 0 6px; font-size: 12px; }
  .warn { color: var(--bad); margin: 0; }
  h3.first { border-top: none; padding-top: 0; margin-top: 0; }
  .easing { display: flex; align-items: center; gap: 6px; font-size: 12px; color: var(--muted); margin-top: 2px; }
  .easing select { background: #120f1f; color: var(--text); border: 1px solid var(--border); border-radius: 6px; font: inherit; font-size: 12px; padding: 2px 6px; }
  .value { margin-left: auto; color: var(--muted); font-size: 12px; font-variant-numeric: tabular-nums; }
  .anim { font-size: 10px; color: var(--cream); border: 1px solid var(--cream); border-radius: 4px; padding: 0 4px; margin-left: 6px; }
  .cropbar { display: flex; gap: 6px; margin: 4px 0 10px; }
  .cropbar button { font-size: 12px; padding: 3px 10px; }
  .cropbar .active { border-color: var(--accent); color: var(--accent); }
</style>
