<script lang="ts">
  import Lightbulb from "@lucide/svelte/icons/lightbulb";

  type Props = { tips: string[] };
  let { tips }: Props = $props();

  const KEY = "gamereader:preset-editor:tips";
  const id = $props.id();

  // Folded until the author opens it. Storage can be missing or throw.
  function readOpen(): boolean {
    try {
      return localStorage.getItem(KEY) === "1";
    } catch {
      return false;
    }
  }

  let open = $state(readOpen());

  function toggle() {
    open = !open;
    try {
      localStorage.setItem(KEY, open ? "1" : "0");
    } catch {
      // The tips still open; they are just folded again next time.
    }
  }
</script>

<!-- A lightbulb beside the page's name; the tips open as a note under it. -->
<div class="relative">
  <button
    type="button"
    class="hover:text-foreground hover:bg-surface focus-visible:ring-ring flex size-7 items-center justify-center rounded-sm outline-none focus-visible:ring-2 {open
      ? 'text-warning bg-surface'
      : 'text-foreground-muted'}"
    aria-label="Wskazówki"
    aria-expanded={open}
    aria-controls={id}
    data-tooltip={open ? "Ukryj wskazówki" : "Wskazówki"}
    onclick={toggle}
  >
    <Lightbulb class="size-4" aria-hidden="true" />
  </button>
  <div
    {id}
    hidden={!open}
    class="border-border bg-popover absolute top-full right-0 z-20 mt-1 w-72 rounded-md border p-3 shadow-lg"
  >
    <p class="mb-1.5 flex items-center gap-1.5 text-xs font-semibold">
      <Lightbulb class="text-warning size-3.5" aria-hidden="true" /> Wskazówki
    </p>
    <ul class="text-foreground-muted ml-4 list-disc space-y-1.5 text-xs leading-snug">
      {#each tips as tip (tip)}
        <li class="text-pretty">{tip}</li>
      {/each}
    </ul>
  </div>
</div>
