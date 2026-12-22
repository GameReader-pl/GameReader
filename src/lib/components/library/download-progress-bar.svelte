<script lang="ts">
  import {
    formatBytes,
    formatSpeed,
    progressPercent,
    progressSpeed,
    type DownloadProgress,
  } from "#lib/stores/install-actions.svelte.ts";

  interface Props {
    progress: DownloadProgress;
  }

  let { progress }: Props = $props();

  const pct = $derived(progressPercent(progress));
  const speed = $derived(progressSpeed(progress));
  const downloadedStr = $derived(
    progress.downloaded != null ? formatBytes(progress.downloaded) : "—",
  );
  const totalStr = $derived(progress.total != null ? formatBytes(progress.total) : "—");
</script>

<div class="flex w-full flex-col gap-1.5">
  <div
    class="bg-foreground/15 relative h-2 w-full overflow-hidden rounded-full"
    role="progressbar"
    aria-valuemin={0}
    aria-valuemax={100}
    aria-valuenow={pct}
  >
    <div
      class="absolute inset-y-0 left-0 rounded-full transition-[width] duration-200 ease-out"
      style={`width: ${pct}%; background: linear-gradient(90deg, var(--accent), var(--accent-hover));`}
    ></div>
  </div>

  <div class="grid grid-cols-3 text-xs font-mono tabular-nums">
    <span class="text-foreground-muted text-left">{pct}%</span>
    <span class="text-foreground-muted text-center">{downloadedStr} / {totalStr}</span>
    <span class="text-foreground-muted text-right">{formatSpeed(speed)}</span>
  </div>
</div>
