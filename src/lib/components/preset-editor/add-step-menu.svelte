<script lang="ts">
  import Plus from "@lucide/svelte/icons/plus";
  import { Button } from "$lib/components/ui/button/index.js";
  import type { StepKind, CategoryId } from "./preprocessing-catalog";
  import { CATEGORIES, entriesByCategory } from "./preprocessing-catalog";

  type Props = { onAdd: (kind: StepKind) => void };
  let { onAdd }: Props = $props();

  let open = $state(false);

  function pick(kind: StepKind) {
    onAdd(kind);
    open = false;
  }

  const categories: { id: CategoryId; label: string }[] = CATEGORIES;
</script>

<div class="relative">
  <Button variant="outline" size="sm" class="w-full" onclick={() => (open = !open)}>
    <Plus class="h-3.5 w-3.5" />
    Dodaj operację
  </Button>

  {#if open}
    <!-- click-away backdrop -->
    <button
      type="button"
      class="fixed inset-0 z-40 cursor-default"
      aria-label="Zamknij menu"
      onclick={() => (open = false)}
    ></button>

    <div
      class="bg-popover absolute left-0 right-0 z-50 mt-1 max-h-96 overflow-y-auto rounded-md border border-border p-1 shadow-md"
      role="menu"
    >
      {#each categories as cat (cat.id)}
        {@const entries = entriesByCategory(cat.id)}
        {#if entries.length > 0}
          <div class="text-foreground-muted px-2 pb-1 pt-2 text-xs font-semibold">
            {cat.label}
          </div>
          {#each entries as entry (entry.kind)}
            {@const Icon = entry.icon}
            <button
              type="button"
              role="menuitem"
              class="hover:bg-surface flex w-full items-start gap-2 rounded px-2 py-1.5 text-left"
              onclick={() => pick(entry.kind)}
            >
              <Icon class="text-foreground-muted mt-0.5 h-3.5 w-3.5 shrink-0" />
              <span class="flex min-w-0 flex-col">
                <span class="text-sm font-medium">{entry.label}</span>
                <span class="text-foreground-muted text-xs">{entry.blurb}</span>
              </span>
            </button>
          {/each}
        {/if}
      {/each}
    </div>
  {/if}
</div>
