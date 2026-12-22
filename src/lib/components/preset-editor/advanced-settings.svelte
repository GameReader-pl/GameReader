<script lang="ts">
  import type { Snippet } from "svelte";
  import ChevronDown from "@lucide/svelte/icons/chevron-down";

  type Props = {
    /** Remembers the open state per inspector section. */
    section: string;
    /** Names what is inside when a step holds more than one such section. */
    label?: string;
    /** Options in use, named on the closed control so nothing acts unseen. */
    inUse: string[];
    onClose?: () => void;
    children: Snippet;
  };
  let { section, label = "Dokładne ustawienia", inUse, onClose, children }: Props = $props();

  const id = $props.id();
  const key = () => `gamereader:preset-editor:advanced:${section}`;

  // A per-viewer convenience: storage can be missing or throw.
  function readOpen(): boolean {
    try {
      return localStorage.getItem(key()) === "1";
    } catch {
      return false;
    }
  }

  let open = $state(readOpen());

  function toggle() {
    open = !open;
    if (!open) onClose?.();
    try {
      localStorage.setItem(key(), open ? "1" : "0");
    } catch {
      // The section still opens; it just starts closed next time.
    }
  }
</script>

<div class="border-border border-t pt-1">
  <button
    type="button"
    aria-expanded={open}
    aria-controls={id}
    class="hover:bg-surface focus-visible:ring-ring -mx-2 flex min-h-11 w-[calc(100%+1rem)] items-center gap-2 rounded-md px-2 text-left outline-none focus-visible:ring-2"
    onclick={toggle}
  >
    <span class="flex min-w-0 flex-1 flex-col">
      <span class="text-sm font-medium">{label}</span>
      {#if inUse.length > 0}
        <span class="text-foreground-muted text-xs">W użyciu: {inUse.join(", ")}</span>
      {/if}
    </span>
    <ChevronDown class="text-foreground-muted size-4 shrink-0 {open ? 'rotate-180' : ''}" />
  </button>
  <div {id} hidden={!open}>
    {#if open}
      <div class="grid min-w-0 gap-5 pt-3 pb-2">{@render children()}</div>
    {/if}
  </div>
</div>
