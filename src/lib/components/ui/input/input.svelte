<script lang="ts" module>
  import { cn, type WithElementRef } from "$lib/utils.js";
  import type { HTMLInputAttributes } from "svelte/elements";

  export type InputSize = "sm" | "md" | "lg";

  export type InputProps = WithElementRef<Omit<HTMLInputAttributes, "size">, HTMLInputElement> & {
    size?: InputSize;
    invalid?: boolean;
  };
</script>

<script lang="ts">
  let {
    class: className,
    size = "md",
    invalid = false,
    ref = $bindable(null),
    type = "text",
    value = "",
    oninput,
    ...restProps
  }: InputProps = $props();

  const sizeClass = $derived(
    size === "lg"
      ? "h-10 px-3.5 text-base"
      : size === "sm"
        ? "h-7 px-2 text-xs"
        : "h-9 px-3 text-sm",
  );
</script>

<input
  bind:this={ref}
  {value}
  {oninput}
  {type}
  data-slot="input"
  aria-invalid={invalid || undefined}
  class={cn(
    "bg-surface/40 border-input text-foreground placeholder:text-foreground-subtle w-full rounded-md border outline-none transition-colors",
    "focus-visible:border-ring focus-visible:shadow-[0_0_0_3px_var(--accent-soft)]",
    "disabled:pointer-events-none disabled:opacity-50",
    "aria-[invalid=true]:border-destructive aria-[invalid=true]:shadow-[0_0_0_3px_oklch(0.62_0.22_25_/_0.18)]",
    "file:border-0 file:bg-transparent file:text-sm file:font-medium",
    sizeClass,
    className,
  )}
  {...restProps}
/>
