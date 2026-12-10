// Automatik: Format anpassen, Lautstärke angleichen, Musik bei Sprache leiser.
// Alles erzeugt normale, bearbeitbare Clips/Keyframes und ist ein Rückgängig-Schritt.
import { invoke } from '@tauri-apps/api/core';
import { TICKS_PER_SECOND, clipDuration, clipEnd, type Clip, type Edit, type Keyframe, type Project } from './api';
import { edit, editor, toast } from './store.svelte';
import { pluginById } from './plugins.svelte';
import { PEAKS_PER_SECOND, loadWave } from './overview.svelte';
import { t } from './i18n/index.svelte';

const T = TICKS_PER_SECOND;

/** Offene Automatik-Dialoge */
export const autoUi = $state<{ adapt: boolean; duckIds: string[] | null }>({ adapt: false, duckIds: null });
const project = () => editor.view?.project ?? null;
const allClips = (p: Project) => p.timeline.tracks.flatMap((tr) => tr.clips.map((clip) => ({ track: tr, clip })));
const mediaOf = (p: Project, c: Clip) => p.media.find((m) => m.id === c.mediaId);

/** Größe, bei der ein Bild die Leinwand ganz bedeckt (1 = eingepasst). */
export function fillScale(p: Project, c: Clip): number {
  const v = mediaOf(p, c)?.info.video;
  if (!v) return 1;
  const fit = Math.min(p.settings.width / v.width, p.settings.height / v.height);
  return Math.max(p.settings.width / (v.width * fit), p.settings.height / (v.height * fit));
}

const constant = (value: number) => ({ value, keyframes: [] as Keyframe[] });

/** Videoclips (Medien mit Bild), wahlweise nur die angegebenen. */
function visualClips(p: Project, ids?: string[]) {
  return allClips(p).filter(({ track, clip }) => track.kind === 'video' && !clip.generator && !!mediaOf(p, clip)?.info.video && (!ids || ids.includes(clip.id)));
}

// ---------------------------------------------------------------- Format anpassen

/** „Füllen“: Bild vergrößern und mittig beschneiden, bis die Leinwand bedeckt ist. */
export async function fillFrame(ids?: string[]) {
  const p = project();
  if (!p) return;
  const edits: Edit[] = visualClips(p, ids).map(({ clip }) => ({
    type: 'batch',
    edits: [
      { type: 'setKeyframes', clipId: clip.id, param: 'x', value: 0, keyframes: [] },
      { type: 'setKeyframes', clipId: clip.id, param: 'y', value: 0, keyframes: [] },
      { type: 'setKeyframes', clipId: clip.id, param: 'scale', value: fillScale(p, clip), keyframes: [] },
    ],
  }));
  if (edits.length) await edit({ type: 'batch', edits });
}

/** „Einpassen mit unscharfem Hintergrund“: Bild ganz sichtbar, dahinter dieselbe Aufnahme groß und weich. */
export async function blurBackground(ids?: string[]) {
  const p = project();
  if (!p) return;
  const clips = visualClips(p, ids);
  if (!clips.length) return;
  const blur = pluginById('meldori.gaussian-blur');
  if (!blur) return toast(t('auto.noBlur'));
  // Vordergrund: Kopien auf neuen Spuren darüber, eingepasst und unverändert sonst
  const items = clips.map(({ track, clip }) => {
    const copy: Clip = JSON.parse(JSON.stringify(clip));
    copy.props.x = constant(0);
    copy.props.y = constant(0);
    copy.props.scale = constant(1);
    return { trackId: track.id, clip: copy };
  });
  const start = Math.min(...clips.map((c) => c.clip.start));
  const edits: Edit[] = [];
  // Hintergrund: Originale füllen die Leinwand, weichgezeichnet und stumm (Ton kommt vom Vordergrund)
  for (const { clip } of clips) {
    edits.push(
      { type: 'setKeyframes', clipId: clip.id, param: 'x', value: 0, keyframes: [] },
      { type: 'setKeyframes', clipId: clip.id, param: 'y', value: 0, keyframes: [] },
      { type: 'setKeyframes', clipId: clip.id, param: 'scale', value: fillScale(p, clip) * 1.05, keyframes: [] },
      { type: 'setKeyframes', clipId: clip.id, param: 'volume', value: 0, keyframes: [] },
      { type: 'addEffect', clipId: clip.id, pluginId: blur.id, pluginVersion: blur.version, params: { ...blur.defaults, radius: [40] }, index: null },
    );
  }
  // Kopien zuletzt einfügen: so heißt der Rückgängig-Schritt „Automatik“
  edits.push({ type: 'pasteClips', items, start, targetTrack: null });
  await edit({ type: 'batch', edits });
}

// ---------------------------------------------------------------- Lautstärke angleichen

/** Clips gleich laut machen (auf den mittleren Wert); ein einzelner Clip auf −16 LUFS. */
export async function matchLoudness(ids: string[]) {
  const p = project();
  if (!p) return;
  const measured = await invoke<{ clipId: string; lufs: number | null }[]>('clips_loudness', { clipIds: ids });
  const ok = measured.filter((m) => m.lufs !== null) as { clipId: string; lufs: number }[];
  if (!ok.length) return toast(t('auto.noSound'));
  const sorted = ok.map((m) => m.lufs).sort((a, b) => a - b);
  const target = ok.length === 1 ? -16 : sorted[Math.floor(sorted.length / 2)];
  const edits: Edit[] = [];
  for (const m of ok) {
    const clip = allClips(p).find((x) => x.clip.id === m.clipId)?.clip;
    if (!clip) continue;
    const want = Math.min(2, Math.max(0, 10 ** ((target - m.lufs) / 20)));
    const vol = clip.props.volume;
    const factor = want / Math.max(1e-6, vol.value || 1);
    edits.push({
      type: 'setKeyframes',
      clipId: clip.id,
      param: 'volume',
      value: want,
      keyframes: (vol.keyframes ?? []).map((k) => ({ ...k, value: Math.min(2, k.value * factor) })),
    });
  }
  await edit({ type: 'batch', edits });
  toast(t('auto.matched').replace('{n}', String(edits.length)));
}

// ---------------------------------------------------------------- Musik bei Sprache leiser

export interface DuckOptions {
  /** wie viel leiser (dB) */
  amount: number;
  /** Schwelle 0–255 im Wellenform-Maßstab (Wurzel) – kleiner = empfindlicher */
  threshold: number;
  attack: number;
  release: number;
}
export const DUCK_DEFAULTS: DuckOptions = { amount: 12, threshold: 60, attack: 0.25, release: 0.6 };

/** Setzt Lautstärke-Keyframes auf den Musik-Clips: leiser, wo in anderen Clips gesprochen wird. */
export async function duckMusic(musicIds: string[], o: DuckOptions = DUCK_DEFAULTS) {
  const p = project();
  if (!p) return;
  const music = allClips(p).filter((x) => musicIds.includes(x.clip.id));
  const voices = allClips(p).filter(
    (x) => !musicIds.includes(x.clip.id) && !x.track.muted && !x.clip.hold && !!mediaOf(p, x.clip)?.info.audio && (x.clip.props.volume?.value ?? 1) > 0,
  );
  const waves = new Map<string, Uint8Array | null>();
  for (const v of voices) {
    const m = mediaOf(p, v.clip)!;
    if (!waves.has(m.id)) waves.set(m.id, await loadWave(m));
  }
  const STEP = 0.05; // Sekunden
  const edits: Edit[] = [];
  let regionsTotal = 0;
  for (const { clip: mc } of music) {
    const s0 = mc.start / T;
    const s1 = clipEnd(mc) / T;
    // Sprache je Zeitschritt
    const active: boolean[] = [];
    for (let tt = s0; tt < s1; tt += STEP) {
      let loud = false;
      for (const v of voices) {
        const c = v.clip;
        if (tt * T < c.start || tt * T >= clipEnd(c)) continue;
        const w = waves.get(c.mediaId);
        if (!w) continue;
        const src = (c.sourceIn + (tt * T - c.start) * (c.speed ?? 1)) / T;
        const i = Math.floor(src * PEAKS_PER_SECOND);
        let peak = 0;
        for (let k = i; k < i + STEP * PEAKS_PER_SECOND && k < w.length; k++) peak = Math.max(peak, w[k]);
        if (peak > o.threshold) {
          loud = true;
          break;
        }
      }
      active.push(loud);
    }
    // Bereiche bilden: kurze Pausen (< 0,4 s) überbrücken, kurze Ausreißer (< 0,15 s) ignorieren
    const regions: [number, number][] = [];
    let i = 0;
    while (i < active.length) {
      if (!active[i]) {
        i++;
        continue;
      }
      let j = i;
      while (j < active.length && (active[j] || active.slice(j, j + Math.round(0.4 / STEP)).some(Boolean))) j++;
      if ((j - i) * STEP >= 0.15) regions.push([s0 + i * STEP, s0 + j * STEP]);
      i = j + 1;
    }
    regionsTotal += regions.length;
    const base = mc.props.volume?.value ?? 1;
    const low = base * 10 ** (-o.amount / 20);
    const toSrc = (sec: number) => Math.round(mc.sourceIn + (sec * T - mc.start) * (mc.speed ?? 1));
    const kfs: Keyframe[] = [];
    const add = (sec: number, value: number) => {
      const clamped = Math.min(s1, Math.max(s0, sec));
      kfs.push({ time: toSrc(clamped), value, easing: 'easeInOut' });
    };
    for (const [a, b] of regions) {
      add(a - o.attack, base);
      add(a, low);
      add(b, low);
      add(b + o.release, base);
    }
    // Überlappende Rampen sauber halten: gleiche Zeiten zusammenfassen, Reihenfolge sichern
    kfs.sort((x, y) => x.time - y.time);
    const clean: Keyframe[] = [];
    for (const k of kfs) {
      const last = clean[clean.length - 1];
      if (last && k.time - last.time < (0.05 * T)) last.value = Math.min(last.value, k.value);
      else clean.push(k);
    }
    edits.push({ type: 'setKeyframes', clipId: mc.id, param: 'volume', value: base, keyframes: clean });
  }
  if (edits.length) await edit({ type: 'batch', edits });
  toast(regionsTotal ? t('auto.ducked').replace('{n}', String(regionsTotal)) : t('auto.noSpeech'));
  return regionsTotal;
}

/** Nützlich für Menüs: hat der Clip Ton bzw. Bild? */
export function clipHasAudio(c: Clip) {
  const p = project();
  return !!p && !c.generator && !c.hold && !!mediaOf(p, c)?.info.audio;
}
export function clipHasVideo(c: Clip) {
  const p = project();
  return !!p && !c.generator && !!mediaOf(p, c)?.info.video;
}
export { clipDuration };
