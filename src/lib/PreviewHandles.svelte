<script lang="ts">
  // Griffe im Vorschaubild: Clip anklicken, verschieben, an den Ecken skalieren, oben drehen,
  // im Zuschnitt-Modus an den Kanten zuschneiden. Die Lage der Ebenen kommt aus Rust
  // (preview_layers), damit hier nichts nachgerechnet werden muss.
  import { invoke } from '@tauri-apps/api/core';
  import { TICKS_PER_SECOND, paramAt, sourceTime, type Clip, type Edit, type ParamName } from './api';
  import { editLive, editor, playhead, selection } from './store.svelte';
  import { settings } from './settings.svelte';
  import { t } from './i18n/index.svelte';
  import { preview } from './previewtools.svelte';

  type Pt = [number, number];
  interface LayerGeo { clipId: string; corners: [Pt, Pt, Pt, Pt]; crop: [number, number, number, number] }
  interface Geometry { width: number; height: number; layers: LayerGeo[] }

  let { canvas }: { canvas: HTMLCanvasElement } = $props();

  let root: HTMLDivElement;
  let geo = $state<Geometry>({ width: 0, height: 0, layers: [] });
  let box = $state({ x: 0, y: 0, w: 0, h: 0 }); // Canvas-Bereich im Overlay (Bildschirmpixel)
  let guides = $state<{ v: number | null; h: number | null }>({ v: null, h: null });
  let readout = $state<{ text: string; x: number; y: number } | null>(null);
  let dragging = $state(false);

  const project = $derived(editor.view?.project ?? null);
  const at = () => Math.round(playhead.position * TICKS_PER_SECOND);
  const clipById = (id: string) => project?.timeline.tracks.flatMap((tr) => tr.clips).find((c) => c.id === id);
  const val = (c: Clip, n: ParamName) => paramAt(c.props[n], sourceTime(c, at()));

  // Geometrie regelmäßig holen (billig); beim Ziehen öfter
  $effect(() => {
    let alive = true;
    const tick = async () => {
      if (!alive) return;
      if (!playhead.playing || dragging) {
        try {
          geo = await invoke<Geometry>('preview_layers');
        } catch {
          /* noch kein Player */
        }
      }
      measure();
      setTimeout(tick, dragging ? 40 : 150);
    };
    tick();
    return () => (alive = false);
  });

  function measure() {
    if (!root || !canvas) return;
    const o = root.getBoundingClientRect();
    const c = canvas.getBoundingClientRect();
    box = { x: c.left - o.left, y: c.top - o.top, w: c.width, h: c.height };
  }

  /** Leinwandpixel → Overlay-Pixel */
  const toScreen = ([x, y]: Pt): Pt => [box.x + (x * box.w) / Math.max(1, geo.width), box.y + (y * box.h) / Math.max(1, geo.height)];
  const scale = () => box.w / Math.max(1, geo.width); // Bildschirm- pro Leinwandpixel
  /** Leinwandpixel pro Projektpixel */
  const k = () => geo.width / Math.max(1, project?.settings.width ?? 1);

  function quadPoint(c: Pt[], u: number, v: number): Pt {
    const top: Pt = [c[0][0] + (c[1][0] - c[0][0]) * u, c[0][1] + (c[1][1] - c[0][1]) * u];
    const bot: Pt = [c[3][0] + (c[2][0] - c[3][0]) * u, c[3][1] + (c[2][1] - c[3][1]) * u];
    return [top[0] + (bot[0] - top[0]) * v, top[1] + (bot[1] - top[1]) * v];
  }
  const visibleQuad = (l: LayerGeo): Pt[] => {
    const [a, b, cr, d] = l.crop;
    return [quadPoint(l.corners, a, b), quadPoint(l.corners, 1 - cr, b), quadPoint(l.corners, 1 - cr, 1 - d), quadPoint(l.corners, a, 1 - d)];
  };
  const center = (q: Pt[]): Pt => [(q[0][0] + q[2][0]) / 2, (q[0][1] + q[2][1]) / 2];

  function inside(p: Pt, q: Pt[]) {
    let sign = 0;
    for (let i = 0; i < 4; i++) {
      const [a, b] = [q[i], q[(i + 1) % 4]];
      const cross = (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]);
      if (cross !== 0) {
        if (sign && Math.sign(cross) !== sign) return false;
        sign = Math.sign(cross);
      }
    }
    return true;
  }

  const selectedLayer = $derived(geo.layers.find((l) => selection.clips.length === 1 && l.clipId === selection.clips[0]) ?? null);
  const screenQuad = $derived(selectedLayer ? visibleQuad(selectedLayer).map(toScreen) : null);
  const cropping = $derived(!!selectedLayer && preview.cropClip === selectedLayer.clipId);

  // ---------------------------------------------------------------- Ziehen

  let group = 0;
  function live(c: Clip, edits: { param: ParamName; value: number }[]) {
    const batch: Edit = { type: 'batch', edits: edits.map((e) => ({ type: 'setParam' as const, clipId: c.id, param: e.param, value: e.value, at: at() })) };
    editLive(batch, `handles-${c.id}-${group}`);
  }

  function local(e: PointerEvent): Pt {
    const o = root.getBoundingClientRect();
    return [e.clientX - o.left, e.clientY - o.top];
  }
  /** Overlay-Pixel → Leinwandpixel */
  const toCanvas = ([x, y]: Pt): Pt => [((x - box.x) * geo.width) / Math.max(1, box.w), ((y - box.y) * geo.height) / Math.max(1, box.h)];

  type Mode = { kind: 'move' } | { kind: 'scale' } | { kind: 'rotate' } | { kind: 'crop'; side: 0 | 1 | 2 | 3 };

  function begin(e: PointerEvent, mode: Mode, layer: LayerGeo) {
    const c = clipById(layer.clipId);
    if (!c) return;
    e.preventDefault();
    e.stopPropagation();
    if (playhead.playing) invoke('player_pause');
    root.setPointerCapture(e.pointerId);
    group++;
    dragging = true;
    const start = toCanvas(local(e));
    const q = visibleQuad(layer);
    const full = layer.corners;
    const ctr = center(full);
    const s0 = { x: val(c, 'x'), y: val(c, 'y'), scale: val(c, 'scale'), rot: val(c, 'rotation'), crop: [...layer.crop] };
    const qCenter = center(q);

    const move = (ev: PointerEvent) => {
      const p = toCanvas(local(ev));
      const snapPx = 6 / scale(); // 6 Bildschirmpixel
      if (mode.kind === 'move') {
        let dx = p[0] - start[0];
        let dy = p[1] - start[1];
        const free = ev.altKey;
        let gv: number | null = null;
        let gh: number | null = null;
        if (!free) {
          // Magnetisch: Mitte zur Bildmitte, Kanten zu den Bildrändern
          const cx = qCenter[0] + dx;
          const cy = qCenter[1] + dy;
          const xs = q.map((pt) => pt[0] + dx);
          const ys = q.map((pt) => pt[1] + dy);
          const cand = [
            { d: geo.width / 2 - cx, line: geo.width / 2 },
            { d: -Math.min(...xs), line: 0 },
            { d: geo.width - Math.max(...xs), line: geo.width },
          ];
          const bestX = cand.filter((c) => Math.abs(c.d) < snapPx).sort((a, b) => Math.abs(a.d) - Math.abs(b.d))[0];
          if (bestX) [dx, gv] = [dx + bestX.d, bestX.line];
          const candY = [
            { d: geo.height / 2 - cy, line: geo.height / 2 },
            { d: -Math.min(...ys), line: 0 },
            { d: geo.height - Math.max(...ys), line: geo.height },
          ];
          const bestY = candY.filter((c) => Math.abs(c.d) < snapPx).sort((a, b) => Math.abs(a.d) - Math.abs(b.d))[0];
          if (bestY) [dy, gh] = [dy + bestY.d, bestY.line];
        }
        guides = { v: gv, h: gh };
        const nx = Math.round(s0.x + dx / k());
        const ny = Math.round(s0.y + dy / k());
        live(c, [{ param: 'x', value: nx }, { param: 'y', value: ny }]);
        readout = { text: `X ${nx} · Y ${ny} px`, x: local(ev)[0], y: local(ev)[1] };
      } else if (mode.kind === 'scale') {
        const d0 = Math.hypot(start[0] - ctr[0], start[1] - ctr[1]);
        const d1 = Math.hypot(p[0] - ctr[0], p[1] - ctr[1]);
        const sc = Math.min(20, Math.max(0.01, (s0.scale * d1) / Math.max(1, d0)));
        live(c, [{ param: 'scale', value: sc }]);
        readout = { text: `${Math.round(sc * 100)} %`, x: local(ev)[0], y: local(ev)[1] };
      } else if (mode.kind === 'rotate') {
        const a0 = Math.atan2(start[1] - ctr[1], start[0] - ctr[0]);
        const a1 = Math.atan2(p[1] - ctr[1], p[0] - ctr[0]);
        let r = s0.rot + ((a1 - a0) * 180) / Math.PI;
        // Einrasten auf 15°-Schritte (mit Umschalt immer)
        const near = Math.round(r / 15) * 15;
        if (ev.shiftKey || Math.abs(near - r) < 3) r = near;
        r = Math.round(r * 10) / 10;
        live(c, [{ param: 'rotation', value: r }]);
        readout = { text: `${r}°`, x: local(ev)[0], y: local(ev)[1] };
      } else {
        // Zuschnitt: Zeiger auf die Achse des ungeschnittenen Bildes projizieren
        const ex: Pt = [full[1][0] - full[0][0], full[1][1] - full[0][1]];
        const ey: Pt = [full[3][0] - full[0][0], full[3][1] - full[0][1]];
        const rel: Pt = [p[0] - full[0][0], p[1] - full[0][1]];
        const u = (rel[0] * ex[0] + rel[1] * ex[1]) / (ex[0] ** 2 + ex[1] ** 2);
        const v = (rel[0] * ey[0] + rel[1] * ey[1]) / (ey[0] ** 2 + ey[1] ** 2);
        const crop = [...s0.crop];
        const clamp = (x: number) => Math.min(0.95, Math.max(0, x));
        if (mode.side === 0) crop[0] = clamp(Math.min(u, 1 - crop[2] - 0.02));
        if (mode.side === 2) crop[2] = clamp(Math.min(1 - u, 1 - crop[0] - 0.02));
        if (mode.side === 1) crop[1] = clamp(Math.min(v, 1 - crop[3] - 0.02));
        if (mode.side === 3) crop[3] = clamp(Math.min(1 - v, 1 - crop[1] - 0.02));
        const names: ParamName[] = ['cropLeft', 'cropTop', 'cropRight', 'cropBottom'];
        live(c, [{ param: names[mode.side], value: Math.round(crop[mode.side] * 1000) / 1000 }]);
        readout = { text: `${Math.round(crop[mode.side] * 100)} %`, x: local(ev)[0], y: local(ev)[1] };
      }
    };
    const up = () => {
      root.removeEventListener('pointermove', move);
      root.removeEventListener('pointerup', up);
      root.removeEventListener('pointercancel', up);
      dragging = false;
      guides = { v: null, h: null };
      readout = null;
    };
    root.addEventListener('pointermove', move);
    root.addEventListener('pointerup', up);
    root.addEventListener('pointercancel', up);
  }

  /** Klick ins Bild: obersten Clip an der Stelle wählen und gleich verschieben. */
  function onpointerdown(e: PointerEvent) {
    if (e.button !== 0) return;
    measure();
    const p = toCanvas(local(e));
    const hit = [...geo.layers].reverse().find((l) => inside(p, visibleQuad(l)));
    if (!hit) {
      if (preview.cropClip) preview.cropClip = null;
      return;
    }
    if (preview.cropClip && preview.cropClip !== hit.clipId) preview.cropClip = null;
    selection.clips = [hit.clipId];
    begin(e, { kind: 'move' }, hit);
  }

  function onkeydown(e: KeyboardEvent) {
    if ((e.key === 'Escape' || e.key === 'Enter') && preview.cropClip) preview.cropClip = null;
  }

  const mid = (a: Pt, b: Pt): Pt => [(a[0] + b[0]) / 2, (a[1] + b[1]) / 2];
  /** Drehgriff: 26 px über der Mitte der Oberkante, nach außen */
  function rotHandle(q: Pt[]): Pt {
    const m = mid(q[0], q[1]);
    const c = center(q);
    const d = Math.hypot(m[0] - c[0], m[1] - c[1]) || 1;
    return [m[0] + ((m[0] - c[0]) / d) * 26, m[1] + ((m[1] - c[1]) / d) * 26];
  }
  /** Kantenmitten: links, oben, rechts, unten (gleiche Reihenfolge wie der Zuschnitt) */
  const cropEdges = (q: Pt[]): Pt[] => [mid(q[3], q[0]), mid(q[0], q[1]), mid(q[1], q[2]), mid(q[2], q[3])];
  const poly = (q: Pt[]) => q.map((p) => p.join(',')).join(' ');
</script>

<svelte:window {onkeydown} onresize={measure} />

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="handles" bind:this={root} {onpointerdown}>
  {#if geo.width && !playhead.playing}
    <svg width="100%" height="100%">
      {#if settings.proMode}
        <!-- Sicherheitsrahmen (90 %) -->
        <rect class="safe" x={box.x + box.w * 0.05} y={box.y + box.h * 0.05} width={box.w * 0.9} height={box.h * 0.9} />
      {/if}
      {#if guides.v !== null}<line class="guide" x1={toScreen([guides.v, 0])[0]} y1={box.y} x2={toScreen([guides.v, 0])[0]} y2={box.y + box.h} />{/if}
      {#if guides.h !== null}<line class="guide" x1={box.x} y1={toScreen([0, guides.h])[1]} x2={box.x + box.w} y2={toScreen([0, guides.h])[1]} />{/if}

      {#if selectedLayer && screenQuad}
        {#if cropping}
          <polygon class="full" points={poly(selectedLayer.corners.map(toScreen))} />
          <polygon class="frame crop" points={poly(screenQuad)} />
          {#each cropEdges(screenQuad) as mm, side}
            <rect class="edge" x={mm[0] - 7} y={mm[1] - 7} width="14" height="14" data-side={side}
              onpointerdown={(e) => begin(e, { kind: 'crop', side: side as 0 | 1 | 2 | 3 }, selectedLayer!)}><title>{t('preview.cropHandle')}</title></rect>
          {/each}
        {:else}
          <polygon class="frame" points={poly(screenQuad)} />
          {@const r = rotHandle(screenQuad)}
          <line class="stem" x1={mid(screenQuad[0], screenQuad[1])[0]} y1={mid(screenQuad[0], screenQuad[1])[1]} x2={r[0]} y2={r[1]} />
          <circle class="rot" cx={r[0]} cy={r[1]} r="6" onpointerdown={(e) => begin(e, { kind: 'rotate' }, selectedLayer!)}><title>{t('preview.rotateHandle')}</title></circle>
          {#each screenQuad as p, i}
            <rect class="corner" x={p[0] - 6} y={p[1] - 6} width="12" height="12" data-corner={i}
              onpointerdown={(e) => begin(e, { kind: 'scale' }, selectedLayer!)}><title>{t('preview.scaleHandle')}</title></rect>
          {/each}
        {/if}
      {/if}
    </svg>
    {#if readout && settings.proMode}<div class="readout" style:left="{readout.x + 14}px" style:top="{readout.y + 14}px">{readout.text}</div>{/if}
    {#if cropping}
      <button class="done" onclick={(e) => { e.stopPropagation(); preview.cropClip = null; }} onpointerdown={(e) => e.stopPropagation()}>{t('preview.cropDone')}</button>
    {/if}
  {/if}
</div>

<style>
  .handles { position: absolute; inset: 0; z-index: 2; }
  svg { position: absolute; inset: 0; overflow: visible; pointer-events: none; }
  svg :global(rect.corner), svg :global(circle.rot), svg :global(rect.edge) { pointer-events: all; }
  .frame { fill: none; stroke: #ffe5bd; stroke-width: 1.5; }
  .frame.crop { stroke: #ff8ea8; stroke-width: 2; }
  .full { fill: rgba(0, 0, 0, 0.25); stroke: rgba(255, 229, 189, 0.6); stroke-width: 1; stroke-dasharray: 5 4; }
  .corner { fill: #19152a; stroke: #ffe5bd; stroke-width: 1.5; cursor: nwse-resize; }
  .edge { fill: #ff8ea8; stroke: #19152a; stroke-width: 1.5; cursor: move; }
  .rot { fill: #ffe5bd; stroke: #19152a; stroke-width: 1.5; cursor: grab; }
  .stem { stroke: #ffe5bd; stroke-width: 1; }
  .guide { stroke: #ff8ea8; stroke-width: 1; stroke-dasharray: 4 3; }
  .safe { fill: none; stroke: rgba(255, 255, 255, 0.25); stroke-width: 1; stroke-dasharray: 2 4; }
  .readout { position: absolute; pointer-events: none; background: #241f3a; border: 1px solid var(--border); border-radius: 6px; padding: 2px 6px; font: 11px Consolas, monospace; color: var(--text); }
  .done { position: absolute; top: 14px; left: 50%; transform: translateX(-50%); background: var(--accent); color: var(--bg); border-color: var(--accent); font-weight: 600; }
</style>
