<script lang="ts">
  // Timeline als Canvas (schnell auch bei vielen Clips). Ziehen/Trimmen wird hier nur
  // angezeigt; erst beim Loslassen geht eine Bearbeitung an Rust.
  import { TICKS_PER_SECOND, clipDuration, clipEnd, formatTime, playerSeek, timelineDuration, type Clip, type Track } from './api';
  import { edit, editor, playhead, selection, toast } from './store.svelte';
  import { addEffect, pluginName, setTransition } from './plugins.svelte';
  import { addPluginGenerator, addTextPreset, type TextPreset } from './text.svelte';
  import type { PluginInfo } from './api';
  import { t } from './i18n/index.svelte';
  import { registerDropTarget, type DragPayload } from './dnd.svelte';
  import { openMenu, sep, type MenuItem } from './menu.svelte';
  import { clipboard } from './clipboard.svelte';
  import { revealItemInDir } from '@tauri-apps/plugin-opener';
  import { settings } from './settings.svelte';
  import { preview } from './previewtools.svelte';
  import { clipJobs, toggleReverse } from './clipjobs.svelte';
  import { openSubtitles, saveSrt, subs } from './subtitles.svelte';
  import { autoUi, blurBackground, clipHasAudio, clipHasVideo, duckMusic, fillFrame, matchLoudness } from './automatik.svelte';
  import { PEAKS_PER_SECOND, frameIndex, overview, stripFor, waveFor } from './overview.svelte';

  const HEADER_W = 56;
  const RULER_H = 26;
  const TRACK_H = 58;
  const EDGE = 7; // Greifbereich an Clip-Kanten (px)
  const FADE_GRIP = 7; // Greifbereich der Blenden-Griffe oben im Clip (px)
  /** Einrasten (im Profi-Modus abschaltbar) */
  let snapOn = $state(true);
  const SNAP_PX = 8;

  let canvas: HTMLCanvasElement;
  let wrap: HTMLDivElement;
  let width = $state(800);
  let pxPerSec = $state(60);
  let scrollSec = $state(0);
  let dropHint = $state<{ trackIndex: number; start: number; len: number } | null>(null);

  type Drag =
    | { kind: 'scrub' }
    | { kind: 'move'; clip: Clip; trackIndex: number; grabOffset: number; start: number; moved: boolean }
    | { kind: 'trim-l' | 'trim-r'; clip: Clip; trackIndex: number; start: number; sourceIn: number; sourceOut: number }
    | { kind: 'fade-in' | 'fade-out'; clip: Clip; fadeIn: number; fadeOut: number };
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
  const isStill = (c: Clip) => !!c.generator || !!c.hold || !!media(c.mediaId)?.info.video?.still;
  /** Anzeigename eines Clips (Text, Generator oder Datei). */
  const clipName = (c: Clip) =>
    (c.hold ? '❄ ' : c.reversedFrom ? '⏪ ' : '') +
    (c.generator?.type === 'text' ? '“' + c.generator.text.replace(/\n/g, ' ') + '”' : c.generator ? pluginName(c.generator.pluginId) : c.reversedFrom ? (media(c.reversedFrom.mediaId)?.name ?? '?') : (media(c.mediaId)?.name ?? '?'));

  // ---------------------------------------------------------------- Einrasten

  function snapPoints(exclude: string | null): number[] {
    const pts = [0, playhead.position * TICKS_PER_SECOND];
    for (const tr of tracks) for (const c of tr.clips) if (c.id !== exclude) pts.push(c.start, clipEnd(c));
    return pts;
  }

  /** Rastet `value` auf den nächsten Punkt ein, falls nah genug. */
  function snap(value: number, exclude: string | null): number {
    if (!snapOn && settings.proMode) return value;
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
      if (drag.kind === 'fade-in' || drag.kind === 'fade-out') return { clip: { ...c, fadeIn: drag.fadeIn, fadeOut: drag.fadeOut }, ti };
      if (drag.kind === 'trim-l' || drag.kind === 'trim-r') return { clip: { ...c, start: drag.start, sourceIn: drag.sourceIn, sourceOut: drag.sourceOut }, ti };
    }
    return { clip: c, ti };
  }

  /** Vorschaubilder (Video) und Wellenform (Ton) innerhalb eines Clips, nur der sichtbare Teil. */
  function drawOverview(g: CanvasRenderingContext2D, c: Clip, m: NonNullable<ReturnType<typeof media>>, x: number, y: number, w: number, h: number, audioTrack: boolean) {
    const x0 = Math.max(x, HEADER_W);
    const x1 = Math.min(x + w, width);
    if (x1 <= x0) return;
    const srcAt = (px: number) => (c.hold ? c.sourceIn : c.sourceIn + ((px - x) / pxPerSec) * TICKS_PER_SECOND * (c.speed ?? 1)) / TICKS_PER_SECOND;
    g.save();
    g.beginPath();
    g.roundRect(x, y, w, h, 6);
    g.clip();
    const strip = !audioTrack && m.info.video ? stripFor(m) : null;
    if (strip) {
      const tw = Math.max(16, Math.round((h * strip.w) / strip.h));
      g.globalAlpha *= 0.55;
      for (let tx = x0 - ((x0 - x) % tw); tx < x1; tx += tw) {
        const i = m.info.video?.still ? 0 : frameIndex(strip.times, srcAt(tx));
        g.drawImage(strip.img, i * strip.w, 0, strip.w, strip.h, tx, y, tw, h);
      }
      g.globalAlpha /= 0.55;
      // Text lesbar halten
      const grad = g.createLinearGradient(0, y, 0, y + h);
      grad.addColorStop(0, 'rgba(20,16,32,0.55)');
      grad.addColorStop(0.7, 'rgba(20,16,32,0)');
      g.fillStyle = grad;
      g.fillRect(x0, y, x1 - x0, h);
    }
    const wave = m.info.audio ? waveFor(m) : null;
    if (wave) {
      // Audiospur: Welle über die ganze Höhe; Video mit Ton: schmales Band unten
      const band = audioTrack ? h - 6 : 12;
      const mid = audioTrack ? y + h / 2 + 4 : y + h - band / 2 - 1;
      g.fillStyle = audioTrack ? 'rgba(200,255,230,0.55)' : 'rgba(255,229,189,0.55)';
      for (let px = Math.floor(x0); px < x1; px++) {
        const a = Math.floor(srcAt(px) * PEAKS_PER_SECOND);
        const b = Math.max(a + 1, Math.floor(srcAt(px + 1) * PEAKS_PER_SECOND));
        let peak = 0;
        for (let k = a; k < b && k < wave.length; k++) peak = Math.max(peak, wave[k]);
        const amp = (peak / 255) * (band / 2) * Math.max(0.15, c.props?.volume?.value ?? 1);
        if (amp > 0.3) g.fillRect(px, mid - amp, 1, amp * 2);
      }
    }
    g.restore();
  }

  /** Blenden als abgedunkelte Schräge, mit Griffen oben. */
  function drawFades(g: CanvasRenderingContext2D, c: Clip, x: number, y: number, w: number, h: number) {
    const fi = ((c.fadeIn ?? 0) / TICKS_PER_SECOND) * pxPerSec;
    const fo = ((c.fadeOut ?? 0) / TICKS_PER_SECOND) * pxPerSec;
    g.save();
    g.beginPath();
    g.roundRect(x, y, w, h, 6);
    g.clip();
    g.fillStyle = 'rgba(10,8,18,0.45)';
    g.strokeStyle = 'rgba(255,229,189,0.9)';
    if (fi > 0) {
      g.beginPath();
      g.moveTo(x, y);
      g.lineTo(x + fi, y);
      g.lineTo(x, y + h);
      g.fill();
      g.beginPath();
      g.moveTo(x, y + h);
      g.lineTo(x + fi, y);
      g.stroke();
    }
    if (fo > 0) {
      g.beginPath();
      g.moveTo(x + w, y);
      g.lineTo(x + w - fo, y);
      g.lineTo(x + w, y + h);
      g.fill();
      g.beginPath();
      g.moveTo(x + w, y + h);
      g.lineTo(x + w - fo, y);
      g.stroke();
    }
    g.restore();
    // Griffe (nur bei breiten Clips, sonst stören sie)
    if (w > 36) {
      g.fillStyle = '#ffe5bd';
      for (const gx of [x + Math.max(fi, 5), x + w - Math.max(fo, 5)]) {
        g.beginPath();
        g.arc(gx, y + 5, 3.5, 0, Math.PI * 2);
        g.fill();
      }
    }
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
        // Stumme/ausgeblendete Spur: Clips blass
        g.globalAlpha = tracks[ti]?.muted ? 0.4 : 1;
        const x = xOf(c.start);
        const w = Math.max(2, (clipDuration(c) / TICKS_PER_SECOND) * pxPerSec);
        const y = RULER_H + ti * TRACK_H + 4;
        const h = TRACK_H - 8;
        g.fillStyle = m?.missing ? '#5a2433' : c.generator?.type === 'text' ? '#a0487a' : c.generator ? '#3d6f8f' : tr.kind === 'video' ? '#6b55b8' : '#2f7a63';
        g.beginPath();
        g.roundRect(x, y, w, h, 6);
        g.fill();
        if (m && !m.missing && w > 8) drawOverview(g, c, m, x, y, w, h, tr.kind === 'audio');
        drawFades(g, c, x, y, w, h);
        if (c.id in clipJobs) {
          g.fillStyle = 'rgba(10,8,18,0.6)';
          g.fillRect(x, y, w, h);
          g.fillStyle = '#ff8ea8';
          g.fillRect(x, y + h - 4, w * clipJobs[c.id], 4);
          g.fillStyle = '#f4f0ff';
          g.font = '11px "Segoe UI", sans-serif';
          g.fillText(`⏪ ${Math.round(clipJobs[c.id] * 100)} %`, x + 8, y + h - 10);
        }
        // Dunkler Rand: aneinanderliegende Clips bleiben unterscheidbar
        g.strokeStyle = 'rgba(10,8,18,0.85)';
        g.lineWidth = 1.5;
        g.beginPath();
        g.roundRect(x + 0.5, y + 0.5, w - 1, h - 1, 6);
        g.stroke();
        g.lineWidth = 1;
        if (selection.clips.includes(c.id)) {
          g.beginPath();
          g.roundRect(x, y, w, h, 6);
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
        g.fillText((m?.missing ? '⚠ ' : '') + clipName(c), x + 8, y + 18);
        g.fillStyle = 'rgba(244,240,255,0.6)';
        g.fillText(formatTime(clipDuration(c) / TICKS_PER_SECOND) + (c.speed !== 1 ? `  ${c.speed}×` : ''), x + 8, y + 35);
        g.restore();
        // Effekte: kleiner Stern oben rechts
        if (c.effects?.length) {
          g.fillStyle = '#ffe5bd';
          g.font = '11px "Segoe UI", sans-serif';
          g.fillText(`✦${c.effects.length}`, x + w - 24, y + 14);
        }
        // Übergang: Band über dem Schnitt
        if (c.transitionIn) {
          const tw = (c.transitionIn.duration / TICKS_PER_SECOND) * pxPerSec;
          g.fillStyle = 'rgba(255,229,189,0.35)';
          g.fillRect(x - tw / 2, y, tw, h);
          g.strokeStyle = '#ffe5bd';
          g.beginPath();
          g.moveTo(x - tw / 2, y + h);
          g.lineTo(x + tw / 2, y);
          g.stroke();
        }
        // Keyframe-Rauten (alle Eigenschaften)
        const times = new Set(Object.values(c.props ?? {}).flatMap((p) => (p.keyframes ?? []).map((k) => k.time)));
        g.fillStyle = '#ffe5bd';
        for (const kt of times) {
          const kx = xOf(c.start + (kt - c.sourceIn) / (c.speed ?? 1));
          if (kx < x - 1 || kx > x + w + 1) continue;
          g.beginPath();
          g.moveTo(kx, y + h - 10);
          g.lineTo(kx + 4, y + h - 6);
          g.lineTo(kx, y + h - 2);
          g.lineTo(kx - 4, y + h - 6);
          g.fill();
        }
        g.globalAlpha = 1;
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
      // Videospuren von unten zählen (V2 liegt über V1), Audiospuren von oben
      const n = tr.kind === 'video' ? tracks.slice(ti).filter((x) => x.kind === 'video').length : tracks.slice(0, ti + 1).filter((x) => x.kind === 'audio').length;
      g.fillText(`${tr.kind === 'video' ? 'V' : 'A'}${n}`, 18, y + TRACK_H / 2 + 4);
      if (tr.muted) {
        g.font = '12px "Segoe UI Emoji", sans-serif';
        g.fillText(tr.kind === 'video' ? '🚫' : '🔇', 16, y + TRACK_H / 2 + 20);
      }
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
    void [project, width, height, pxPerSec, scrollSec, selection.clips, drag, dropHint, playhead.position, overview.version, settings.proMode, Object.entries(clipJobs)];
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

  /** Blenden-Griff unter dem Zeiger? */
  function fadeHit(x: number, y: number): { clip: Clip; which: 'in' | 'out' } | null {
    const ti = trackAt(y);
    const tr = tracks[ti];
    if (!tr || x < HEADER_W) return null;
    const top = RULER_H + ti * TRACK_H + 4;
    if (y < top || y > top + 12) return null;
    for (const c of tr.clips) {
      const x0 = xOf(c.start);
      const x1 = xOf(clipEnd(c));
      if (x1 - x0 <= 36) continue;
      const gi = x0 + Math.max(((c.fadeIn ?? 0) / TICKS_PER_SECOND) * pxPerSec, 5);
      const go = x1 - Math.max(((c.fadeOut ?? 0) / TICKS_PER_SECOND) * pxPerSec, 5);
      if (Math.abs(x - gi) <= FADE_GRIP) return { clip: c, which: 'in' };
      if (Math.abs(x - go) <= FADE_GRIP) return { clip: c, which: 'out' };
    }
    return null;
  }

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

  function pos(e: PointerEvent | MouseEvent) {
    const r = canvas.getBoundingClientRect();
    return { x: e.clientX - r.left, y: e.clientY - r.top };
  }

  function onpointerdown(e: PointerEvent) {
    if (e.button !== 0) return; // Rechtsklick → Menü (oncontextmenu)
    const { x, y } = pos(e);
    canvas.setPointerCapture(e.pointerId);
    if (y < RULER_H) {
      drag = { kind: 'scrub' };
      seekTo(ticksAt(x));
      return;
    }
    const fh = fadeHit(x, y);
    if (fh) {
      selection.clips = [fh.clip.id];
      drag = { kind: fh.which === 'in' ? 'fade-in' : 'fade-out', clip: fh.clip, fadeIn: fh.clip.fadeIn ?? 0, fadeOut: fh.clip.fadeOut ?? 0 };
      return;
    }
    const h = hit(x, y);
    if (!h) {
      selection.clips = [];
      return;
    }
    if (e.shiftKey || e.ctrlKey) {
      selection.clips = selection.clips.includes(h.clip.id) ? selection.clips.filter((s) => s !== h.clip.id) : [...selection.clips, h.clip.id];
    } else if (!selection.clips.includes(h.clip.id)) {
      selection.clips = [h.clip.id];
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
      const fh = y >= RULER_H ? fadeHit(x, y) : null;
      const h = y >= RULER_H ? hit(x, y) : null;
      canvas.style.cursor = fh ? 'col-resize' : h?.edge ? 'ew-resize' : h ? 'grab' : 'default';
      canvas.title = fh ? t(fh.which === 'in' ? 'timeline.fadeInHint' : 'timeline.fadeOutHint') : '';
      return;
    }
    const at = ticksAt(x);
    if (drag.kind === 'scrub') {
      seekTo(at);
    } else if (drag.kind === 'fade-in' || drag.kind === 'fade-out') {
      const c = drag.clip;
      const dur = clipDuration(c);
      if (drag.kind === 'fade-in') drag.fadeIn = Math.round(Math.min(Math.max(0, at - c.start), dur - drag.fadeOut));
      else drag.fadeOut = Math.round(Math.min(Math.max(0, clipEnd(c) - at), dur - drag.fadeIn));
    } else if (drag.kind === 'move') {
      const len = clipDuration(drag.clip);
      const kind = tracks[drag.trackIndex].kind;
      const ti = trackAt(y);
      if (tracks[ti]?.kind === kind) drag.trackIndex = ti;
      drag.start = snapClip(at - drag.grabOffset, len, drag.clip.id);
      drag.moved = true;
    } else if (drag.kind === 'trim-l' || drag.kind === 'trim-r') {
      const c = drag.clip;
      const sp = c.speed ?? 1;
      const maxOut = isStill(c) ? Infinity : (media(c.mediaId)?.info.duration ?? c.sourceOut);
      const v = snap(at, c.id);
      if (drag.kind === 'trim-l') {
        // Start und Quell-In verschieben sich gemeinsam (Quellzeit läuft mit dem Tempo);
        // Grenzen: Quellanfang, Clipende − 1 Bild, 0
        const minStart = Math.max(0, c.start - c.sourceIn / sp);
        const s = Math.min(Math.max(v, minStart), clipEnd(c) - frameTicks);
        drag.start = s;
        drag.sourceIn = c.sourceIn + (s - c.start) * sp;
      } else {
        const end = Math.max(Math.min(v, c.start + (maxOut - c.sourceIn) / sp), c.start + frameTicks);
        drag.sourceOut = c.sourceIn + (end - c.start) * sp;
      }
    }
  }

  async function onpointerup() {
    const d = drag;
    drag = null;
    if (!d || d.kind === 'scrub') return;
    if (d.kind === 'fade-in' || d.kind === 'fade-out') {
      if (d.fadeIn !== (d.clip.fadeIn ?? 0) || d.fadeOut !== (d.clip.fadeOut ?? 0))
        await edit({ type: 'setFades', clipId: d.clip.id, fadeIn: d.fadeIn, fadeOut: d.fadeOut });
      return;
    }
    if (d.kind === 'move') {
      const track = tracks[d.trackIndex];
      if (d.moved && (d.start !== d.clip.start || !track.clips.some((c) => c.id === d.clip.id)))
        await edit({ type: 'moveClip', clipId: d.clip.id, trackId: track.id, start: Math.round(d.start) });
    } else if ((d.kind === 'trim-l' || d.kind === 'trim-r') && (d.start !== d.clip.start || d.sourceIn !== d.clip.sourceIn || d.sourceOut !== d.clip.sourceOut)) {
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

  /** Clip unter dem Mauszeiger und sein direkter Vorgänger. */
  function clipAt(x: number, y: number) {
    const h = hit(x, y);
    if (!h) return null;
    const tr = tracks[h.ti];
    const i = tr.clips.findIndex((c) => c.id === h.clip.id);
    const prev = i > 0 && Math.abs(clipEnd(tr.clips[i - 1]) - h.clip.start) <= 1 ? tr.clips[i - 1] : null;
    return { clip: h.clip, prev, ti: h.ti };
  }

  /** Effekt auf einen Clip, Übergang auf den Clip, an dessen Anfang er liegen soll. */
  export async function applyPlugin(p: PluginInfo, target?: { clip: Clip; prev: Clip | null }) {
    const sel = target ?? (() => {
      for (const tr of tracks) {
        const i = tr.clips.findIndex((c) => c.id === selection.clips[0]);
        if (i >= 0) return { clip: tr.clips[i], prev: i > 0 && Math.abs(clipEnd(tr.clips[i - 1]) - tr.clips[i].start) <= 1 ? tr.clips[i - 1] : null };
      }
      return null;
    })();
    if (!sel) return toast(t('plugins.selectClip'));
    const m = media(sel.clip.mediaId);
    if (p.kind === 'audio-effect') {
      if (sel.clip.generator || !m?.info.audio) return toast(t('plugins.noAudio'));
      await addEffect(sel.clip.id, p.id);
    } else if (p.kind === 'video-effect') {
      if (!sel.clip.generator && !m?.info.video) return toast(t('plugins.noVideo'));
      await addEffect(sel.clip.id, p.id);
    }
    else if (!sel.prev) toast(t('inspector.transitionNone'));
    else await setTransition(sel.clip, p.id, clipDuration(sel.prev));
    selection.clips = [sel.clip.id];
  }

  // ---------------------------------------------------------------- Ablegen (eigenes Ziehen)

  const GEN_LEN = 5 * TICKS_PER_SECOND;
  const isGenerator = (p: DragPayload) => p.kind === 'text' || (p.kind === 'plugin' && p.plugin.kind === 'generator');

  function local(cx: number, cy: number) {
    const r = canvas.getBoundingClientRect();
    return { x: cx - r.left, y: cy - r.top };
  }

  /** Wohin würde das Gezogene fallen? Setzt die Markierung und sagt, ob es hier geht. */
  function dragOver(p: DragPayload, cx: number, cy: number): boolean {
    const { x, y } = local(cx, cy);
    if (p.kind === 'media') {
      const pl = placement(p.id, y);
      dropHint = pl && pl.ti >= 0 ? { trackIndex: pl.ti, start: snapClip(ticksAt(x), pl.len, ''), len: pl.len } : null;
    } else if (isGenerator(p)) {
      const ti = trackAt(y);
      const vi = tracks[ti]?.kind === 'video' ? ti : tracks.findIndex((tr) => tr.kind === 'video');
      dropHint = { trackIndex: Math.max(0, vi), start: snapClip(ticksAt(x), GEN_LEN, ''), len: GEN_LEN };
    } else {
      const target = clipAt(x, y);
      dropHint = target ? { trackIndex: target.ti, start: target.clip.start, len: clipDuration(target.clip) } : null;
    }
    return dropHint !== null;
  }

  async function dropAt(p: DragPayload, cx: number, cy: number) {
    const hint = dropHint;
    dropHint = null;
    const { x, y } = local(cx, cy);
    if (p.kind === 'media') {
      if (hint) await placeMedia(p.id, hint.trackIndex, hint.start);
    } else if (isGenerator(p)) {
      if (!hint) return;
      const track = tracks[hint.trackIndex];
      const trackId = track?.kind === 'video' ? track.id : null;
      if (p.kind === 'text') await addTextPreset(p.preset, hint.start, trackId);
      else await addPluginGenerator(p.plugin.id, hint.start, trackId);
    } else if (p.kind === 'plugin') {
      const target = clipAt(x, y);
      if (target) await applyPlugin(p.plugin, target);
    }
  }

  /** Dateien aus dem Explorer, über der Timeline losgelassen: nacheinander ab der Stelle ablegen. */
  async function dropMedia(ids: string[], cx: number, cy: number) {
    let start: number | null = null;
    for (const id of ids) {
      if (!dragOver({ kind: 'media', id }, cx, cy) || !dropHint) continue;
      const hint: { trackIndex: number; start: number; len: number } = dropHint;
      dropHint = null;
      await placeMedia(id, hint.trackIndex, start ?? hint.start);
      start = (start ?? hint.start) + hint.len;
    }
  }

  $effect(() =>
    registerDropTarget({ el: () => wrap, over: dragOver, leave: () => (dropHint = null), drop: dropAt, dropMedia }),
  );

  /** Medium genau an `start` ablegen; ist die Spur dort belegt, auf eine freie oder neue Spur. */
  async function placeMedia(mediaId: string, trackIndex: number, start: number) {
    const tr = tracks[trackIndex];
    if (!tr) return;
    const before = new Set(tracks.flatMap((t) => t.clips.map((c) => c.id)));
    if (await edit({ type: 'placeMedia', mediaId, trackId: tr.id, start: Math.round(start) })) {
      const added = tracks.flatMap((t) => t.clips).filter((c) => !before.has(c.id)).map((c) => c.id);
      if (added.length) selection.clips = added;
    }
  }

  /** Doppelklick im Medienpool: ans Ende der passenden Spur. */
  export async function append(mediaId: string) {
    const p = placement(mediaId, -1);
    if (!p || p.ti < 0) return toast(t('timeline.noTrack'));
    await placeMedia(mediaId, p.ti, Math.max(0, ...tracks[p.ti].clips.map(clipEnd)));
  }

  /** Medium am Abspielkopf einfügen (belegt → freie oder neue Spur). */
  export async function insertAtPlayhead(mediaId: string) {
    const p = placement(mediaId, -1);
    if (!p || p.ti < 0) return toast(t('timeline.noTrack'));
    await placeMedia(mediaId, p.ti, Math.round(playhead.position * TICKS_PER_SECOND));
  }

  // ---------------------------------------------------------------- Bearbeiten

  const allClips = () => tracks.flatMap((tr) => tr.clips.map((clip) => ({ trackId: tr.id, clip })));
  const selected = () => allClips().filter((x) => selection.clips.includes(x.clip.id));
  const cloneClip = (c: Clip): Clip => JSON.parse(JSON.stringify(c));

  export function copy() {
    const items = selected();
    if (!items.length) return false;
    clipboard.items = items.map((x) => ({ trackId: x.trackId, clip: cloneClip(x.clip) }));
    toast(t('timeline.copied').replace('{n}', String(items.length)));
    return true;
  }

  export async function cut() {
    if (copy()) await remove(false);
  }

  /** Einfügen bei `at` (Standard: Abspielkopf); neue Clips werden ausgewählt. */
  export async function paste(at?: number, targetTrack?: string) {
    if (!clipboard.items.length) return toast(t('timeline.clipboardEmpty'));
    const before = new Set(allClips().map((x) => x.clip.id));
    const start = Math.round(at ?? playhead.position * TICKS_PER_SECOND);
    if (await edit({ type: 'pasteClips', items: clipboard.items, start, targetTrack: targetTrack ?? null })) {
      selection.clips = allClips().filter((x) => !before.has(x.clip.id)).map((x) => x.clip.id);
    }
  }

  /** Auswahl direkt hinter sich selbst kopieren. */
  export async function duplicate() {
    const items = selected();
    if (!items.length) return;
    const end = Math.max(...items.map((x) => clipEnd(x.clip)));
    const before = new Set(allClips().map((x) => x.clip.id));
    const copies = items.map((x) => ({ trackId: x.trackId, clip: cloneClip(x.clip) }));
    if (await edit({ type: 'pasteClips', items: copies, start: end + (Math.min(...items.map((x) => x.clip.start)) - Math.min(...items.map((x) => x.clip.start))), targetTrack: null })) {
      selection.clips = allClips().filter((x) => !before.has(x.clip.id)).map((x) => x.clip.id);
    }
  }

  export function selectAll() {
    selection.clips = allClips().map((x) => x.clip.id);
  }

  function setSpeedFor(ids: string[], speed: number) {
    return edit({ type: 'batch', edits: ids.map((clipId) => ({ type: 'setSpeed' as const, clipId, speed })) });
  }

  /** Ganze Timeline in die Breite einpassen. */
  export function fit() {
    const dur = project ? timelineDuration(project) / TICKS_PER_SECOND : 0;
    pxPerSec = dur > 0 ? Math.min(800, Math.max(4, (width - HEADER_W - 24) / dur)) : 60;
    scrollSec = 0;
  }

  const trackLabel = (ti: number) => {
    const tr = tracks[ti];
    const n = tr.kind === 'video' ? tracks.slice(ti).filter((x) => x.kind === 'video').length : tracks.slice(0, ti + 1).filter((x) => x.kind === 'audio').length;
    return `${tr.kind === 'video' ? 'V' : 'A'}${n}`;
  };

  function trackMenu(ti: number, at: number): (MenuItem | false)[] {
    const tr = tracks[ti];
    const sameKind = tracks.filter((x) => x.kind === tr.kind).length;
    return [
      !!tr.subtitles && { label: t('subs.edit'), icon: '💬', action: () => (subs.editorTrack = tr.id) },
      !!tr.subtitles && { label: t('subs.saveSrt'), icon: '💾', action: () => saveSrt(tr.id) },
      !!tr.subtitles && sep,
      { label: t('subs.create'), icon: '💬', action: () => openSubtitles() },
      clipboard.items.length > 0 && { label: t('menu.pasteHere'), icon: '📋', shortcut: '', action: () => paste(at, tr.id) },
      { label: t('menu.selectAll'), shortcut: 'Strg+A', action: selectAll },
      sep,
      (settings.proMode || tr.muted) && { label: tr.kind === 'video' ? t('menu.hideTrack') : t('menu.muteTrack'), checked: tr.muted, icon: tr.kind === 'video' ? '👁' : '🔇',
        action: () => edit({ type: 'setTrackMuted', trackId: tr.id, muted: !tr.muted }) },
      { label: t('menu.removeTrack').replace('{name}', trackLabel(ti)), danger: true, disabled: tr.clips.length > 0 || sameKind <= 1,
        action: () => edit({ type: 'removeTrack', trackId: tr.id }) },
      sep,
      { label: t('timeline.addVideo'), action: () => addTrack('video') },
      { label: t('timeline.addAudio'), action: () => addTrack('audio') },
      { label: t('timeline.removeEmpty'), action: removeEmptyTracks },
    ];
  }

  function clipMenu(c: Clip, ti: number): (MenuItem | false)[] {
    const ids = selection.clips.includes(c.id) ? selection.clips : [c.id];
    const sel = tracks.flatMap((tr) => tr.clips).filter((x) => ids.includes(x.id));
    const many = ids.length > 1;
    const m = media(c.mediaId);
    const at = playhead.position * TICKS_PER_SECOND;
    const canSplit = tracks.flatMap((tr) => tr.clips).some((x) => ids.includes(x.id) && x.start < at && at < clipEnd(x));
    const fx = c.effects?.length ?? 0;
    const speeds = [0.25, 0.5, 0.75, 1, 1.5, 2, 4];
    return [
      { label: t('edit.split'), icon: '✂', shortcut: 'S', disabled: !canSplit, action: split },
      { label: t('menu.duplicate'), icon: '⧉', shortcut: 'Strg+D', action: duplicate },
      sep,
      { label: t('menu.cut'), shortcut: 'Strg+X', action: cut },
      { label: t('menu.copy'), shortcut: 'Strg+C', action: copy },
      { label: t('menu.paste'), shortcut: 'Strg+V', disabled: !clipboard.items.length, action: () => paste() },
      sep,
      {
        label: t('auto.menu'),
        icon: '✨',
        submenu: ([
          sel.some((x) => clipHasAudio(x)) && { label: t('auto.duck'), action: () => (settings.proMode ? (autoUi.duckIds = sel.filter(clipHasAudio).map((x) => x.id)) : duckMusic(sel.filter(clipHasAudio).map((x) => x.id))) },
          sel.some((x) => clipHasAudio(x)) && { label: t('auto.loudness'), action: () => matchLoudness(sel.filter(clipHasAudio).map((x) => x.id)) },
          sel.some((x) => clipHasVideo(x)) && { label: t('auto.fill'), action: () => fillFrame(sel.map((x) => x.id)) },
          sel.some((x) => clipHasVideo(x)) && { label: t('auto.blur'), action: () => blurBackground(sel.map((x) => x.id)) },
        ] as (MenuItem | false)[]).filter((x): x is MenuItem => !!x),
        disabled: !sel.some((x) => clipHasAudio(x) || clipHasVideo(x)),
      },
      sel.some((x) => clipHasAudio(x)) && { label: t('subs.createFromClips'), icon: '💬', action: () => openSubtitles(sel.filter(clipHasAudio).map((x) => x.id)) },
      { label: t('inspector.speed'), icon: '⏱', submenu: speeds.map((sp) => ({ label: `${sp}×`, checked: !many && c.speed === sp, action: () => setSpeedFor(ids, sp) })) },
      !many && (!!c.generator || !!m?.info.video) && { label: t('menu.crop'), icon: '✂', action: () => (preview.cropClip = c.id) },
      !many && !c.hold && !c.generator && !!m?.info.video && !m.info.video.still && at > c.start && at < clipEnd(c) &&
        { label: t('menu.freeze'), icon: '❄', action: () => edit({ type: 'insertFreezeFrame', clipId: c.id, at: Math.round(at), duration: 2 * TICKS_PER_SECOND }) },
      !many && !c.hold && !c.generator && !!m && !m.info.video?.still &&
        { label: t('menu.reverse'), icon: '⏪', checked: !!c.reversedFrom, disabled: c.id in clipJobs, action: () => toggleReverse(c.id, !!c.reversedFrom) },
      !many && fx > 0 && { label: t('menu.removeEffects').replace('{n}', String(fx)), icon: '✦',
        action: () => edit({ type: 'batch', edits: (c.effects ?? []).map((e) => ({ type: 'removeEffect' as const, clipId: c.id, effectId: e.id })) }) },
      !many && !!c.transitionIn && { label: t('menu.removeTransition'), icon: '⇄', action: () => edit({ type: 'removeTransition', clipId: c.id }) },
      !many && !!m && !m.missing && { label: t('menu.reveal'), icon: '📁', action: () => revealItemInDir(m.path) },
      sep,
      { label: many ? t('menu.deleteN').replace('{n}', String(ids.length)) : t('menu.delete'), icon: '🗑', shortcut: 'Entf', danger: true, action: () => remove(false) },
      { label: t('menu.rippleDelete'), shortcut: 'Umschalt+Entf', danger: true, action: () => remove(true) },
      sep,
      { label: t('menu.trackSubmenu').replace('{name}', trackLabel(ti)), submenu: trackMenu(ti, c.start).filter((x): x is MenuItem => !!x) },
    ];
  }

  function oncontextmenu(e: MouseEvent) {
    const { x, y } = pos(e);
    if (y < RULER_H) {
      const at = ticksAt(x);
      return openMenu(e, [
        { label: t('menu.playheadHere'), icon: '▾', action: () => seekTo(at) },
        sep,
        { label: t('menu.fit'), action: fit },
        { label: t('menu.zoomIn'), shortcut: '+', action: () => zoom(1.25) },
        { label: t('menu.zoomOut'), shortcut: '−', action: () => zoom(0.8) },
      ]);
    }
    const ti = trackAt(y);
    if (!tracks[ti]) return openMenu(e, [{ label: t('timeline.addVideo'), action: () => addTrack('video') }, { label: t('timeline.addAudio'), action: () => addTrack('audio') }]);
    const h = x >= HEADER_W ? hit(x, y) : null;
    if (h) {
      if (!selection.clips.includes(h.clip.id)) selection.clips = [h.clip.id];
      return openMenu(e, clipMenu(h.clip, h.ti));
    }
    openMenu(e, trackMenu(ti, x >= HEADER_W ? snap(ticksAt(x), null) : Math.round(playhead.position * TICKS_PER_SECOND)));
  }

  // ---------------------------------------------------------------- Tastatur

  function clipsAtPlayhead(): Clip[] {
    const at = playhead.position * TICKS_PER_SECOND;
    const sel = tracks.flatMap((tr) => tr.clips).filter((c) => selection.clips.includes(c.id));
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
    if (!selection.clips.length) return;
    if (await edit({ type: 'deleteClips', clipIds: selection.clips, ripple })) selection.clips = [];
  }

  export function step(frames: number) {
    seekTo(Math.max(0, playhead.position * TICKS_PER_SECOND + frames * frameTicks));
  }

  /** Abspielkopf an Anfang oder Ende der Timeline. */
  export function jump(where: 'start' | 'end') {
    seekTo(where === 'start' || !project ? 0 : timelineDuration(project));
  }

  export function zoom(factor: number) {
    pxPerSec = Math.min(800, Math.max(4, pxPerSec * factor));
  }

  // Ausgewählte Clips, die es nach Rückgängig nicht mehr gibt, abwählen
  $effect(() => {
    const ids = new Set(tracks.flatMap((tr) => tr.clips.map((c) => c.id)));
    if (selection.clips.some((s) => !ids.has(s))) selection.clips = selection.clips.filter((s) => ids.has(s));
  });

  export function addTrack(kind: Track['kind']) {
    return edit({ type: 'addTrack', kind });
  }

  /** Entfernt alle leeren Spuren (je Art bleibt mindestens eine). */
  export function removeEmptyTracks() {
    const edits = [];
    for (const kind of ['video', 'audio'] as const) {
      const ofKind = tracks.filter((tr) => tr.kind === kind);
      let left = ofKind.length;
      for (const tr of ofKind) if (!tr.clips.length && left > 1) {
        edits.push({ type: 'removeTrack' as const, trackId: tr.id });
        left--;
      }
    }
    if (edits.length) return edit({ type: 'batch', edits });
  }
</script>

<div class="tl">
<div class="bar">
  <button onclick={() => addTrack('video')}>{t('timeline.addVideo')}</button>
  <button onclick={() => addTrack('audio')}>{t('timeline.addAudio')}</button>
  <button onclick={removeEmptyTracks}>{t('timeline.removeEmpty')}</button>
  {#if settings.proMode}
    <button class:on={snapOn} aria-pressed={snapOn} title={t('timeline.snap')} onclick={() => (snapOn = !snapOn)}>🧲 {t('timeline.snap')}</button>
  {/if}
  <span class="spacer"></span>
  <button onclick={() => zoom(0.8)} aria-label="Zoom −">−</button>
  <button onclick={() => zoom(1.25)} aria-label="Zoom +">+</button>
</div>
<div class="timeline" bind:this={wrap}>
  <canvas
    bind:this={canvas}
    aria-label={t('timeline.label')}
    style="width:{width}px;height:{height}px"
    {onpointerdown}
    {onpointermove}
    {onpointerup}
    {onwheel}
    {oncontextmenu}
  ></canvas>
  {#if tracks.every((tr) => tr.clips.length === 0)}
    <p class="hint">{t('timeline.empty')}</p>
  {/if}
</div>
</div>

<style>
  .bar { display: flex; gap: 6px; padding: 6px 10px; border-top: 1px solid var(--border); background: var(--panel); }
  .bar button { padding: 3px 10px; font-size: 12px; }
  .spacer { flex: 1; }
  .bar .on { border-color: var(--accent); color: var(--accent); }
  .timeline { position: relative; max-height: 40vh; overflow-y: auto !important; border-top: 1px solid var(--border); overflow: hidden; background: #16121f; }
  canvas { display: block; touch-action: none; }
  .hint { position: absolute; left: 72px; top: 52px; margin: 0; color: var(--muted); font-size: 13px; pointer-events: none; }
</style>
