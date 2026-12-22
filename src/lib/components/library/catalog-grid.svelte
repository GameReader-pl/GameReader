<script lang="ts">
  import { tick, untrack } from "svelte";
  import VoicePackCard from "./voice-pack-card.svelte";
  import GameDetailPanel from "./game-detail-panel.svelte";
  import { Button } from "#lib/components/ui/button/index.ts";
  import { discoverStore as catalog } from "#lib/stores/library.svelte.ts";
  import { recent } from "#lib/stores/recent.svelte.ts";
  import { columnsForWidth, gridColumnsClass } from "#lib/utils/card-grid.ts";
  import type { CatalogItemView } from "#lib/bindings.ts";

  const OVERSCAN_ROWS = 2;
  const PREFETCH_ROWS = 3;

  let gridEl = $state<HTMLDivElement | null>(null);
  let panelEl = $state<HTMLDivElement | null>(null);
  let expandedKey = $state<string | null>(null);
  let panelHeight = $state(0);
  let width = $state(0);
  let rem = $state(16);
  let viewportTop = $state(0);
  let viewportHeight = $state(0);

  const columns = $derived(columnsForWidth(width, (rem / 16) * 100));
  const cardWidth = $derived((width - (columns - 1) * rem) / columns);
  // The cover keeps its 460:215 ratio. Below it, reserve two title lines and padding.
  const cardHeight = $derived(Math.ceil((Math.max(0, cardWidth - 2) * 215) / 460 + 4 * rem + 2));
  const rowStride = $derived(cardHeight + rem);
  const rowCount = $derived(Math.ceil(catalog.items.length / columns));
  const expandedIndex = $derived(
    expandedKey === null
      ? -1
      : catalog.items.findIndex((item) => catalog.itemKey(item) === expandedKey),
  );
  const expandedRow = $derived(Math.floor(expandedIndex / columns));
  const expandedItem = $derived(catalog.items[expandedIndex]);

  function offsetOf(row: number) {
    return row * rowStride + (expandedRow >= 0 && row > expandedRow ? panelHeight : 0);
  }

  function rowAt(offset: number) {
    const panelTop = (expandedRow + 1) * rowStride;
    if (expandedRow < 0 || offset < panelTop) return Math.floor(offset / rowStride);
    if (offset < panelTop + panelHeight) return expandedRow;
    return Math.floor((offset - panelHeight) / rowStride);
  }

  const totalHeight = $derived(offsetOf(rowCount));
  const first = $derived(
    Math.min(Math.max(0, rowCount - 1), Math.max(0, rowAt(viewportTop) - OVERSCAN_ROWS)),
  );
  const end = $derived(
    Math.min(
      rowCount,
      Math.max(first + 1, rowAt(viewportTop + viewportHeight) + 1 + OVERSCAN_ROWS),
    ),
  );
  const rows = $derived.by(() => {
    const rows: CatalogItemView[][] = [];
    for (let row = first; row < end; row++) {
      rows.push(catalog.items.slice(row * columns, (row + 1) * columns));
    }
    return rows;
  });

  $effect(() => {
    const grid = gridEl;
    if (!grid) return;
    const host = grid.closest("main");
    const scrollTarget = host ?? window;
    let frame = 0;
    const measureViewport = () => {
      viewportTop = (host?.getBoundingClientRect().top ?? 0) - grid.getBoundingClientRect().top;
      viewportHeight = host?.clientHeight || window.innerHeight;
    };
    const measureLayout = () => {
      width = grid.getBoundingClientRect().width;
      rem = parseFloat(getComputedStyle(document.documentElement).fontSize) || 16;
      measureViewport();
    };
    const onScroll = () => {
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(measureViewport);
    };
    const observer = new ResizeObserver(measureLayout);
    observer.observe(grid);
    if (host) observer.observe(host);
    scrollTarget.addEventListener("scroll", onScroll, { passive: true });
    measureLayout();
    return () => {
      observer.disconnect();
      cancelAnimationFrame(frame);
      scrollTarget.removeEventListener("scroll", onScroll);
    };
  });

  $effect(() => {
    const panel = panelEl;
    if (!panel) return;
    const measure = () => (panelHeight = panel.getBoundingClientRect().height);
    const observer = new ResizeObserver(measure);
    observer.observe(panel);
    measure();
    return () => observer.disconnect();
  });

  $effect(() => {
    const nearEnd = viewportTop + viewportHeight + PREFETCH_ROWS * rowStride >= totalHeight;
    if (nearEnd && catalog.canLoadNextPage && !catalog.nextPageError) {
      untrack(() => void catalog.loadNextPage());
    }
  });

  function toggleDetails(item: CatalogItemView) {
    const key = catalog.itemKey(item);
    expandedKey = expandedKey === key ? null : key;
    panelHeight = 0;
    recent.push({ kind: "voice-pack", id: key, name: item.name });
    if (expandedKey !== null) {
      void tick().then(() => {
        if (expandedKey === key) panelEl?.scrollIntoView({ behavior: "smooth", block: "nearest" });
      });
    }
  }
</script>

<div bind:this={gridEl}>
  <div aria-hidden="true" style:height="{offsetOf(first)}px"></div>
  {#each rows as row, index (catalog.itemKey(row[0]!))}
    <div style:padding-bottom="{rem}px">
      <div class="grid {gridColumnsClass(columns)} gap-4" style:height="{cardHeight}px">
        {#each row as item (catalog.itemKey(item))}
          {@const key = catalog.itemKey(item)}
          <VoicePackCard
            {item}
            showInstalledBadge
            busy={!!catalog.busy[key]}
            progress={catalog.progressFor(item)}
            onInstall={() => catalog.install(item)}
            onUninstall={() => catalog.uninstall(item)}
            onSelect={() => toggleDetails(item)}
            selected={expandedKey === key}
          />
        {/each}
      </div>
      {#if expandedItem && first + index === expandedRow}
        {#key expandedKey}
          <div bind:this={panelEl} class="pt-4">
            <div class="animate-in fade-in-0 zoom-in-95 slide-in-from-bottom-4 duration-200">
              <GameDetailPanel store={catalog} item={expandedItem} />
            </div>
          </div>
        {/key}
      {/if}
    </div>
  {/each}
  <div aria-hidden="true" style:height="{totalHeight - offsetOf(end)}px"></div>
</div>

{#if catalog.nextPageError}
  <div class="flex flex-wrap items-center justify-center gap-3">
    <p class="text-destructive text-sm" role="alert">
      Nie udało się wczytać kolejnych voicepacków.
    </p>
    <Button
      variant="outline"
      size="sm"
      disabled={!catalog.canLoadNextPage}
      onclick={() => catalog.loadNextPage()}
    >
      Spróbuj ponownie
    </Button>
  </div>
{:else if catalog.loading && catalog.hasMore}
  <p class="text-foreground-muted text-center text-sm" role="status">Wczytywanie voicepacków…</p>
{/if}
