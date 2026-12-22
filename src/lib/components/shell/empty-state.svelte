<script lang="ts">
  import type { Component } from "svelte";
  import type { Snippet } from "svelte";
  import Inbox from "@lucide/svelte/icons/inbox";
  import { Button } from "#lib/components/ui/button/index.ts";

  type Props = {
    icon?: Component;
    title: string;
    description?: string;
    ctaLabel?: string;
    onCta?: () => void;
    messageRole?: "alert" | "status";
    children?: Snippet;
  };

  let {
    icon = Inbox,
    title,
    description,
    ctaLabel,
    onCta,
    messageRole,
    children,
  }: Props = $props();
</script>

<div
  class="flex flex-1 flex-col items-center justify-center gap-4 rounded-xl border border-dashed border-border px-6 py-16 text-center"
>
  <span
    class="bg-surface text-foreground-muted flex h-14 w-14 items-center justify-center rounded-xl"
  >
    {#if icon}{@const IconCmp = icon}<IconCmp class="h-7 w-7" />{/if}
  </span>
  <div class="flex max-w-sm min-w-0 flex-col gap-1 wrap-anywhere" role={messageRole}>
    <h3 class="text-heading-md text-foreground">{title}</h3>
    {#if description}
      <p class="text-body text-foreground-muted">{description}</p>
    {/if}
  </div>
  {#if ctaLabel && onCta}
    <Button onclick={onCta}>{ctaLabel}</Button>
  {/if}
  {#if children}
    <div class="mt-2">{@render children()}</div>
  {/if}
</div>
