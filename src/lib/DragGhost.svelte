<script lang="ts">
  // Karte am Mauszeiger beim Ziehen; zeigt an, ob man hier ablegen kann.
  import { dnd } from './dnd.svelte';
</script>

<div class="ghost" class:no={!dnd.accepted} style:left="{dnd.x + 14}px" style:top="{dnd.y + 10}px" aria-hidden="true">
  {#if dnd.icon}<span class="icon">{dnd.icon}</span>{/if}
  <span class="label">{dnd.label}</span>
  {#if !dnd.accepted}<span class="nope">⊘</span>{/if}
</div>

<style>
  .ghost { position: fixed; z-index: 60; pointer-events: none; display: flex; align-items: center; gap: 6px; max-width: 240px; padding: 6px 10px; border-radius: 8px; background: #3a3160; border: 1px solid var(--accent); box-shadow: 0 6px 18px rgba(0, 0, 0, 0.4); font-size: 12px; color: var(--text); }
  .ghost.no { border-color: var(--border); opacity: 0.85; }
  .label { white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .icon { color: var(--cream); }
  .nope { color: var(--muted); }
</style>
