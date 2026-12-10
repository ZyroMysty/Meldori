<script lang="ts">
  // Rechtsklick-Menü: bleibt im Fenster, Pfeiltasten/Enter/Esc, Untermenüs per Maus oder Pfeil rechts.
  import { closeMenu, contextMenu, type MenuItem } from './menu.svelte';

  let root: HTMLDivElement;
  let pos = $state({ x: 0, y: 0 });
  let sub = $state<{ index: number; x: number; y: number } | null>(null);
  let subEl = $state<HTMLDivElement>();
  let subPos = $state({ x: 0, y: 0 });

  const items = $derived(contextMenu.items);
  const enabled = (it: MenuItem) => !('separator' in it) && !it.disabled;

  /** Menü so verschieben, dass es ganz sichtbar ist. */
  function fit(el: HTMLElement, x: number, y: number, flipX?: number) {
    const r = el.getBoundingClientRect();
    const nx = x + r.width > innerWidth - 4 ? (flipX ?? innerWidth - 4) - r.width : x;
    const ny = y + r.height > innerHeight - 4 ? Math.max(4, innerHeight - 4 - r.height) : y;
    return { x: Math.max(4, nx), y: ny };
  }

  $effect(() => {
    void contextMenu.items;
    sub = null;
    pos = { x: contextMenu.x, y: contextMenu.y };
    queueMicrotask(() => {
      pos = fit(root, contextMenu.x, contextMenu.y);
      root.querySelector<HTMLElement>('[role=menuitem]:not([aria-disabled=true])')?.focus();
    });
  });

  $effect(() => {
    if (!sub || !subEl) return;
    const s = sub;
    subPos = { x: s.x, y: s.y };
    queueMicrotask(() => subEl && (subPos = fit(subEl, s.x, s.y, s.x - root.getBoundingClientRect().width)));
  });

  // Schonfrist: Wer schräg ins Untermenü fährt, streift andere Einträge – nicht gleich zuklappen.
  let closeTimer: ReturnType<typeof setTimeout> | undefined;
  function closeSubSoon() {
    clearTimeout(closeTimer);
    closeTimer = setTimeout(() => (sub = null), 350);
  }
  function keepSub() {
    clearTimeout(closeTimer);
  }

  function run(it: MenuItem) {
    if ('separator' in it || it.disabled || 'submenu' in it) return;
    closeMenu();
    it.action();
  }

  function openSub(i: number, el: HTMLElement, focus = false) {
    const r = el.getBoundingClientRect();
    sub = { index: i, x: r.right - 2, y: r.top - 4 };
    if (focus) queueMicrotask(() => subEl?.querySelector<HTMLElement>('[role=menuitem]:not([aria-disabled=true])')?.focus());
  }

  function onkeydown(e: KeyboardEvent) {
    const list = [...(e.currentTarget as HTMLElement).querySelectorAll<HTMLElement>(':scope > [role=menuitem]:not([aria-disabled=true])')];
    const i = list.indexOf(document.activeElement as HTMLElement);
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault();
      const n = list.length;
      list[(i + (e.key === 'ArrowDown' ? 1 : n - 1) + n) % n]?.focus();
    } else if (e.key === 'Escape' || (e.key === 'ArrowLeft' && e.currentTarget !== root)) {
      e.preventDefault();
      e.stopPropagation();
      if (e.currentTarget !== root) {
        const idx = sub?.index;
        sub = null;
        root.querySelectorAll<HTMLElement>(':scope > [role=menuitem]')[idx ?? 0]?.focus();
      } else closeMenu();
    } else if (e.key === 'ArrowRight' && document.activeElement?.getAttribute('aria-haspopup')) {
      e.preventDefault();
      const el = document.activeElement as HTMLElement;
      openSub(Number(el.dataset.index), el, true);
    }
  }

  $effect(() => {
    const away = (e: Event) => {
      const t = e.target as Node;
      if (!root?.contains(t) && !subEl?.contains(t)) closeMenu();
    };
    const close = () => closeMenu();
    window.addEventListener('pointerdown', away, true);
    window.addEventListener('wheel', away, { capture: true, passive: true });
    window.addEventListener('resize', close);
    window.addEventListener('blur', close);
    return () => {
      window.removeEventListener('pointerdown', away, true);
      window.removeEventListener('wheel', away, true);
      window.removeEventListener('resize', close);
      window.removeEventListener('blur', close);
    };
  });
</script>

{#snippet entries(list: MenuItem[], isSub: boolean)}
  {#each list as it, i}
    {#if 'separator' in it}
      <div class="sep" role="separator"></div>
    {:else if 'submenu' in it}
      <div
        role="menuitem"
        tabindex="-1"
        aria-haspopup="menu"
        aria-expanded={sub?.index === i}
        aria-disabled={it.disabled}
        data-index={i}
        class="item"
        class:open={sub?.index === i}
        onpointerenter={(e) => {
          keepSub();
          if (!it.disabled) openSub(i, e.currentTarget as HTMLElement);
        }}
        onclick={(e) => !it.disabled && openSub(i, e.currentTarget as HTMLElement, true)}
        onkeydown={(e) => e.key === 'Enter' && !it.disabled && openSub(i, e.currentTarget as HTMLElement, true)}
      >
        <span class="icon">{it.icon ?? ''}</span><span class="label">{it.label}</span><span class="arrow">›</span>
      </div>
    {:else}
      <div
        role="menuitem"
        tabindex="-1"
        aria-disabled={it.disabled}
        class="item"
        class:danger={it.danger}
        onpointerenter={(e) => {
          if (!isSub && sub) closeSubSoon();
          if (!it.disabled) (e.currentTarget as HTMLElement).focus();
        }}
        onclick={() => run(it)}
        onkeydown={(e) => (e.key === 'Enter' || e.key === ' ') && (e.preventDefault(), run(it))}
      >
        <span class="icon">{it.checked ? '✓' : (it.icon ?? '')}</span><span class="label">{it.label}</span>
        {#if it.shortcut}<span class="key">{it.shortcut}</span>{/if}
      </div>
    {/if}
  {/each}
{/snippet}

<div class="menu" role="menu" tabindex="-1" bind:this={root} style:left="{pos.x}px" style:top="{pos.y}px" {onkeydown} oncontextmenu={(e) => e.preventDefault()}>
  {@render entries(items, false)}
</div>
{#if sub && 'submenu' in items[sub.index]}
  {@const s = items[sub.index] as Extract<MenuItem, { submenu: MenuItem[] }>}
  <div class="menu" role="menu" tabindex="-1" bind:this={subEl} style:left="{subPos.x}px" style:top="{subPos.y}px" {onkeydown} onpointerenter={keepSub} oncontextmenu={(e) => e.preventDefault()}>
    {@render entries(s.submenu, true)}
  </div>
{/if}

<style>
  .menu { position: fixed; z-index: 50; min-width: 220px; max-width: 340px; padding: 5px; background: #241f3a; border: 1px solid var(--border); border-radius: 10px; box-shadow: 0 10px 30px rgba(0, 0, 0, 0.45); font-size: 13px; outline: none; user-select: none; }
  .item { display: flex; align-items: center; gap: 8px; padding: 6px 10px 6px 6px; border-radius: 6px; cursor: default; outline: none; color: var(--text); }
  .item:focus, .item.open { background: #3a3160; }
  .item[aria-disabled='true'] { opacity: 0.4; }
  .item.danger { color: #ff9aa9; }
  .icon { width: 18px; text-align: center; color: var(--cream); flex: none; }
  .label { flex: 1; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .key { color: var(--muted); font-size: 11px; margin-left: 16px; }
  .arrow { color: var(--muted); }
  .sep { height: 1px; margin: 4px 6px; background: var(--border); }
</style>
