<script lang="ts">
  interface Props {
    crops: string[];
  }

  let { crops }: Props = $props();
</script>

<section class="grid content-start gap-3" aria-labelledby="lo-crops-title">
  <header class="flex items-baseline gap-2">
    <h2 id="lo-crops-title" class="text-sm font-semibold">Fragmenty po detekcji</h2>
    <span class="text-foreground-muted text-xs">
      wejście rozpoznawania{#if crops.length > 0}
        · <span class="font-mono tabular-nums">{crops.length}</span>{/if}
    </span>
  </header>
  {#if crops.length > 0}
    <ol class="border-border bg-card divide-border divide-y rounded-md border">
      {#each crops as crop, i (i)}
        <li class="grid grid-cols-[2rem_minmax(0,1fr)] items-center gap-2 px-3 py-2">
          <span class="text-foreground-muted font-mono text-xs tabular-nums">{i + 1}</span>
          <img
            class="h-auto max-h-24 max-w-full justify-self-start rounded-sm bg-(--chrome)"
            src="data:image/png;base64,{crop}"
            alt={`Fragment ${i + 1}`}
          />
        </li>
      {/each}
    </ol>
  {:else}
    <p
      class="border-border text-foreground-muted rounded-md border border-dashed px-4 py-3 text-sm"
    >
      Detekcja nie znalazła w tej klatce żadnych fragmentów tekstu.
    </p>
  {/if}
</section>
