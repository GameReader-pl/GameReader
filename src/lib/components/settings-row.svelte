<script lang="ts">
  import type { Snippet } from "svelte";
  import type { Component } from "svelte";

  let {
    title,
    description,
    icon,
    children,
  }: {
    title: string;
    description: string;
    icon?: Component;
    children: Snippet;
  } = $props();

  const Icon = $derived(icon);
</script>

<div
  class="bg-card border-border hover:border-border-strong flex items-start justify-between gap-6 rounded-lg border px-4 py-3.5 transition-colors"
>
  <div class="flex min-w-0 items-start gap-3">
    {#if Icon}
      <span
        class="bg-surface text-foreground-muted mt-0.5 flex h-8 w-8 shrink-0 items-center justify-center rounded-md"
      >
        <Icon class="size-4" />
      </span>
    {/if}
    <div class="flex min-w-0 flex-col gap-0.5">
      <span class="text-sm font-medium text-foreground">{title}</span>
      <span class="text-foreground-muted text-xs">{description}</span>
    </div>
  </div>
  <div class="flex shrink-0 items-center gap-3">
    {@render children()}
  </div>
</div>
