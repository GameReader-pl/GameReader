<script lang="ts">
  import { getSelectContext } from "./select.svelte";
  import { cn, type WithElementRef } from "$lib/utils.js";
  import type { HTMLButtonAttributes } from "svelte/elements";
  import type { Snippet } from "svelte";
  import ChevronDown from "@lucide/svelte/icons/chevron-down";

  type Props = WithElementRef<HTMLButtonAttributes> & {
    size?: "icon-sm" | "sm" | "default";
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

  const ctx = getSelectContext();

  $effect(() => {
    ctx.setTriggerEl(ref);
    return () => ctx.setTriggerEl(null);
  });

  function onKey(e: KeyboardEvent) {
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      if (ctx.open && ctx.contentEl) {
        ctx.contentEl.focus({ preventScroll: true });
      } else {
        ctx.setOpen(true);
      }
      return;
    }
    if (e.key === "Enter" || e.key === " ") {
      e.preventDefault();
      ctx.setOpen(true);
    }
  }

  const sizeClass = $derived(
    size === "icon-sm"
      ? "size-7 shrink-0 justify-center"
      : size === "sm"
        ? "h-7 text-xs px-2"
        : "h-9 text-sm px-2.5",
  );
</script>

<button
  bind:this={ref}
  type="button"
  role="combobox"
  aria-expanded={ctx.open}
  aria-controls={ctx.listboxId}
  id={ctx.triggerId}
  data-slot="select-trigger"
  data-size={size}
  onclick={() => ctx.setOpen(!ctx.open)}
  onkeydown={onKey}
  class={cn(
    "border-border bg-surface/50 text-foreground data-placeholder:text-foreground-subtle w-full justify-between rounded-md border outline-none transition-colors select-none",
    "hover:border-border-strong hover:bg-surface",
    "focus-visible:border-ring focus-visible:bg-surface",
    "data-[state=open]:border-accent/50",
    "disabled:pointer-events-none disabled:opacity-50",
    "inline-flex items-center gap-1.5",
    sizeClass,
    className,
  )}
  {...rest}
>
  {#if size === "icon-sm"}
    {@render children?.()}
  {:else}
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
  {/if}
</button>
