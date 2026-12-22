<script lang="ts">
  import type { CatalogItemView } from "#lib/bindings.ts";
  import RefreshCw from "@lucide/svelte/icons/refresh-cw";
  import Check from "@lucide/svelte/icons/check";
  import { cardGradientFor, gradientStyle } from "#lib/utils/card-gradient.ts";
  import { resolveCoverSrc } from "#lib/utils/cover-src.ts";
  import { cn } from "#lib/utils.ts";

  interface Props {
    item: CatalogItemView;
    busy: boolean;
    progress?: unknown;
    onInstall: () => void;
    onUninstall: () => void;
    onSelect: () => void;
    variant?: "compact" | "poster";
    selected?: boolean;
    showInstalledBadge?: boolean;
  }

  let {
    item,
    onSelect,
    variant = "poster",
    selected = false,
    showInstalledBadge = false,
  }: Props = $props();

  // Gradient fallback is derived from a stable pack identifier (id/name) now that
  // `game_id` is gone. The hero image comes from the entry's `cover_url`, resolved
  // via `resolveCoverSrc` (http(s) repository art as-is, local packs through the
  // Tauri asset protocol).
  const seed = $derived(item.voice_pack_id ?? item.entry_id ?? item.name);
  const cover = $derived(cardGradientFor(seed));
  const coverStyle = $derived(gradientStyle(cover, 165));
  let heroImage = $state<string | null>(null);
  $effect(() => {
    const coverUrl = item.cover_url;
    resolveCoverSrc(coverUrl).then((src) => {
      if (item.cover_url === coverUrl) heroImage = src;
    });
  });
  const coverBackground = $derived(
    heroImage ? `center / cover no-repeat url(${heroImage}), ${coverStyle}` : coverStyle,
  );
  const isNew = $derived(item.is_new);
</script>

<div
  class={cn(
    "bg-card border-border relative flex w-full cursor-pointer flex-col overflow-hidden rounded-md border transition-colors duration-150 hover:border-border-strong hover:bg-surface focus-visible:border-foreground/40",
    selected ? "border-foreground/50 bg-surface" : "",
  )}
  tabindex={0}
  role="button"
  aria-label={item.name}
  data-tooltip="{item.name} — kliknij, aby zobaczyć szczegóły"
  onclick={onSelect}
  onkeydown={(e) => {
    if (e.key === "Enter" || e.key === " ") {
      e.preventDefault();
      onSelect();
    }
  }}
>
  <div
    class="relative aspect-460/215 w-full shrink-0 overflow-hidden"
    style={`background: ${coverBackground};`}
  >
    {#if isNew}
      <span
        class="absolute top-2 left-2 inline-flex items-center gap-1.5 rounded-sm bg-black/75 px-1.5 py-0.5 text-ui-meta font-semibold text-white"
        data-tooltip="Jedna z trzech najnowszych voicepacków"
      >
        <span class="bg-accent size-1.5 rounded-full" aria-hidden="true"></span>
        Nowość
      </span>
    {/if}
    {#if showInstalledBadge && item.installed}
      <!-- Installed reads as a strip along the cover's bottom edge, launcher style. -->
      <span
        class="bg-success text-background absolute inset-x-0 bottom-0 flex h-6 items-center gap-1 px-2 text-ui-meta font-semibold"
      >
        <Check class="size-3.5" aria-hidden="true" />
        Zainstalowano
      </span>
    {/if}
  </div>

  {#if item.update_available && variant !== "poster"}
    <!-- Compact cards have no title row to host the badge, so a small
      corner dot on the card chrome (never over the cover art) does instead. -->
    <span
      class="bg-accent border-card absolute -right-1 -top-1 z-10 size-3.5 rounded-full border-2"
      data-tooltip="Dostępna aktualizacja: v{item.version}"
      aria-label="Dostępna aktualizacja"
    ></span>
  {/if}

  {#if variant === "poster"}
    <div class="flex flex-1 items-center gap-2 px-4 py-3">
      {#if item.update_available}
        <span
          class="bg-accent/15 text-accent flex size-5 shrink-0 items-center justify-center rounded-full"
          data-tooltip="Dostępna aktualizacja: v{item.version}"
          aria-label="Dostępna aktualizacja"
        >
          <RefreshCw class="size-3" />
        </span>
      {/if}
      <h3
        class="text-foreground line-clamp-2 min-w-0 text-base font-semibold leading-tight tracking-tight"
      >
        {item.name}
      </h3>
    </div>
  {/if}
</div>
