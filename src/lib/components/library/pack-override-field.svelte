<script lang="ts">
  import type { Snippet } from "svelte";
  import { Badge } from "$lib/components/ui/badge/index.js";
  import { Button } from "$lib/components/ui/button/index.js";
  import RotateCcw from "@lucide/svelte/icons/rotate-ccw";

  export type OverrideSource = "user" | "author" | "default";

  interface Props {
    label: string;
    description?: string;
    source: OverrideSource;
    hasOverride: boolean;
    onReset: () => void;
    valueLabel?: string;
    disabled?: boolean;
    /** Puts the control beside the label (switches) instead of under it (sliders, selects). */
    inline?: boolean;
    children: Snippet;
  }

  let {
    label,
    description,
    source,
    hasOverride,
    onReset,
    valueLabel,
    disabled = false,
    inline = false,
    children,
  }: Props = $props();

  const sourceLabel = $derived(
    source === "user" ? "Twoje" : source === "author" ? "Z voicepacka" : "Domyślne",
  );
  const sourceVariant = $derived(
    source === "user" ? "accent" : source === "author" ? "info" : "default",
  ) as "accent" | "info" | "default";
</script>

<section class="setting-row">
  <div class="flex items-start justify-between gap-4">
    <div class="min-w-0">
      <div class="flex flex-wrap items-center gap-2">
        <span class="text-foreground font-medium">{label}</span>
        <Badge variant={sourceVariant} size="sm">{sourceLabel}</Badge>
      </div>
      {#if description}
        <p class="text-foreground-muted text-xs">{description}</p>
      {/if}
    </div>
    <div class="flex shrink-0 items-center gap-2">
      {#if valueLabel}
        <span class="text-foreground-muted text-xs tabular-nums">{valueLabel}</span>
      {/if}
      {#if hasOverride}
        <Button
          variant="ghost"
          size="xs"
          {disabled}
          onclick={onReset}
          aria-label={`Przywróć domyślne: ${label}`}
          data-tooltip="Przywróć wartość z voicepacka lub domyślną"
        >
          <RotateCcw class="size-3" />
        </Button>
      {/if}
      {#if inline}
        {@render children()}
      {/if}
    </div>
  </div>
  {#if !inline}
    <div class="mt-3">
      {@render children()}
    </div>
  {/if}
</section>
