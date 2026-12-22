<script lang="ts">
  import { getMenuContext } from "./menu.svelte";
  import { cn, type WithElementRef } from "$lib/utils.js";
  import type { HTMLAttributes } from "svelte/elements";
  import type { Snippet } from "svelte";
  import Check from "@lucide/svelte/icons/check";

  type Props = WithElementRef<HTMLAttributes<HTMLDivElement>> & {
    value: string;
    label: string;
    description?: string;
    selected?: boolean;
    disabled?: boolean;
    children?: Snippet;
    class?: string;
  };

  let {
    value,
    label,
    description,
    selected = false,
    disabled = false,
    children,
    class: className,
    ref = $bindable(null),
    onclick,
    ...rest
  }: Props = $props();

  const ctx = getMenuContext();

  function select(e: Event) {
    if (disabled) return;
    ctx.setOpen(false);
    ctx.onSelectCallback?.();
    if (onclick) {
      onclick(e as MouseEvent & { currentTarget: HTMLDivElement });
    }
  }
</script>

<div
  bind:this={ref}
  role="menuitemradio"
  data-value={value}
  data-slot="menu-item"
  tabindex={-1}
  aria-checked={selected}
  aria-disabled={disabled || undefined}
  onclick={select}
  onkeydown={(e) => {
    if (e.key === "Enter" || e.key === " ") {
      e.preventDefault();
      select(e);
    }
  }}
  class={cn(
    "text-foreground relative flex w-full cursor-pointer items-center gap-2 rounded-md px-2.5 py-1.5 text-sm outline-none select-none transition-colors",
    "hover:bg-accent-soft hover:text-accent focus-visible:bg-accent-soft focus-visible:text-accent",
    "data-[selected=true]:bg-accent-soft data-[selected=true]:text-accent",
    "data-[disabled=true]:pointer-events-none data-[disabled=true]:opacity-50",
    className,
  )}
  data-disabled={disabled || undefined}
  data-selected={selected || undefined}
  {...rest}
>
  {#if children}
    {@render children()}
  {:else}
    <div class="flex min-w-0 flex-1 items-center gap-2">
      <span class="truncate text-sm" class:font-medium={selected}>
        {label}
      </span>
      <span class="flex-1"></span>
      {#if description}
        <span class="text-foreground-muted truncate text-[11px] font-mono">
          {description}
        </span>
      {/if}
      {#if selected}
        <Check class="text-accent size-4 shrink-0" />
      {/if}
    </div>
  {/if}
</div>
