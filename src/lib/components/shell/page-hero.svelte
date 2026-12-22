<script lang="ts">
  import type { Snippet } from "svelte";
  import { cardGradientFor, gradientStyle } from "#lib/utils/card-gradient.ts";
  import { cn } from "#lib/utils.ts";

  type Props = {
    seed?: string | null;
    eyebrow?: string;
    title: string;
    subtitle?: string;
    metadata?: { label: string; value: string }[];
    ctas?: Snippet;
    aside?: Snippet;
    height?: "sm" | "md" | "lg" | "xl";
    compact?: boolean;
    class?: string;
  };

  let {
    seed,
    eyebrow,
    title,
    subtitle,
    metadata,
    ctas,
    aside,
    height = "lg",
    compact = false,
    class: className = "",
  }: Props = $props();

  const grad = $derived(cardGradientFor(seed ?? title));
  const bg = $derived(gradientStyle(grad, 220));

  const heightClass = $derived(
    height === "xl"
      ? "min-h-[420px]"
      : height === "lg"
        ? "min-h-[340px]"
        : height === "md"
          ? "min-h-[260px]"
          : "min-h-[180px]",
  );
</script>

<section
  class={cn(
    "grain-overlay relative isolate flex flex-col overflow-hidden rounded-2xl border border-border-strong shadow-elevated",
    heightClass,
    className,
  )}
  style={`background: ${bg};`}
>
  <div
    class="absolute inset-0"
    style="background: radial-gradient(circle at 75% 30%, transparent 0%, var(--background-overlay) 65%);"
  ></div>

  <div
    class="from-background/90 via-background/30 absolute inset-0 bg-gradient-to-r to-transparent"
  ></div>

  <div
    class="border-border-strong text-foreground-subtle absolute top-5 left-5 flex items-center gap-2 rounded-full border bg-background/80 px-2.5 py-1 text-caption font-mono"
  >
    {#if eyebrow}
      <span class="text-accent">●</span>
      <span class="text-foreground">{eyebrow}</span>
    {/if}
  </div>

  <div class="relative z-10 flex flex-1 items-end p-6 sm:p-10">
    <div class="flex w-full items-end justify-between gap-6">
      <div class="flex max-w-2xl flex-col gap-3">
        <h1 class={cn("text-foreground", compact ? "text-display-xl" : "text-display-2xl")}>
          {title}
        </h1>
        {#if subtitle}
          <p class="text-foreground-muted max-w-xl text-body-lg">{subtitle}</p>
        {/if}
        {#if ctas}
          <div class="mt-3 flex flex-wrap items-center gap-2">{@render ctas()}</div>
        {/if}
      </div>

      {#if metadata && metadata.length > 0}
        <dl class="hidden shrink-0 flex-col gap-3 text-right lg:flex">
          {#each metadata as item (item.label)}
            <div class="flex flex-col gap-0.5">
              <dt class="text-caption font-sans text-foreground-subtle">{item.label}</dt>
              <dd class="text-foreground font-mono text-sm font-medium">{item.value}</dd>
            </div>
          {/each}
        </dl>
      {/if}

      {#if aside}
        <div class="hidden shrink-0 md:block">{@render aside()}</div>
      {/if}
    </div>
  </div>
</section>
