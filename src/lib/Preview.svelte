<script lang="ts">
  import { formatTime, playerFrame, playerPause, playerPlay, playerSeek } from './api';
  import { t } from './i18n/index.svelte';

  let { duration, ready }: { duration: number; ready: boolean } = $props();

  let canvas: HTMLCanvasElement;
  let position = $state(0);
  let playing = $state(false);
  let scrubbing = $state(false);
  let fps = $state(0);

  // Bildschleife: holt pro Animationsbild Position und ggf. ein neues Bild.
  $effect(() => {
    if (!ready) return;
    const ctx = canvas.getContext('2d')!;
    let alive = true;
    let frames = 0;
    let since = performance.now();
    const loop = async () => {
      if (!alive) return;
      try {
        const f = await playerFrame();
        if (!scrubbing) position = f.position;
        playing = f.playing;
        if (f.image) {
          if (canvas.width !== f.image.width || canvas.height !== f.image.height) {
            canvas.width = f.image.width;
            canvas.height = f.image.height;
          }
          ctx.putImageData(f.image, 0, 0);
          frames++;
        }
      } catch (e) {
        console.error(e);
      }
      const now = performance.now();
      if (now - since >= 1000) {
        fps = playing ? Math.round((frames * 1000) / (now - since)) : 0;
        frames = 0;
        since = now;
      }
      requestAnimationFrame(loop);
    };
    requestAnimationFrame(loop);
    return () => (alive = false);
  });

  function toggle() {
    if (!ready) return;
    if (playing) playerPause();
    else playerPlay();
    playing = !playing;
  }

  // Suchen beim Ziehen: höchstens eine Anfrage gleichzeitig, die neueste gewinnt.
  let seekBusy = false;
  let seekNext: number | null = null;
  async function seek(s: number) {
    position = s;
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

  function onkey(e: KeyboardEvent) {
    if ((e.target as HTMLElement).closest('input, textarea')) return;
    if (e.code === 'Space') {
      e.preventDefault();
      toggle();
    }
  }
</script>

<svelte:window onkeydown={onkey} />

<section>
  <div class="stage">
    <canvas bind:this={canvas} width="960" height="540" class:hidden={!ready}></canvas>
    {#if !ready}<p class="hint">{t('preview.empty')}</p>{/if}
    {#if fps > 0}<span class="fps">{fps} fps</span>{/if}
  </div>
  <div class="controls">
    <button class="play" onclick={toggle} disabled={!ready} aria-label={playing ? t('preview.pause') : t('preview.play')}>
      {playing ? '❚❚' : '▶'}
    </button>
    <span class="time">{formatTime(position)} / {formatTime(duration)}</span>
    <input
      type="range" min="0" max={duration || 1} step="0.001" value={position} disabled={!ready}
      onpointerdown={() => (scrubbing = true)}
      onpointerup={() => (scrubbing = false)}
      oninput={(e) => seek(Number((e.target as HTMLInputElement).value))}
    />
  </div>
</section>

<style>
  section { display: flex; flex-direction: column; min-width: 0; min-height: 0; }
  .stage { flex: 1; min-height: 0; display: grid; place-items: center; background: #0d0b16; position: relative; padding: 16px; }
  canvas { max-width: 100%; max-height: 100%; aspect-ratio: auto; background: #000; border-radius: 6px; }
  canvas.hidden { display: none; }
  .hint { color: var(--muted); }
  .fps { position: absolute; top: 10px; right: 12px; font: 12px Consolas, monospace; color: var(--muted); }
  .controls { display: flex; align-items: center; gap: 14px; padding: 12px 16px; border-top: 1px solid var(--border); background: var(--panel); }
  .play { width: 40px; height: 40px; border-radius: 50%; border: none; background: var(--accent); color: var(--bg); font-size: 14px; cursor: pointer; }
  .play:disabled { opacity: 0.4; cursor: default; }
  .time { font: 13px Consolas, monospace; color: var(--muted); white-space: nowrap; }
  input[type='range'] { flex: 1; accent-color: var(--accent); }
</style>
