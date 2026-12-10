<script lang="ts">
  import { exportFramePng, formatTime, playerFrame, playerPause, playerPlay, playerSeek } from './api';
  import { editor, playhead, toast } from './store.svelte';
  import { openMenu, sep } from './menu.svelte';
  import { saveSettings, settings, type PreviewQuality } from './settings.svelte';
  import { save } from '@tauri-apps/plugin-dialog';
  import PreviewHandles from './PreviewHandles.svelte';
  import { invoke } from '@tauri-apps/api/core';
  import { preview } from './previewtools.svelte';
  import { edit, selection } from './store.svelte';
  import { TICKS_PER_SECOND, type Edit } from './api';

  async function savePng() {
    const name = editor.view?.file?.split(/[\\/]/).pop()?.replace(/\.meld$/i, '') ?? 'Meldori';
    const path = await save({ defaultPath: `${name}.png`, filters: [{ name: 'PNG', extensions: ['png'] }] });
    if (!path) return;
    try {
      await exportFramePng(path, playhead.position, 1080);
      toast(t('export.pngSaved'));
    } catch (e) {
      toast(String(e));
    }
  }

  /** Zeitcode hh:mm:ss:bb (Bilder) für den Profi-Modus. */
  function timecode(sec: number) {
    const fr = editor.view?.project.settings.frameRate;
    const fps = fr ? fr.num / fr.den : 30;
    const total = Math.round(sec * fps);
    const f = total % Math.round(fps);
    const s = Math.floor(total / Math.round(fps));
    const pad = (n: number) => String(n).padStart(2, '0');
    return `${pad(Math.floor(s / 3600))}:${pad(Math.floor(s / 60) % 60)}:${pad(s % 60)}:${pad(f)}`;
  }

  /** Clip-Befehle für die Auswahl (Rechtsklick ins Bild). */
  function clipItems() {
    const id = selection.clips.length === 1 ? selection.clips[0] : null;
    const clip = id ? editor.view?.project.timeline.tracks.flatMap((tr) => tr.clips).find((c) => c.id === id) : null;
    if (!clip) return [];
    const at = Math.round(playhead.position * TICKS_PER_SECOND);
    const set = (pairs: [string, number][]): Edit => ({ type: 'batch', edits: pairs.map(([param, value]) => ({ type: 'setParam' as const, clipId: clip.id, param: param as never, value, at })) });
    return [
      { label: t('menu.crop'), icon: '✂', action: () => (preview.cropClip = clip.id) },
      { label: t('menu.fill'), icon: '⤢', action: () => fillScale(clip.id).then((s) => { if (s) edit(set([['x', 0], ['y', 0], ['scale', s]])); }) },
      { label: t('menu.fit'), icon: '⊡', action: () => edit(set([['x', 0], ['y', 0], ['scale', 1]])) },
      { label: t('menu.resetTransform'), icon: '↺', action: () => edit(set([['x', 0], ['y', 0], ['scale', 1], ['rotation', 0], ['cropLeft', 0], ['cropRight', 0], ['cropTop', 0], ['cropBottom', 0]])) },
      sep,
    ];
  }

  /** Größe, bei der der Clip die Leinwand ganz bedeckt (Bild wird zuerst eingepasst, Größe 1). */
  async function fillScale(id: string): Promise<number | null> {
    const p = editor.view?.project;
    const clip = p?.timeline.tracks.flatMap((tr) => tr.clips).find((c) => c.id === id);
    if (!p || !clip) return null;
    const v = p.media.find((m) => m.id === clip.mediaId)?.info.video;
    if (!v) return 1; // Generatoren und Texte sind leinwandgroß
    const fit = Math.min(p.settings.width / v.width, p.settings.height / v.height);
    return Math.max(p.settings.width / (v.width * fit), p.settings.height / (v.height * fit));
  }

  function stageMenu(e: MouseEvent) {
    const qs: PreviewQuality[] = ['full', 'half', 'quarter'];
    openMenu(e, [
      ...clipItems(),
      { label: playhead.playing ? t('preview.pause') : t('preview.play'), icon: playhead.playing ? '❚❚' : '▶', shortcut: 'Leertaste', disabled: empty, action: toggle },
      { label: t('menu.savePng'), icon: '🖼', disabled: empty, action: savePng },
      sep,
      { label: t('settings.preview'), submenu: qs.map((q) => ({ label: t(`settings.preview.${q}`), checked: settings.previewQuality === q, action: () => saveSettings({ previewQuality: q }) })) },
    ]);
  }
  import { t } from './i18n/index.svelte';

  let { duration }: { duration: number } = $props();

  let canvas = $state<HTMLCanvasElement>();
  let scrubbing = $state(false);
  let fps = $state(0);
  const empty = $derived(duration <= 0);

  // Bildschleife: holt pro Animationsbild Position und ggf. ein neues Bild.
  $effect(() => {
    const cv = canvas;
    if (!cv) return;
    const ctx = cv.getContext('2d')!;
    let alive = true;
    let frames = 0;
    let since = performance.now();
    const loop = async () => {
      if (!alive) return;
      try {
        const f = await playerFrame();
        if (!scrubbing) playhead.position = f.position;
        playhead.playing = f.playing;
        if (f.image) {
          if (cv.width !== f.image.width || cv.height !== f.image.height) {
            cv.width = f.image.width;
            cv.height = f.image.height;
          }
          ctx.putImageData(f.image, 0, 0);
          frames++;
        }
      } catch (e) {
        console.error(e);
      }
      const now = performance.now();
      if (now - since >= 1000) {
        fps = playhead.playing ? Math.round((frames * 1000) / (now - since)) : 0;
        frames = 0;
        since = now;
      }
      requestAnimationFrame(loop);
    };
    requestAnimationFrame(loop);
    return () => (alive = false);
  });

  export function toggle() {
    if (empty) return;
    if (playhead.playing) playerPause();
    else playerPlay();
    playhead.playing = !playhead.playing;
  }

  // Suchen beim Ziehen: höchstens eine Anfrage gleichzeitig, die neueste gewinnt.
  let seekBusy = false;
  let seekNext: number | null = null;
  async function seek(s: number) {
    playhead.position = s;
    seekNext = s;
    if (seekBusy) return;
    seekBusy = true;
    while (seekNext !== null) {
      const target = seekNext;
      seekNext = null;
      await playerSeek(target);
    }
    seekBusy = false;
  }
</script>

<section>
  <div class="stage" role="presentation" oncontextmenu={stageMenu}>
    <canvas bind:this={canvas} width="960" height="540" aria-label={t('preview.label')}></canvas>
    {#if !empty && canvas}<PreviewHandles {canvas} />{/if}
    {#if empty}<p class="hint">{t('preview.empty')}</p>{/if}
    {#if fps > 0}<span class="fps">{fps} fps</span>{/if}
  </div>
  <div class="controls">
    <button class="play" onclick={toggle} disabled={empty} aria-label={playhead.playing ? t('preview.pause') : t('preview.play')}>
      {playhead.playing ? '❚❚' : '▶'}
    </button>
    <span class="time">{settings.proMode ? timecode(playhead.position) : formatTime(playhead.position)} / {settings.proMode ? timecode(duration) : formatTime(duration)}</span>
    <input
      type="range" min="0" max={duration || 1} step="0.001" value={playhead.position} disabled={empty}
      onpointerdown={() => (scrubbing = true)}
      onpointerup={() => (scrubbing = false)}
      oninput={(e) => seek(Number((e.target as HTMLInputElement).value))}
    />
  </div>
</section>

<style>
  section { display: flex; flex-direction: column; min-width: 0; min-height: 0; }
  .stage { flex: 1; min-height: 0; display: grid; grid-template: minmax(0, 1fr) / minmax(0, 1fr); place-items: center; background: #0d0b16; position: relative; padding: 12px; overflow: hidden; }
  canvas { max-width: 100%; max-height: 100%; background: #000; border-radius: 6px; grid-area: 1 / 1; }
  .hint { grid-area: 1 / 1; color: var(--muted); z-index: 1; }
  .fps { position: absolute; top: 10px; right: 12px; font: 12px Consolas, monospace; color: var(--muted); }
  .controls { display: flex; align-items: center; gap: 14px; padding: 10px 16px; border-top: 1px solid var(--border); background: var(--panel); }
  .play { width: 38px; height: 38px; border-radius: 50%; border: none; background: var(--accent); color: var(--bg); font-size: 14px; padding: 0; }
  .time { font: 13px Consolas, monospace; color: var(--muted); white-space: nowrap; }
  input[type='range'] { flex: 1; accent-color: var(--accent); }
</style>
