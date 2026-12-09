<script lang="ts">
  // Timeline als Canvas (schnell auch bei vielen Clips). Ziehen/Trimmen wird hier nur
  // angezeigt; erst beim Loslassen geht eine Bearbeitung an Rust.
  import { TICKS_PER_SECOND, clipEnd, formatTime, playerSeek, type Clip, type Project, type Track } from './api';
  import { edit, editor, playhead, toast } from './store.svelte';
  import { t } from './i18n/index.svelte';

  const HEADER_W = 56;
  const RULER_H = 26;
  const TRACK_H = 58;
  const EDGE = 7; // Greifbereich an Clip-Kanten (px)
  const SNAP_PX = 8;

  let canvas: HTMLCanvasElement;
  let wrap: HTMLDivElement;
  let width = $state(800);
  let pxPerSec = $state(60);
  let scrollSec = $state(0);
  let selected = $state<string[]>([]);
  let dropHint = $state<{ trackIndex: number; start: number; len: number } | null>(null);

  type Drag =
    | { kind: 'scrub' }
    | { kind: 'move'; clip: Clip; trackIndex: number; grabOffset: number; start: number; moved: boolean }
    | { kind: 'trim-l' | 'trim-r'; clip: Clip; trackIndex: number; start: number; sourceIn: number; sourceOut: number };
  let drag = $state<Drag | null>(null);

  const project = $derived(editor.view?.project ?? null);
  const tracks = $derived(project?.timeline.tracks ?? []);
  const height = $derived(RULER_H + tracks.length * TRACK_H + 8);
  const frameTicks = $derived(
    project ? (TICKS_PER_SECOND * project.settings.frameRate.den) / project.settings.frameRate.num : TICKS_PER_SECOND / 30,
  );

  const xOf = (ticks: number) => HEADER_W + (ticks / TICKS_PER_SECOND - scrollSec) * pxPerSec;
  const ticksAt = (x: number) => Math.max(0, Math.round(((x - HEADER_W) / pxPerSec + scrollSec) * TICKS_PER_SECOND));
  const trackAt = (y: number) => Math.floor((y - RULER_H) / TRACK_H);
  const media = (id: string) => project?.media.find((m) => m.id === id);
  const isStill = (c: Clip) => !!media(c.mediaId)?.info.video?.still;

  // ---------------------------------------------------------------- Einrasten

  function snapPoints(exclude: string | null): number[] {
    const pts = [0, playhead.position * TICKS_PER_SECOND];
    for (const tr of tracks) for (const c of tr.clips) if (c.id !== exclude) pts.push(c.start, clipEnd(c));
    return pts;
  }

  /** Rastet `value` auf den nächsten Punkt ein, falls nah genug. */
  function snap(value: number, exclude: string | null): number {
    const tol = (SNAP_PX / pxPerSec) * TICKS_PER_SECOND;
    let best = value;
    let dist = tol;
    for (const p of snapPoints(exclude)) {
      if (Math.abs(p - value) < dist) [best, dist] = [p, Math.abs(p - value)];
    }
    return best;
  }

  /** Clip-Position nach Einrasten von Anfang oder Ende. */
  function snapClip(start: number, len: number, exclude: string): number {
    const a = snap(start, exclude);
    const b = snap(start + len, exclude) - len;
    return Math.max(0, Math.abs(a - start) <= Math.abs(b - start) ? a : b);
  }

  // ---------------------------------------------------------------- Zeichnen

  function clipView(c: Clip, ti: number): { clip: Clip; ti: number } {
    if (drag && drag.kind !== 'scrub' && drag.clip.id === c.id) {
      if (drag.kind === 'move') return { clip: { ...c, start: drag.start }, ti: drag.trackIndex };
      return { clip: { ...c, start: drag.start, sourceIn: drag.sourceIn, sourceOut: drag.sourceOut }, ti };
    }
    return { clip: c, ti };
  }

  function draw() {
    if (!canvas) return;
    const dpr = window.devicePixelRatio || 1;
    canvas.width = width * dpr;
    canvas.height = height * dpr;
    const g = canvas.getContext('2d')!;
    g.setTransform(dpr, 0, 0, dpr, 0, 0);
    g.fillStyle = '#16121f';
    g.fillRect(0, 0, width, height);

    // Lineal
    g.fillStyle = '#221d38';
    g.fillRect(0, 0, width, RULER_H);
    const step = [0.5, 1, 2, 5, 10, 15, 30, 60, 120, 300].find((s) => s * pxPerSec >= 70) ?? 600;
    g.font = '11px Consolas, monospace';
    g.fillStyle = '#9a9aa8';
    g.strokeStyle = '#352e52';
    for (let s = Math.floor(scrollSec / step) * step; ; s += step) {
      const x = xOf(s * TICKS_PER_SECOND);
      if (x > width) break;
      if (x < HEADER_W) continue;
      g.beginPath();
      g.moveTo(x + 0.5, RULER_H - 8);
      g.lineTo(x + 0.5, height);
      g.stroke();
      g.fillText(formatTime(s).replace(/\.00$/, ''), x + 4, 15);
    }

    // Spuren und Clips
    tracks.forEach((tr, ti) => {
      const y = RULER_H + ti * TRACK_H;
      g.fillStyle = ti % 2 ? '#1a1628' : '#1d1830';
      g.fillRect(HEADER_W, y, width - HEADER_W, TRACK_H);
    });
    if (dropHint) {
      const y = RULER_H + dropHint.trackIndex * TRACK_H;
      g.fillStyle = 'rgba(170,139,255,0.25)';
      g.fillRect(xOf(dropHint.start), y + 4, (dropHint.len / TICKS_PER_SECOND) * pxPerSec, TRACK_H - 8);
    }
    g.save();
    g.beginPath();
    g.rect(HEADER_W, RULER_H, width - HEADER_W, height - RULER_H);
    g.clip();
    tracks.forEach((tr, ti0) =>
      tr.clips.forEach((c0) => {
        const { clip: c, ti } = clipView(c0, ti0);
        const m = media(c.mediaId);
        const x = xOf(c.start);
        const w = Math.max(2, ((c.sourceOut - c.sourceIn) / TICKS_PER_SECOND) * pxPerSec);
        const y = RULER_H + ti * TRACK_H + 4;
        const h = TRACK_H - 8;
        g.fillStyle = m?.missing ? '#5a2433' : tr.kind === 'video' ? '#6b55b8' : '#2f7a63';
        g.beginPath();
        g.roundRect(x, y, w, h, 6);
        g.fill();
        if (selected.includes(c.id)) {
          g.strokeStyle = '#ffe5bd';
          g.lineWidth = 2;
          g.stroke();
          g.lineWidth = 1;
        }
        g.fillStyle = '#f4f0ff';
        g.font = '12px "Segoe UI", sans-serif';
        g.save();
        g.beginPath();
        g.rect(x + 6, y, Math.max(0, w - 12), h);
        g.clip();
        g.fillText((m?.missing ? '⚠ ' : '') + (m?.name ?? '?'), x + 8, y + 18);
        g.fillStyle = 'rgba(244,240,255,0.6)';
        g.fillText(formatTime((c.sourceOut - c.sourceIn) / TICKS_PER_SECOND), x + 8, y + 35);
        g.restore();
      }),
    );
    g.restore();

    // Spurköpfe
    tracks.forEach((tr, ti) => {
      const y = RULER_H + ti * TRACK_H;
      g.fillStyle = '#221d38';
      g.fillRect(0, y, HEADER_W, TRACK_H);
      g.fillStyle = '#c9c3e6';
      g.font = '600 12px "Segoe UI", sans-serif';
      const n = tracks.slice(0, ti + 1).filter((x) => x.kind === tr.kind).length;
      g.fillText(`${tr.kind === 'video' ? 'V' : 'A'}${n}`, 18, y + TRACK_H / 2 + 4);
    });

    // Abspielkopf
    const px = xOf(playhead.position * TICKS_PER_SECOND);
    if (px >= HEADER_W) {
      g.strokeStyle = '#ff8ea8';
      g.lineWidth = 2;
      g.beginPath();
      g.moveTo(px, 0);
      g.lineTo(px, height);
      g.stroke();
      g.fillStyle = '#ff8ea8';
      g.beginPath();
      g.moveTo(px - 6, 0);
      g.lineTo(px + 6, 0);
      g.lineTo(px, 9);
      g.fill();
    }
  }

  $effect(() => {
    // Abhängigkeiten für das Neuzeichnen
    void [project, width, height, pxPerSec, scrollSec, selected, drag, dropHint, playhead.position];
    draw();
  });

  // Abspielkopf beim Abspielen im Blick behalten
  $effect(() => {
    const x = xOf(playhead.position * TICKS_PER_SECOND);
    if (playhead.playing && x > width - 40) scrollSec = playhead.position - 2;
  });

  $effect(() => {
    const ro = new ResizeObserver(() => (width = wrap.clientWidth));
    ro.observe(wrap);
    return () => ro.disconnect();
  });

  // ---------------------------------------------------------------- Maus

  function hit(x: number, y: number): { clip: Clip; ti: number; edge: 'l' | 'r' | null } | null {
    const ti = trackAt(y);
    const tr = tracks[ti];
    if (!tr || x < HEADER_W) return null;
    for (const c of tr.clips) {
      const x0 = xOf(c.start);
      const x1 = xOf(clipEnd(c));
      if (x >= x0 - 2 && x <= x1 + 2) {
        const edge = x - x0 < EDGE ? 'l' : x1 - x < EDGE ? 'r' : null;
        return { clip: c, ti, edge };
      }
    }
    return null;
  }

  function seekTo(ticksPos: number) {
    const s = ticksPos / TICKS_PER_SECOND;
    playhead.position = s;
    playerSeek(s);
  }

  function pos(e: PointerEvent | MouseEvent | DragEvent) {
    const r = canvas.getBoundingClientRect();
    return { x: e.clientX - r.left, y: e.clientY - r.top };
  }

  function onpointerdown(e: PointerEvent) {
    const { x, y } = pos(e);
    canvas.setPointerCapture(e.pointerId);
    if (y < RULER_H) {
      drag = { kind: 'scrub' };
      seekTo(ticksAt(x));
      return;
    }
    const h = hit(x, y);
    if (!h) {
      selected = [];
      return;
    }
    if (e.shiftKey || e.ctrlKey) {
      selected = selected.includes(h.clip.id) ? selected.filter((s) => s !== h.clip.id) : [...selected, h.clip.id];
    } else if (!selected.includes(h.clip.id)) {
      selected = [h.clip.id];
    }
    const c = h.clip;
    if (h.edge) {
      drag = { kind: h.edge === 'l' ? 'trim-l' : 'trim-r', clip: c, trackIndex: h.ti, start: c.start, sourceIn: c.sourceIn, sourceOut: c.sourceOut };
    } else {
      drag = { kind: 'move', clip: c, trackIndex: h.ti, grabOffset: ticksAt(x) - c.start, start: c.start, moved: false };
    }
  }

  function onpointermove(e: PointerEvent) {
    const { x, y } = pos(e);
    if (!drag) {
      const h = y >= RULER_H ? hit(x, y) : null;
      canvas.style.cursor = h?.edge ? 'ew-resize' : h ? 'grab' : 'default';
      return;
    }
    const at = ticksAt(x);
    if (drag.kind === 'scrub') {
      seekTo(at);
    } else if (drag.kind === 'move') {
      const len = drag.clip.sourceOut - drag.clip.sourceIn;
      const kind = tracks[drag.trackIndex].kind;
      const ti = trackAt(y);
      if (tracks[ti]?.kind === kind) drag.trackIndex = ti;
      drag.start = snapClip(at - drag.grabOffset, len, drag.clip.id);
      drag.moved = true;
    } else {
      const c = drag.clip;
      const maxOut = isStill(c) ? Infinity : (media(c.mediaId)?.info.duration ?? c.sourceOut);
      const v = snap(at, c.id);
      if (drag.kind === 'trim-l') {
        // Start und Quell-In verschieben sich gemeinsam; Grenzen: Quellanfang, Clipende − 1 Bild, 0
        const minStart = Math.max(0, c.start - c.sourceIn);
        const s = Math.min(Math.max(v, minStart), clipEnd(c) - frameTicks);
        drag.start = s;
        drag.sourceIn = c.sourceIn + (s - c.start);
      } else {
        const end = Math.max(Math.min(v, c.start + (maxOut - c.sourceIn)), c.start + frameTicks);
        drag.sourceOut = c.sourceIn + (end - c.start);
      }
    }
  }

  async function onpointerup() {
    const d = drag;
    drag = null;
    if (!d || d.kind === 'scrub') return;
    if (d.kind === 'move') {
      const track = tracks[d.trackIndex];
      if (d.moved && (d.start !== d.clip.start || !track.clips.some((c) => c.id === d.clip.id)))
        await edit({ type: 'moveClip', clipId: d.clip.id, trackId: track.id, start: Math.round(d.start) });
    } else if (d.start !== d.clip.start || d.sourceIn !== d.clip.sourceIn || d.sourceOut !== d.clip.sourceOut) {
      await edit({ type: 'trimClip', clipId: d.clip.id, start: Math.round(d.start), sourceIn: Math.round(d.sourceIn), sourceOut: Math.round(d.sourceOut) });
    }
  }

  function onwheel(e: WheelEvent) {
    e.preventDefault();
    if (e.ctrlKey) {
      const { x } = pos(e);
      const anchor = ticksAt(x) / TICKS_PER_SECOND;
      pxPerSec = Math.min(800, Math.max(4, pxPerSec * (e.deltaY < 0 ? 1.2 : 1 / 1.2)));
      scrollSec = Math.max(0, anchor - (x - HEADER_W) / pxPerSec);
    } else {
      scrollSec = Math.max(0, scrollSec + ((e.deltaX || e.deltaY) / pxPerSec) * 0.8);
    }
  }

  // ---------------------------------------------------------------- Aus dem Medienpool ziehen

  /** Passende Spur und Länge für ein Medium (Video → Videospur, reine Audiodatei → Audiospur). */
  function placement(mediaId: string, y: number) {
    const m = media(mediaId);
    if (!m) return null;
    const wanted: Track['kind'] = m.info.video ? 'video' : 'audio';
    let ti = trackAt(y);
    if (tracks[ti]?.kind !== wanted || (wanted === 'audio' && !m.info.audio)) ti = tracks.findIndex((tr) => tr.kind === wanted);
    const len = m.info.video?.still ? 5 * TICKS_PER_SECOND : m.info.duration;
    return { ti, len };
  }

  let dragMediaId: string | null = null;
  export function setDraggedMedia(id: string | null) {
    dragMediaId = id;
  }

  function ondragover(e: DragEvent) {
    if (!dragMediaId) return;
    e.preventDefault();
    const { x, y } = pos(e);
    const p = placement(dragMediaId, y);
    if (!p || p.ti < 0) return;
    dropHint = { trackIndex: p.ti, start: snapClip(ticksAt(x), p.len, ''), len: p.len };
  }

  async function ondrop(e: DragEvent) {
    e.preventDefault();
    const hint = dropHint;
    dropHint = null;
    if (!dragMediaId || !hint) return;
    await addToTrack(dragMediaId, hint.trackIndex, hint.start);
    dragMediaId = null;
  }

  /** Legt ein Medium ab; ist die Stelle belegt, landet es am Ende der Spur. */
  export async function addToTrack(mediaId: string, trackIndex: number, start: number) {
    const tr = tracks[trackIndex];
    if (!tr) return;
    const base = { type: 'addClip' as const, trackId: tr.id, mediaId };
    if (await edit({ ...base, start: Math.round(start) })) return;
    const end = Math.max(0, ...tr.clips.map(clipEnd));
    await edit({ ...base, start: end });
  }

  /** Doppelklick im Medienpool: ans Ende der passenden Spur. */
  export async function append(mediaId: string) {
    const p = placement(mediaId, -1);
    if (!p || p.ti < 0) return toast(t('timeline.noTrack'));
    await addToTrack(mediaId, p.ti, Math.max(0, ...tracks[p.ti].clips.map(clipEnd)));
  }

  // ---------------------------------------------------------------- Tastatur

  function clipsAtPlayhead(): Clip[] {
    const at = playhead.position * TICKS_PER_SECOND;
    const sel = tracks.flatMap((tr) => tr.clips).filter((c) => selected.includes(c.id));
    const pool = sel.length ? sel : tracks.flatMap((tr) => tr.clips);
    return pool.filter((c) => c.start < at && at < clipEnd(c));
  }

  export async function split() {
    const at = Math.round(playhead.position * TICKS_PER_SECOND);
    const targets = clipsAtPlayhead();
    if (!targets.length) return toast(t('timeline.nothingToSplit'));
    await edit({ type: 'batch', edits: targets.map((c) => ({ type: 'splitClip' as const, clipId: c.id, at })) });
  }

  export async function remove(ripple: boolean) {
    if (!selected.length) return;
    if (await edit({ type: 'deleteClips', clipIds: selected, ripple })) selected = [];
  }

  export function step(frames: number) {
    seekTo(Math.max(0, playhead.position * TICKS_PER_SECOND + frames * frameTicks));
  }

  export function zoom(factor: number) {
    pxPerSec = Math.min(800, Math.max(4, pxPerSec * factor));
  }

  // Ausgewählte Clips, die es nach Rückgängig nicht mehr gibt, abwählen
  $effect(() => {
    const ids = new Set(tracks.flatMap((tr) => tr.clips.map((c) => c.id)));
    if (selected.some((s) => !ids.has(s))) selected = selected.filter((s) => ids.has(s));
  });

  export function getSelected() {
    return selected;
  }
</script>

<div class="timeline" bind:this={wrap}>
  <canvas
    bind:this={canvas}
    style="width:{width}px;height:{height}px"
    {onpointerdown}
    {onpointermove}
    {onpointerup}
    {onwheel}
    {ondragover}
    {ondrop}
    ondragleave={() => (dropHint = null)}
  ></canvas>
  {#if tracks.every((tr) => tr.clips.length === 0)}
    <p class="hint">{t('timeline.empty')}</p>
  {/if}
</div>

<style>
  .timeline { position: relative; border-top: 1px solid var(--border); overflow: hidden; background: #16121f; }
  canvas { display: block; touch-action: none; }
  .hint { position: absolute; left: 72px; top: 52px; margin: 0; color: var(--muted); font-size: 13px; pointer-events: none; }
</style>
