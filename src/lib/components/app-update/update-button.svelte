<script lang="ts">
  import ArrowDownToLine from "@lucide/svelte/icons/arrow-down-to-line";
  import { Popover } from "$lib/components/ui/popover/index.js";
  import { currentUpdateView } from "./current-update-view";
  import UpdatePanel from "./update-panel.svelte";

  /** Title bar entry to the update panel. Absent until there is an update. */
  let open = $state(false);
  let anchor = $state<HTMLButtonElement | null>(null);

  const view = $derived(currentUpdateView());
  const percent = $derived(
    view?.progress?.total
      ? Math.floor((view.progress.downloaded / view.progress.total) * 100)
      : null,
  );
</script>

{#if view?.update}
  <button
    bind:this={anchor}
    type="button"
    onclick={() => (open = !open)}
    class="bg-surface hover:bg-surface-hover text-foreground mr-1 inline-flex h-8 shrink-0 items-center gap-1.5 rounded px-2.5 text-ui-label font-medium whitespace-nowrap transition-colors"
    aria-haspopup="dialog"
    aria-expanded={open}
    aria-label={view.title}
    data-tooltip={open ? undefined : view.title}
  >
    <ArrowDownToLine class="text-accent-ink size-4" aria-hidden="true" />
    {#if percent !== null}
      <span class="font-mono tabular-nums">{percent}%</span>
    {:else}
      <span class="@max-[74rem]:sr-only">Aktualizacja</span>
    {/if}
  </button>

  <Popover
    portaled
    {open}
    {anchor}
    placement="bottom-end"
    ariaLabel="Aktualizacja GameReadera"
    onClose={() => (open = false)}
    class="w-88 max-w-[calc(100vw-1rem)]"
  >
    <UpdatePanel {view} />
  </Popover>
{/if}
