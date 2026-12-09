<script lang="ts">
  // Gemeinsamer Dialog: Titel, Schließen-Knopf, Esc schließt, Fokus bleibt im Dialog
  // (Tab/Umschalt+Tab laufen im Kreis) und springt beim Schließen zurück.
  import type { Snippet } from 'svelte';
  import { t } from './i18n/index.svelte';

  let {
    title,
    onclose,
    width = 460,
    height,
    closable = true,
    labelId,
    tools,
    actions,
    children,
  }: {
    title: string;
    onclose: () => void;
    width?: number;
    /** feste Höhe (z. B. „85vh“), wenn der Inhalt innen scrollt */
    height?: string;
    closable?: boolean;
    labelId?: string;
    /** zusätzliche Knöpfe in der Titelzeile */
    tools?: Snippet;
    actions?: Snippet;
    children: Snippet;
  } = $props();

  const fallbackId = `dlg-${Math.random().toString(36).slice(2, 8)}`;
  const id = $derived(labelId ?? fallbackId);
  let box: HTMLDivElement;
  const previous = document.activeElement as HTMLElement | null;

  const focusable = () =>
    [...box.querySelectorAll<HTMLElement>('button, [href], input, select, textarea, [tabindex]:not([tabindex="-1"])')].filter(
      (el) => !(el as HTMLButtonElement).disabled && el.offsetParent !== null,
    );

  $effect(() => {
    // Erstes Bedienelement nach dem Schließen-Knopf fokussieren
    const list = focusable();
    (list[1] ?? list[0] ?? box).focus();
    return () => previous?.focus?.();
  });

  function onkeydown(e: KeyboardEvent) {
    if (e.key === 'Escape' && closable) {
      e.stopPropagation();
      onclose();
    } else if (e.key === 'Tab') {
      const list = focusable();
      if (!list.length) return;
      const [first, last] = [list[0], list[list.length - 1]];
      if (e.shiftKey && document.activeElement === first) {
        e.preventDefault();
        last.focus();
      } else if (!e.shiftKey && document.activeElement === last) {
        e.preventDefault();
        first.focus();
      }
    }
  }
</script>

<div class="backdrop" role="presentation" onclick={(e) => e.target === e.currentTarget && closable && onclose()}>
  <div class="dialog" bind:this={box} role="dialog" aria-modal="true" aria-labelledby={id} tabindex="-1" style:width="{width}px" style:height={height} {onkeydown}>
    <header>
      <h2 {id}>{title}</h2>
      {#if tools}{@render tools()}{/if}
      {#if closable}<button class="x" onclick={onclose} aria-label={t('common.close')}>✕</button>{/if}
    </header>
    {@render children()}
    {#if actions}<footer>{@render actions()}</footer>{/if}
  </div>
</div>

<style>
  .backdrop { position: fixed; inset: 0; background: rgba(8, 6, 16, 0.6); display: grid; place-items: center; z-index: 25; }
  .dialog { max-width: 95vw; max-height: 88vh; overflow-y: auto; background: var(--panel); border: 1px solid var(--border); border-radius: 14px; padding: 18px 20px; display: flex; flex-direction: column; gap: 12px; outline: none; }
  header { display: flex; align-items: center; gap: 8px; }
  h2 { margin: 0; font-size: 17px; flex: 1; }
  .x { border: none; background: none; }
  footer { display: flex; gap: 8px; justify-content: flex-end; margin-top: 4px; }
</style>
