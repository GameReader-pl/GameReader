<script lang="ts">
  import { getMenuContext } from "./menu.svelte";
  import { cn, type WithElementRef } from "$lib/utils.js";
  import type { HTMLButtonAttributes } from "svelte/elements";
  import type { Snippet } from "svelte";
  import ChevronDown from "@lucide/svelte/icons/chevron-down";

  type Props = WithElementRef<HTMLButtonAttributes> & {
    size?: "sm" | "default";
    children?: Snippet;
    placeholder?: string;
    class?: string;
  };

  let {
    size = "default",
    children,
    placeholder,
    class: className,
    ref = $bindable(null),
    ...rest
  }: Props = $props();

  const ctx = getMenuContext();

  const sizeClass = $derived(size === "sm" ? "h-7 text-xs px-2" : "h-9 text-sm px-2.5");

  $effect(() => {
    ctx.setTriggerEl(ref);
    return () => ctx.setTriggerEl(null);
  });
</script>

<button
  bind:this={ref}
  type="button"
  aria-haspopup="menu"
  aria-expanded={ctx.open}
  id={ctx.triggerId}
  data-slot="menu-trigger"
  data-size={size}
  onclick={() => ctx.setOpen(!ctx.open)}
  onkeydown={(e) => {
    if (e.key === "Enter" || e.key === " ") {
      e.preventDefault();
      ctx.setOpen(true);
    }
    if (e.key === "Escape") ctx.setOpen(false);
  }}
  class={cn(
    "border-border bg-surface/50 text-foreground data-placeholder:text-foreground-subtle w-full justify-between rounded-md border outline-none transition-colors select-none",
    "hover:border-border-strong hover:bg-surface",
    "focus-visible:border-ring focus-visible:bg-surface",
    "aria-expanded:bg-surface",
    "disabled:pointer-events-none disabled:opacity-50",
    "inline-flex items-center gap-1.5",
    sizeClass,
    className,
  )}
  {...rest}
>
  <span class="line-clamp-1 flex flex-1 items-center gap-1.5 text-left font-medium">
    {#if children}{@render children()}{:else if placeholder}
      <span class="text-foreground-subtle font-normal">{placeholder}</span>
    {/if}
  </span>
  <ChevronDown
    class={cn(
      "text-foreground-muted size-3.5 shrink-0 transition-transform duration-200",
      ctx.open && "rotate-180",
    )}
  />
</button>
