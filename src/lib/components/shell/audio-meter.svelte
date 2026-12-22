<script lang="ts">
  import { onMount } from "svelte";

  type Props = {
    bars?: number;
    height?: number;
    active?: boolean;
  };

  let { bars = 32, height = 28, active = false }: Props = $props();

  const lowLevel = 0.06;
  let levels = $state<number[]>([]);
  let interval: ReturnType<typeof setInterval> | undefined;

  function tick() {
    if (!active) return;
    const now = performance.now();
    const center = (bars - 1) / 2;
    for (let i = 0; i < bars; i++) {
      const dist = center === 0 ? 0 : Math.abs(i - center) / center;
      const wave = (Math.sin(now / 220 + i * 0.7) + 1) / 2;
      const jitter = Math.random() * 0.4;
      const value = Math.max(lowLevel, Math.min(1, 0.35 + (1 - dist) * 0.4 * wave + jitter));
      levels[i] = value;
    }
  }

  $effect(() => {
    if (levels.length !== bars) {
      levels = Array.from({ length: bars }, () => lowLevel);
    }
    if (active) {
      interval = setInterval(tick, 50);
    } else {
      if (interval) clearInterval(interval);
      interval = undefined;
      for (let i = 0; i < bars; i++) levels[i] = lowLevel;
    }
  });

  onMount(() => () => {
    if (interval) clearInterval(interval);
  });
</script>

<div class="flex items-end gap-0.5" style={`height: ${height}px;`} aria-hidden="true">
  {#each levels as v, i (i)}
    <span
      class="w-0.75 rounded-sm transition-[height,background-color] duration-100 ease-out"
      style={`height: ${Math.max(8, v * 100)}%; background: linear-gradient(180deg, var(--accent), var(--accent-soft));`}
    ></span>
  {/each}
</div>
