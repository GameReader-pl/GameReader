<script lang="ts">
  import { getSelectContext, type SelectOption } from "./select.svelte";
  import { cn, type WithElementRef } from "#lib/utils.ts";
  import type { HTMLAttributes } from "svelte/elements";
  import type { Snippet } from "svelte";
  import Check from "@lucide/svelte/icons/check";
  import { onMount } from "svelte";

  type Props = WithElementRef<HTMLAttributes<HTMLDivElement>> & {
    value: string;
    label: string;
    disabled?: boolean;
    children?: Snippet;
    class?: string;
  };

  let {
    value,
    label,
    disabled = false,
    children,
    class: className,
    ref = $bindable(null),
    ...rest
  }: Props = $props();

  const ctx = getSelectContext();
  let index = $state(-1);

  onMount(() => {
    const next: SelectOption[] = [...ctx.options, { value, label, disabled }];
    index = next.findIndex((o) => o.value === value);
    ctx.registerOptions(next);
    return () => {
      const filtered = ctx.options.filter((o) => o.value !== value);
      ctx.registerOptions(filtered);
    };
  });

  const selected = $derived(ctx.isSelected(value));
  const highlighted = $derived(ctx.highlightedIndex === index);
</script>

<div
  bind:this={ref}
  role="option"
  aria-selected={selected}
  aria-disabled={disabled || undefined}
  data-slot="select-item"
  data-opt-index={index}
  data-highlighted={highlighted || undefined}
  data-selected={selected || undefined}
  data-disabled={disabled || undefined}
  onclick={() => !disabled && ctx.setValue(value)}
  onmouseenter={() => !disabled && ctx.setHighlighted(index)}
  class={cn(
    "text-foreground relative flex w-full cursor-default items-center gap-1.5 rounded-md py-1.5 pr-8 pl-2 text-sm select-none outline-none",
    "data-[highlighted]:bg-accent-soft data-[highlighted]:text-accent",
    "data-[disabled]:pointer-events-none data-[disabled]:opacity-50",
    "data-[selected]:font-medium",
    className,
  )}
  {...rest}
>
  {#if children}{@render children()}{:else}{label}{/if}
  {#if selected}
    <span class="text-accent absolute right-2 inline-flex items-center justify-center">
      <Check class="size-4" />
    </span>
  {/if}
</div>
