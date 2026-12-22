<script lang="ts" module>
  import { cn, type WithElementRef } from "$lib/utils.js";
  import type { HTMLAttributes } from "svelte/elements";

  export type SliderProps = WithElementRef<HTMLAttributes<HTMLDivElement>> & {
    type?: "single" | "range";
    value?: number | [number, number];
    defaultValue?: number | [number, number];
    min?: number;
    max?: number;
    step?: number;
    largeStep?: number;
    onValueChange?: (value: number | [number, number]) => void;
    onValueInput?: (value: number | [number, number]) => void;
    commitOnRelease?: boolean;
    ariaLabel?: string;
    /** Range only: a separate accessible name for each thumb. */
    thumbLabels?: [string, string];
  };
</script>

<script lang="ts">
  let {
    class: className,
    type = "single",
    value = $bindable(),
    defaultValue,
    min = 0,
    max = 100,
    step = 1,
    largeStep = 10,
    onValueChange,
    onValueInput,
    commitOnRelease = false,
    ariaLabel,
    thumbLabels,
    "aria-labelledby": labelledBy,
    "aria-describedby": describedBy,
    ref = $bindable(null),
    ...restProps
  }: SliderProps = $props();

  let trackEl: HTMLDivElement | undefined = $state();
  let dragging: 0 | 1 | null = $state(null);

  function clamp(v: number) {
    return Math.max(min, Math.min(max, v));
  }

  function snap(v: number) {
    const stepped = Math.round((v - min) / step) * step + min;
    return clamp(Number(stepped.toFixed(6)));
  }

  function commit(v: number | [number, number]) {
    if (Array.isArray(v)) {
      value = [snap(v[0]), snap(v[1])];
    } else {
      value = snap(v);
    }
    onValueInput?.(value!);
    if (!commitOnRelease || dragging == null) onValueChange?.(value!);
  }

  function ratioFromEvent(e: PointerEvent): number | null {
    if (!trackEl) return null;
    const rect = trackEl.getBoundingClientRect();
    if (rect.width <= 0) return null;
    return Math.max(0, Math.min(1, (e.clientX - rect.left) / rect.width));
  }

  // Shift drags one step per pointer pixel, from wherever the thumb is, because a
  // wide range on a narrow track otherwise skips values between pointer pixels.
  let fine: { x: number; value: number } | null = null;
  // Value offset from the pointer, so leaving fine mode does not jump the thumb.
  let grabOffset = 0;

  function currentValue(idx: 0 | 1): number {
    if (type === "single") return (value as number) ?? (defaultValue as number) ?? min;
    const arr = (value as [number, number]) ?? (defaultValue as [number, number]) ?? [min, max];
    return arr[idx];
  }

  function applyDrag(e: PointerEvent) {
    if (dragging == null) return;
    const ratio = ratioFromEvent(e);
    if (ratio == null) return;
    const pointerValue = min + ratio * (max - min);
    let raw: number;
    if (e.shiftKey) {
      fine ??= { x: e.clientX, value: currentValue(dragging) };
      raw = fine.value + Math.round(e.clientX - fine.x) * step;
    } else {
      if (fine) grabOffset = currentValue(dragging) - pointerValue;
      fine = null;
      raw = pointerValue + grabOffset;
    }
    if (type === "single") {
      commit(raw);
    } else {
      const arr = (value as [number, number]) ?? (defaultValue as [number, number]) ?? [min, max];
      const next: [number, number] = [...arr];
      next[dragging] = raw;
      if (next[0] > next[1]) next.sort((a, b) => a - b);
      commit(next);
    }
  }

  function startDrag(idx: 0 | 1, e: PointerEvent) {
    e.preventDefault();
    dragging = idx;
    fine = null;
    grabOffset = 0;
    applyDrag(e);
  }

  function moveDrag(e: PointerEvent) {
    if (dragging == null) return;
    applyDrag(e);
  }

  function endDrag() {
    if (dragging != null) {
      dragging = null;
      fine = null;
      if (commitOnRelease && value !== undefined) onValueChange?.(value);
    }
  }

  function onKey(e: KeyboardEvent, idx: 0 | 1) {
    let delta = 0;
    if (e.key === "ArrowLeft" || e.key === "ArrowDown") delta = -step;
    else if (e.key === "ArrowRight" || e.key === "ArrowUp") delta = step;
    else if (e.key === "PageDown") delta = -largeStep;
    else if (e.key === "PageUp") delta = largeStep;
    else if (e.key === "Home") {
      e.preventDefault();
      if (type === "single") commit(min);
      else {
        const arr = (value as [number, number]) ?? [min, max];
        const next: [number, number] = [...arr];
        next[idx] = min;
        commit(next);
      }
      return;
    } else if (e.key === "End") {
      e.preventDefault();
      if (type === "single") commit(max);
      else {
        const arr = (value as [number, number]) ?? [min, max];
        const next: [number, number] = [...arr];
        next[idx] = max;
        commit(next);
      }
      return;
    } else return;
    e.preventDefault();
    if (type === "single") {
      const cur = (value as number) ?? (defaultValue as number) ?? min;
      commit(cur + delta);
    } else {
      const arr = (value as [number, number]) ?? (defaultValue as [number, number]) ?? [min, max];
      const next: [number, number] = [...arr];
      next[idx] = clamp(next[idx] + delta);
      if (next[0] > next[1]) next.sort((a, b) => a - b);
      commit(next);
    }
  }

  const single = $derived(
    typeof value === "number"
      ? value
      : ((value as number | undefined) ?? (defaultValue as number | undefined) ?? min),
  );
  const range = $derived(
    Array.isArray(value)
      ? value
      : ((value as [number, number] | undefined) ??
          (defaultValue as [number, number] | undefined) ?? [min, max]),
  );
  const rangePct = $derived({
    start: ((range[0] - min) / (max - min)) * 100,
    end: ((range[1] - min) / (max - min)) * 100,
  });
  const singlePct = $derived(((single - min) / (max - min)) * 100);
</script>

<svelte:window onpointermove={moveDrag} onpointerup={endDrag} onpointercancel={endDrag} />

<div
  bind:this={ref}
  class={cn("relative flex h-5 w-full touch-none items-center select-none", className)}
  style="font-size: 16px;"
  {...restProps}
>
  <div
    bind:this={trackEl}
    role="presentation"
    class="bg-input relative h-1 w-full overflow-hidden rounded-full"
    onclick={(e) => {
      if (type !== "single") return;
      const rect = (e.currentTarget as HTMLElement).getBoundingClientRect();
      const ratio = Math.max(0, Math.min(1, (e.clientX - rect.left) / rect.width));
      commit(min + ratio * (max - min));
    }}
  >
    {#if type === "single"}
      <div
        class="absolute inset-y-0 left-0 rounded-full"
        style={`width: ${singlePct}%; background: linear-gradient(90deg, var(--accent), var(--accent-hover));`}
      ></div>
    {:else}
      <div
        class="absolute inset-y-0 rounded-full"
        style={`left: ${rangePct.start}%; width: ${rangePct.end - rangePct.start}%; background: linear-gradient(90deg, var(--accent), var(--accent-hover));`}
      ></div>
    {/if}
  </div>

  {#if type === "single"}
    <button
      type="button"
      role="slider"
      aria-valuemin={min}
      aria-valuemax={max}
      aria-valuenow={single}
      aria-label={ariaLabel}
      aria-labelledby={labelledBy}
      aria-describedby={describedBy}
      tabindex={0}
      class="bg-white border-ring absolute size-3 -translate-x-1/2 rounded-full border transition-[box-shadow,transform] after:absolute after:-inset-2 hover:ring-3 focus-visible:ring-3 focus-visible:outline-hidden active:ring-3 disabled:pointer-events-none disabled:opacity-50"
      style={`left: clamp(0.375rem, ${singlePct}%, calc(100% - 0.375rem));`}
      onkeydown={(e) => onKey(e, 0)}
      onpointerdown={(e) => startDrag(0, e)}
    ></button>
  {:else}
    {#each range as v, i (i)}
      <button
        type="button"
        role="slider"
        aria-valuemin={min}
        aria-valuemax={max}
        aria-valuenow={v}
        aria-label={thumbLabels?.[i] ?? ariaLabel ?? (i === 0 ? "min" : "max")}
        aria-labelledby={labelledBy}
        aria-describedby={describedBy}
        tabindex={0}
        class="bg-white border-ring absolute size-3 -translate-x-1/2 rounded-full border transition-[box-shadow,transform] after:absolute after:-inset-2 hover:ring-3 focus-visible:ring-3 focus-visible:outline-hidden active:ring-3 disabled:pointer-events-none disabled:opacity-50"
        style={`left: clamp(0.375rem, ${((v - min) / (max - min)) * 100}%, calc(100% - 0.375rem));`}
        onkeydown={(e) => onKey(e, i as 0 | 1)}
        onpointerdown={(e) => startDrag(i as 0 | 1, e)}
      ></button>
    {/each}
  {/if}
</div>
