<script lang="ts" module>
  import { cn, type WithElementRef } from "#lib/utils.ts";
  import type { HTMLButtonAttributes } from "svelte/elements";

  export type SwitchProps = WithElementRef<HTMLButtonAttributes, HTMLButtonElement> & {
    checked?: boolean;
    onCheckedChange?: (checked: boolean) => void;
    size?: "sm" | "default";
  };
</script>

<script lang="ts">
  let {
    class: className,
    checked = $bindable(false),
    onCheckedChange,
    size = "default",
    ref = $bindable(null),
    disabled,
    ...restProps
  }: SwitchProps = $props();

  function toggle() {
    if (disabled) return;
    checked = !checked;
    onCheckedChange?.(checked);
  }

  function onKey(e: KeyboardEvent) {
    if (e.key === " " || e.key === "Enter") {
      e.preventDefault();
      toggle();
    }
  }

  const dimensions = $derived(size === "sm" ? "h-4 w-7" : "h-5 w-9");
  const thumbSize = $derived(size === "sm" ? "size-3" : "size-4");
  const thumbOffset = $derived(size === "sm" ? "0.25rem" : "0.125rem");
</script>

<button
  bind:this={ref}
  type="button"
  role="switch"
  aria-checked={checked}
  data-state={checked ? "checked" : "unchecked"}
  data-size={size}
  {disabled}
  onclick={toggle}
  onkeydown={onKey}
  class={cn(
    "peer group/switch relative inline-flex shrink-0 items-center rounded-full border border-transparent transition-colors outline-none select-none after:absolute after:-inset-1",
    "data-[state=checked]:bg-accent data-[state=unchecked]:bg-input",
    "focus-visible:ring-ring/50 focus-visible:ring-3",
    "disabled:pointer-events-none disabled:opacity-50",
    dimensions,
    className,
  )}
  {...restProps}
>
  <span
    class={cn(
      "bg-white pointer-events-none block rounded-full shadow-sm ring-0 transition-transform duration-200 ease-out",
      thumbSize,
    )}
    data-state={checked ? "checked" : "unchecked"}
    style="transform: translateX({checked ? 'calc(100% + ' + thumbOffset + ')' : '0'});"
  ></span>
</button>
