<script lang="ts">
  import type { Snippet } from "svelte";
  import ChevronLeft from "@lucide/svelte/icons/chevron-left";
  import ChevronRight from "@lucide/svelte/icons/chevron-right";

  type Props = {
    title?: string;
    count?: number;
    children: Snippet;
    class?: string;
  };

  let { title, count, children, class: className = "" }: Props = $props();

  let scroller: HTMLDivElement | undefined = $state();

  function scrollBy(delta: number) {
    if (!scroller) return;
    scroller.scrollBy({ left: delta, behavior: "smooth" });
  }
</script>

<section class={className}>
  {#if title}
    <header class="mb-3 flex items-baseline justify-between gap-3 px-1">
      <h2 class="text-heading-lg flex items-center gap-2 text-foreground">
        {title}
        {#if count != null}
          <span class="text-caption font-sans text-foreground-subtle">{count}</span>
        {/if}
      </h2>
      <div class="flex gap-1">
        <button
          type="button"
          onclick={() => scrollBy(-320)}
          aria-label="Przewiń w lewo"
          class="bg-surface text-foreground-muted hover:bg-surface-hover hover:text-foreground inline-flex h-7 w-7 items-center justify-center rounded-md border border-border transition-colors"
        >
          <ChevronLeft class="h-3.5 w-3.5" />
        </button>
        <button
          type="button"
          onclick={() => scrollBy(320)}
          aria-label="Przewiń w prawo"
          class="bg-surface text-foreground-muted hover:bg-surface-hover hover:text-foreground inline-flex h-7 w-7 items-center justify-center rounded-md border border-border transition-colors"
        >
          <ChevronRight class="h-3.5 w-3.5" />
        </button>
      </div>
    </header>
  {/if}
  <div
    bind:this={scroller}
    class="scroll-pl-4 snap-x snap-mandatory flex gap-4 overflow-x-auto scroll-smooth pb-2"
    style="scrollbar-width: thin;"
  >
    {@render children()}
  </div>
</section>
