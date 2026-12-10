// Ziehen innerhalb der App (Medien, Effekte, Übergänge, Texte) – mit Zeigerereignissen statt
// HTML5-Drag & Drop. Grund: Tauri fängt unter Windows Drag & Drop ab, damit Dateien aus dem
// Explorer ankommen; dabei kommen HTML5-Drops innerhalb der Seite nicht zuverlässig an.
import type { PluginInfo } from './api';
import type { TextPreset } from './text.svelte';

export type DragPayload =
  | { kind: 'media'; id: string }
  | { kind: 'plugin'; plugin: PluginInfo }
  | { kind: 'text'; preset: TextPreset };

export interface DropTarget {
  el: () => HTMLElement | undefined;
  /** Zeiger über dem Ziel (Fensterkoordinaten). Gibt zurück, ob hier abgelegt werden kann. */
  over: (p: DragPayload, x: number, y: number) => boolean;
  leave: () => void;
  drop: (p: DragPayload, x: number, y: number) => unknown;
  /** Dateien aus dem Explorer (bereits importiert) an dieser Stelle ablegen. */
  dropMedia?: (ids: string[], x: number, y: number) => unknown;
}

export const dnd = $state<{ active: boolean; payload: DragPayload | null; label: string; icon: string; x: number; y: number; accepted: boolean }>({
  active: false,
  payload: null,
  label: '',
  icon: '',
  x: 0,
  y: 0,
  accepted: false,
});

const targets = new Set<DropTarget>();

export function registerDropTarget(t: DropTarget) {
  targets.add(t);
  return () => targets.delete(t);
}

/** Ziel unter einem Punkt (Fensterkoordinaten). */
export function targetAt(x: number, y: number): DropTarget | undefined {
  const el = document.elementFromPoint(x, y);
  return [...targets].find((t) => {
    const root = t.el();
    return !!root && !!el && root.contains(el);
  });
}

const THRESHOLD = 5;

/** Auf `pointerdown` eines ziehbaren Elements aufrufen. */
export function startDrag(e: PointerEvent, payload: DragPayload, label: string, icon = '') {
  if (e.button !== 0) return;
  const [sx, sy] = [e.clientX, e.clientY];
  let current: DropTarget | undefined;

  const move = (ev: PointerEvent) => {
    if (!dnd.active) {
      if (Math.hypot(ev.clientX - sx, ev.clientY - sy) < THRESHOLD) return;
      Object.assign(dnd, { active: true, payload, label, icon });
      document.body.classList.add('dragging');
      window.getSelection()?.removeAllRanges();
    }
    dnd.x = ev.clientX;
    dnd.y = ev.clientY;
    const t = targetAt(ev.clientX, ev.clientY);
    if (t !== current) current?.leave();
    current = t;
    dnd.accepted = t ? t.over(payload, ev.clientX, ev.clientY) : false;
  };

  const finish = (drop: boolean, ev?: PointerEvent) => {
    window.removeEventListener('pointermove', move);
    window.removeEventListener('pointerup', up);
    window.removeEventListener('keydown', key, true);
    window.removeEventListener('blur', cancel);
    const wasActive = dnd.active;
    const t = current;
    const accepted = dnd.accepted;
    current = undefined;
    Object.assign(dnd, { active: false, payload: null, accepted: false });
    document.body.classList.remove('dragging');
    // Erst ablegen, dann aufräumen (leave löscht die Markierung, die drop noch braucht)
    if (wasActive && drop && t && accepted && ev) Promise.resolve(t.drop(payload, ev.clientX, ev.clientY)).finally(() => t.leave());
    else t?.leave();
  };
  const up = (ev: PointerEvent) => finish(true, ev);
  const cancel = () => finish(false);
  const key = (ev: KeyboardEvent) => {
    if (ev.key === 'Escape') {
      ev.preventDefault();
      ev.stopPropagation();
      cancel();
    }
  };

  window.addEventListener('pointermove', move);
  window.addEventListener('pointerup', up);
  window.addEventListener('keydown', key, true);
  window.addEventListener('blur', cancel);
}
