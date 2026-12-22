<script lang="ts">
  import { sessionStore } from "#lib/stores/session.svelte.ts";
  import { discoverStore, myLibraryStore } from "#lib/stores/library.svelte.ts";
  import { voicePackDetailsStore } from "#lib/stores/voice-pack-details.svelte.ts";
  import CircleDot from "@lucide/svelte/icons/circle-dot";
  import Package from "@lucide/svelte/icons/package";
  import Download from "@lucide/svelte/icons/download";
  import {
    formatBytes,
    formatSpeed,
    progressPercent,
    progressSpeed,
    type DownloadProgress,
  } from "#lib/stores/install-actions.svelte.ts";

  function statusLabel(status: typeof sessionStore.status): string {
    if (typeof status === "object" && "Failed" in status) return `Błąd: ${status.Failed.reason}`;
    switch (status) {
      case "Idle":
        return "Brak sesji";
      case "LoadingVoicePack":
        return "Ładowanie voicepacka…";
      case "InitializingAudio":
        return "Inicjalizacja audio…";
      case "Listening":
        return "Nasłuchiwanie";
      case "Stopped":
        return "Brak sesji";
      default:
        return String(status);
    }
  }

  function findActiveDownload(): { id: string; name: string; progress: DownloadProgress } | null {
    const feeds = [discoverStore, myLibraryStore];
    const named = (id: string) =>
      feeds.flatMap((s) => s.items).find((i) => discoverStore.itemKey(i) === id) ??
      voicePackDetailsStore.item;
    for (const progress of [...feeds.map((s) => s.progress), voicePackDetailsStore.progress]) {
      for (const [id, p] of Object.entries(progress)) {
        if (p.downloaded != null && p.total != null && p.downloaded < p.total) {
          return { id, name: named(id)?.name ?? id, progress: p };
        }
      }
    }
    return null;
  }

  function dotClass(status: typeof sessionStore.status): string {
    if (sessionStore.active) return "text-accent";
    if (typeof status === "object" && "Failed" in status) return "text-destructive";
    return "text-foreground-subtle";
  }

  let activeDownload = $derived(findActiveDownload());
  let pct = $derived(activeDownload ? progressPercent(activeDownload.progress) : 0);
  let speed = $derived(activeDownload ? progressSpeed(activeDownload.progress) : 0);
  let downloadedStr = $derived(
    activeDownload?.progress.downloaded != null
      ? formatBytes(activeDownload.progress.downloaded)
      : "—",
  );
  let totalStr = $derived(
    activeDownload?.progress.total != null ? formatBytes(activeDownload.progress.total) : "—",
  );
</script>

<footer
  class="flex h-9 shrink-0 items-center justify-between gap-4 border-t border-border bg-[var(--chrome)] px-3 text-sm"
>
  <div class="flex min-w-0 items-center gap-3">
    <span class="text-foreground-muted inline-flex shrink-0 items-center gap-1.5 px-1.5 py-0.5">
      <span class="relative inline-flex items-center justify-center">
        <CircleDot class="size-3.5 {dotClass(sessionStore.status)}" aria-hidden="true" />
      </span>
      <span>{statusLabel(sessionStore.status)}</span>
    </span>

    {#if sessionStore.voicePackName && !sessionStore.ended && !activeDownload}
      <span class="text-foreground-subtle opacity-50" aria-hidden="true">·</span>
      <span class="flex min-w-0 items-center gap-1">
        <Package class="text-foreground-subtle size-3 shrink-0" aria-hidden="true" />
        <span class="text-foreground-muted truncate">{sessionStore.voicePackName}</span>
      </span>
    {/if}
  </div>

  {#if activeDownload}
    <div class="text-foreground-muted flex min-w-0 items-center gap-4 text-sm">
      <span class="flex items-center gap-1.5">
        <Download class="text-accent size-4" />
        <span class="text-foreground font-semibold">{activeDownload.name}</span>
      </span>

      <div
        class="bg-foreground/15 relative h-2 w-40 overflow-hidden rounded-full"
        role="progressbar"
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={pct}
      >
        <div
          class="absolute inset-y-0 left-0 rounded-full"
          style={`width: ${pct}%; background: var(--accent);`}
        ></div>
      </div>

      <span class="text-foreground font-semibold tabular-nums">{pct}%</span>
      <span class="tabular-nums">{downloadedStr} / {totalStr}</span>
      <span class="text-foreground tabular-nums">{formatSpeed(speed)}</span>
    </div>
  {/if}
</footer>
