<script lang="ts">
  import { onDestroy, untrack } from "svelte";
  import Monitor from "@lucide/svelte/icons/monitor";
  import AppWindow from "@lucide/svelte/icons/app-window";
  import RefreshCw from "@lucide/svelte/icons/refresh-cw";
  import Check from "@lucide/svelte/icons/check";
  import Minimize2 from "@lucide/svelte/icons/minimize-2";
  import Video from "@lucide/svelte/icons/video";
  import * as Dialog from "#lib/components/ui/dialog/index.ts";
  import { Button } from "#lib/components/ui/button/index.ts";
  import { SvelteMap, SvelteSet } from "svelte/reactivity";
  import {
    commands,
    type CaptureDeviceInfo,
    type CaptureTarget,
    type MonitorInfo,
    type WindowInfo,
  } from "#lib/bindings.ts";
  import { bumpModal } from "#lib/stores/ui-overlay.svelte.ts";
  import { windowLabel } from "#lib/utils/window-label.ts";

  type Props = {
    open: boolean;
    mode: "Ocr" | "Hook";
    selected: CaptureTarget | null;
    onConfirm: (target: CaptureTarget, windowInfo: WindowInfo | null, label: string) => void;
    devicesSupported?: boolean;
  };

  let {
    open = $bindable(false),
    mode,
    selected,
    onConfirm,
    devicesSupported = true,
  }: Props = $props();

  let monitors = $state<MonitorInfo[]>([]);
  let windows = $state<WindowInfo[]>([]);
  let devices = $state<CaptureDeviceInfo[]>([]);
  let deviceError = $state<string | null>(null);
  let metadataLoading = $state(false);
  let metadataError = $state<string | null>(null);
  let thumbnailsLoading = $state(false);
  let thumbnailError = $state<string | null>(null);

  type ThumbEntry = {
    key: string;
    target: CaptureTarget;
    label: string;
    sublabel: string;
    width: number;
    height: number;
    thumb: string | null;
    loading: boolean;
    error: string | null;
    kind: "monitor" | "window" | "device";
    minimized: boolean;
  };

  let monitorThumbs = $state<ThumbEntry[]>([]);
  let windowThumbs = $state<ThumbEntry[]>([]);
  let deviceThumbs = $state<ThumbEntry[]>([]);
  // Only drives the checkmark on the currently-active target when the
  // dialog reopens (seeded from `selected` below) — picking a new target
  // confirms and closes immediately, so it's never set from a click.
  let localSelection = $state<CaptureTarget | null>(null);

  const thumbCache = new SvelteMap<string, { dataUrl: string | null; error: string | null }>();

  let generation = 0;
  let metadataGeneration = 0;
  let thumbnailGeneration = 0;

  function entryKey(target: CaptureTarget): string {
    if (target.kind === "window") return `window-${target.hwnd}`;
    if (target.kind === "monitor") return `monitor-${target.id}`;
    if (target.kind === "device") return `device-${target.id}`;
    return "monitor-primary";
  }

  function cardKey(target: CaptureTarget): string {
    return entryKey(target);
  }

  function buildMonitorEntries(): ThumbEntry[] {
    if (mode !== "Ocr") return [];
    return monitors.map((m) => {
      const target: CaptureTarget = m.is_primary
        ? { kind: "primary" }
        : { kind: "monitor", id: m.id };
      const key = cardKey(target);
      const cached = thumbCache.get(key);
      return {
        key,
        target,
        label: m.is_primary ? "Ekran główny" : m.name,
        sublabel: `${m.width}×${m.height}`,
        width: m.width,
        height: m.height,
        thumb: cached?.dataUrl ?? null,
        loading: !cached,
        error: cached?.error ?? null,
        kind: "monitor",
        minimized: false,
      };
    });
  }

  function buildDeviceEntries(): ThumbEntry[] {
    return devices.map((d) => {
      const target: CaptureTarget = { kind: "device", id: d.id, name: d.name };
      const key = cardKey(target);
      const cached = thumbCache.get(key);
      return {
        key,
        target,
        label: d.name,
        sublabel: "Urządzenie wideo",
        width: 0,
        height: 0,
        thumb: cached?.dataUrl ?? null,
        loading: !cached,
        error: cached?.error ?? null,
        kind: "device",
        minimized: false,
      };
    });
  }

  // A capture card that is unplugged, busy or blocked by camera privacy must
  // not take the screens and windows down with it.
  async function listDevices(): Promise<CaptureDeviceInfo[]> {
    if (mode !== "Ocr" || !devicesSupported) return [];
    try {
      return await commands.listCaptureDevices();
    } catch (e) {
      deviceError = String(e);
      return [];
    }
  }

  function buildWindowEntries(): ThumbEntry[] {
    return windows.map((w) => {
      const target: CaptureTarget = { kind: "window", hwnd: w.hwnd, title: w.title };
      const key = cardKey(target);
      const cached = thumbCache.get(key);
      const label = windowLabel(w);
      return {
        key,
        target,
        label,
        // An untitled window already falls back to its app name, so showing it again
        // underneath would just print the same string twice.
        sublabel: w.app_name === label ? "" : w.app_name,
        width: w.geometry?.width ?? 0,
        height: w.geometry?.height ?? 0,
        thumb: cached?.dataUrl ?? null,
        // A minimized window has no frames to capture, so no thumbnail is ever requested
        // for it — never show it as pending.
        loading: !cached && !w.minimized,
        error: cached?.error ?? null,
        kind: "window",
        minimized: w.minimized,
      };
    });
  }

  function pruneCache(keepKeys: Set<string>): void {
    for (const key of Array.from(thumbCache.keys())) {
      if (!keepKeys.has(key)) thumbCache.delete(key);
    }
  }

  async function loadMetadata(myGeneration: number) {
    metadataLoading = true;
    metadataError = null;
    deviceError = null;
    try {
      const [mon, win, dev] = await Promise.all([
        mode === "Ocr" ? commands.listMonitors() : Promise.resolve([]),
        commands.listWindows(),
        listDevices(),
      ]);
      if (myGeneration !== metadataGeneration) return;
      monitors = mon;
      windows = win;
      devices = dev;

      const keep = new SvelteSet<string>();
      for (const m of mon) {
        const target: CaptureTarget = m.is_primary
          ? { kind: "primary" }
          : { kind: "monitor", id: m.id };
        keep.add(cardKey(target));
      }
      for (const w of win) {
        keep.add(`window-${w.hwnd}`);
      }
      for (const d of dev) {
        keep.add(`device-${d.id}`);
      }
      pruneCache(keep);

      monitorThumbs = buildMonitorEntries();
      windowThumbs = buildWindowEntries();
      deviceThumbs = buildDeviceEntries();
      void refreshThumbnails(myGeneration);
    } catch (e) {
      if (myGeneration !== metadataGeneration) return;
      metadataError = String(e);
    } finally {
      if (myGeneration === metadataGeneration) {
        metadataLoading = false;
      }
    }
  }

  async function refreshThumbnails(myGeneration: number) {
    // Minimized windows are excluded: WGC has no frames to hand back for an iconic window,
    // so each one would just burn the full frame timeout on the small worker pool before
    // failing. The card shows a "zminimalizowane" placeholder instead.
    const screens = [...monitorThumbs, ...windowThumbs].filter((e) => !e.minimized);
    if (screens.length === 0 && deviceThumbs.length === 0) return;
    thumbnailGeneration = myGeneration;
    thumbnailsLoading = true;
    thumbnailError = null;
    // Capture cards take a second or more to open, so they get their own batch
    // instead of holding every screen and window preview back.
    await Promise.all([
      captureBatch(myGeneration, screens),
      captureBatch(myGeneration, deviceThumbs),
    ]);
    if (myGeneration === thumbnailGeneration) {
      thumbnailsLoading = false;
    }
  }

  async function captureBatch(myGeneration: number, entries: ThumbEntry[]) {
    if (entries.length === 0) return;
    try {
      const result = await commands.captureTargetThumbnails(entries.map((e) => e.target));
      if (myGeneration !== thumbnailGeneration) return;

      for (const item of result.results) {
        const key = entryKey(item.target);
        thumbCache.set(key, { dataUrl: item.data_url, error: item.error });
      }

      applyCacheToEntries();
    } catch (e) {
      if (myGeneration !== thumbnailGeneration) return;
      thumbnailError = String(e);
    }
  }

  function withCached(entries: ThumbEntry[]): ThumbEntry[] {
    return entries.map((e) => {
      const cached = thumbCache.get(e.key);
      if (!cached) return e;
      return { ...e, thumb: cached.dataUrl, error: cached.error, loading: false };
    });
  }

  function applyCacheToEntries() {
    monitorThumbs = withCached(monitorThumbs);
    windowThumbs = withCached(windowThumbs);
    deviceThumbs = withCached(deviceThumbs);
  }

  async function loadAll(myGeneration: number) {
    metadataGeneration = myGeneration;
    await loadMetadata(myGeneration);
  }

  function refresh() {
    void loadAll(++generation);
  }

  function pick(entry: ThumbEntry) {
    const windowInfo =
      entry.target.kind === "window"
        ? (windows.find((w) => w.hwnd === entry.target.hwnd) ?? null)
        : null;
    onConfirm(entry.target, windowInfo, entry.label);
    open = false;
  }

  function isSelected(entry: ThumbEntry): boolean {
    if (!localSelection) return false;
    if (localSelection.kind !== entry.target.kind) return false;
    if (localSelection.kind === "monitor" && entry.target.kind === "monitor") {
      return localSelection.id === entry.target.id;
    }
    if (localSelection.kind === "window" && entry.target.kind === "window") {
      return localSelection.hwnd === entry.target.hwnd;
    }
    if (localSelection.kind === "primary" && entry.target.kind === "primary") {
      return true;
    }
    if (localSelection.kind === "device" && entry.target.kind === "device") {
      return localSelection.id === entry.target.id;
    }
    return false;
  }

  $effect(() => {
    if (open) {
      localSelection = selected;
      void loadAll(++generation);
    } else {
      generation++;
      metadataGeneration++;
      thumbnailGeneration++;
      // Drop every captured thumbnail once the dialog closes — the base64
      // JPEG for each enumerated window/monitor would otherwise linger in
      // memory for the parent component's whole lifetime, not just while
      // the picker is open.
      thumbCache.clear();
      monitorThumbs = [];
      windowThumbs = [];
      deviceThumbs = [];
      monitors = [];
      windows = [];
      devices = [];
      metadataError = null;
      deviceError = null;
      thumbnailError = null;
    }
  });

  let prevPickerOpen = false;
  $effect(() => {
    const current = open;
    untrack(() => {
      if (current && !prevPickerOpen) bumpModal(1);
      if (!current && prevPickerOpen) bumpModal(-1);
      prevPickerOpen = current;
    });
  });

  onDestroy(() => {
    thumbCache.clear();
  });
</script>

<!--
  Launcher-style source picker: dense 16:9 thumbnails, the label underneath,
  selection shown by an accent outline on the thumbnail. No card chrome.
-->
{#snippet targetCard(entry: ThumbEntry)}
  {@const Icon = entry.kind === "monitor" ? Monitor : entry.kind === "device" ? Video : AppWindow}
  {@const selected = isSelected(entry)}
  <button
    type="button"
    class="group flex min-w-0 flex-col gap-1.5 rounded text-left outline-none"
    aria-pressed={selected}
    onclick={() => pick(entry)}
  >
    <div
      class="bg-surface relative flex aspect-video w-full items-center justify-center overflow-hidden rounded ring-offset-2 ring-offset-[var(--popover)] transition-shadow {selected
        ? 'ring-accent ring-2'
        : 'group-hover:ring-border-strong group-focus-visible:ring-ring group-hover:ring-1 group-focus-visible:ring-2'}"
    >
      {#if entry.thumb}
        <img src={entry.thumb} alt={entry.label} class="h-full w-full object-cover" />
        {#if entry.loading}
          <span
            class="absolute right-1.5 bottom-1.5 flex size-5 items-center justify-center rounded-sm bg-black/70"
            aria-hidden="true"
          >
            <span
              class="size-3 animate-spin rounded-full border-2 border-white/80 border-t-transparent"
            ></span>
          </span>
        {/if}
      {:else if entry.loading}
        <div
          class="border-foreground-subtle h-4 w-4 animate-spin rounded-full border-2 border-t-transparent"
        ></div>
      {:else if entry.minimized}
        <div class="text-foreground-subtle flex flex-col items-center gap-1 text-ui-meta">
          <Minimize2 class="h-5 w-5" />
          <span>zminimalizowane</span>
        </div>
      {:else}
        <!-- A device's error says why (busy, no signal, blocked camera access),
             which the user can act on; screens only ever fail transiently. -->
        <div
          class="text-foreground-subtle flex flex-col items-center gap-1 px-3 text-center text-ui-meta"
          data-tooltip={entry.kind === "device" ? entry.error : undefined}
        >
          <Icon class="h-5 w-5" />
          <span>{entry.kind === "device" ? "brak obrazu" : "brak podglądu"}</span>
        </div>
      {/if}

      {#if selected}
        <div
          class="bg-accent absolute top-1.5 right-1.5 flex h-5 w-5 items-center justify-center rounded-full text-white"
        >
          <Check class="h-3 w-3" />
        </div>
      {/if}
    </div>

    <div class="flex min-w-0 flex-col px-0.5">
      <span class="text-foreground truncate text-ui-label font-medium">{entry.label}</span>
      <span class="text-foreground-subtle flex items-center gap-1 truncate text-ui-meta">
        {#if entry.sublabel}
          <span class="truncate">{entry.sublabel}</span>
        {/if}
        {#if entry.kind === "window" && entry.width > 0}
          <span class="shrink-0 font-mono"
            >{#if entry.sublabel}·&nbsp;{/if}{entry.width}×{entry.height}</span
          >
        {/if}
      </span>
    </div>
  </button>
{/snippet}

{#snippet targetSection(title: string, Icon: typeof Monitor, entries: ThumbEntry[])}
  <section class="flex flex-col gap-3 pb-6 last:pb-0">
    <div class="flex items-center gap-2">
      <Icon class="text-foreground-subtle h-4 w-4" />
      <h3 class="text-foreground text-sm font-semibold">{title}</h3>
      <span class="text-foreground-subtle text-xs">{entries.length}</span>
    </div>
    <div class="grid grid-cols-2 gap-x-3 gap-y-4 sm:grid-cols-3 lg:grid-cols-4">
      {#each entries as entry (entry.key)}
        {@render targetCard(entry)}
      {/each}
    </div>
  </section>
{/snippet}

<Dialog.Root bind:open sound={false}>
  <Dialog.Content class="max-w-5xl gap-0 p-0">
    <Dialog.Header class="border-border border-b px-6 pt-5 pb-4 pr-14">
      <div class="flex items-center justify-between gap-4">
        <Dialog.Title>Wybierz cel przechwytywania</Dialog.Title>
        <div class="flex items-center gap-3">
          <span class="text-foreground-subtle text-xs">
            {monitorThumbs.length + windowThumbs.length + deviceThumbs.length} dostępnych celów
          </span>
          <Button
            size="sm"
            variant="ghost"
            onclick={refresh}
            disabled={metadataLoading || thumbnailsLoading}
          >
            <RefreshCw class="h-3.5 w-3.5" />
            Odśwież
          </Button>
        </div>
      </div>
      <Dialog.Description>
        {mode === "Ocr"
          ? "Wybierz ekran, okno aplikacji lub kartę przechwytywania, z której odczytamy napisy."
          : "Wybierz okno aplikacji gry do wstrzyknięcia wtyczki."}
      </Dialog.Description>
    </Dialog.Header>

    {#if metadataError}
      <div
        class="border-destructive/40 text-destructive mx-6 mt-4 rounded border border-l-2 px-3 py-2 text-xs"
        role="alert"
      >
        {metadataError}
      </div>
    {:else if thumbnailError}
      <div
        class="border-destructive/40 text-destructive mx-6 mt-4 rounded border border-l-2 px-3 py-2 text-xs"
        role="alert"
      >
        {thumbnailError}
      </div>
    {/if}
    {#if deviceError}
      <div
        class="border-warning/40 text-warning mx-6 mt-4 rounded border border-l-2 px-3 py-2 text-xs"
        role="alert"
      >
        Nie udało się wczytać kart przechwytywania: {deviceError}
      </div>
    {/if}

    <div class="scrollbar-thin max-h-[70vh] overflow-y-auto px-6 py-5">
      {#if metadataLoading && monitorThumbs.length === 0 && windowThumbs.length === 0}
        <div class="grid grid-cols-2 gap-x-3 gap-y-4 sm:grid-cols-3 lg:grid-cols-4">
          {#each [0, 1, 2, 3, 4, 5, 6, 7] as i (i)}
            <div class="bg-surface flex aspect-video items-center justify-center rounded">
              <div
                class="border-foreground-subtle h-4 w-4 animate-spin rounded-full border-2 border-t-transparent"
              ></div>
            </div>
          {/each}
        </div>
      {:else}
        {#if monitorThumbs.length > 0}
          {@render targetSection("Ekrany", Monitor, monitorThumbs)}
        {/if}

        {#if deviceThumbs.length > 0}
          {@render targetSection("Karty przechwytywania", Video, deviceThumbs)}
        {/if}

        {#if windowThumbs.length > 0}
          {@render targetSection("Okna", AppWindow, windowThumbs)}
        {/if}

        {#if monitorThumbs.length === 0 && windowThumbs.length === 0 && deviceThumbs.length === 0 && !metadataLoading}
          <div class="text-foreground-muted flex flex-col items-center gap-2 py-12 text-sm">
            <Monitor class="h-8 w-8" />
            <p>Brak dostępnych celów przechwytywania.</p>
          </div>
        {/if}
      {/if}
    </div>
  </Dialog.Content>
</Dialog.Root>
