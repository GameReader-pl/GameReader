<script lang="ts">
  import Monitor from "@lucide/svelte/icons/monitor";
  import AppWindow from "@lucide/svelte/icons/app-window";
  import RefreshCcw from "@lucide/svelte/icons/refresh-ccw";
  import ChevronsUpDown from "@lucide/svelte/icons/chevrons-up-down";
  import { Button } from "#lib/components/ui/button/index.ts";
  import { Input } from "#lib/components/ui/input/index.ts";
  import * as Dialog from "#lib/components/ui/dialog/index.ts";
  import {
    commands,
    type CaptureTarget,
    type MonitorInfo,
    type WindowInfo,
  } from "#lib/bindings.ts";
  import { windowLabel } from "#lib/utils/window-label.ts";

  interface Props {
    /** Receives the capture target every time the selection changes. */
    onTargetChange: (target: CaptureTarget) => void;
  }

  let { onTargetChange }: Props = $props();

  type TargetKind = "monitor" | "window";

  let windows = $state<WindowInfo[]>([]);
  let monitors = $state<MonitorInfo[]>([]);
  let loadingWindows = $state(false);
  let loadingMonitors = $state(false);
  let monitorPickerOpen = $state(false);
  let windowPickerOpen = $state(false);
  let windowSearch = $state("");

  let targetKind = $state<TargetKind>("monitor");
  let selectedMonitorId = $state<number | null>(null);
  let selectedWindowHwnd = $state<number | null>(null);
  // Stays the raw Win32 title because it feeds `CaptureTarget.title`, which
  // re-identifies the window after a re-create event. Display goes through
  // `windowLabel`, which falls back to the app name for untitled games.
  let selectedWindowTitle = $state("");

  const selectedWindowLabel = $derived.by(() => {
    const w = windows.find((x) => x.hwnd === selectedWindowHwnd);
    return w ? windowLabel(w) : "";
  });

  const filteredWindows = $derived.by(() => {
    const query = windowSearch.trim().toLowerCase();
    return query ? windows.filter((w) => windowLabel(w).toLowerCase().includes(query)) : windows;
  });

  /** The system's main display, falling back to the first listed one. The
   * list order is enumeration order, so "Monitor 1" is often not the screen
   * the game runs on. */
  function defaultMonitor(list: MonitorInfo[]): MonitorInfo | null {
    return list.find((m) => m.is_primary) ?? list[0] ?? null;
  }

  const selectedMonitor = $derived(
    monitors.find((m) => m.id === selectedMonitorId) ?? defaultMonitor(monitors),
  );

  function monitorLabel(m: MonitorInfo): string {
    return `Monitor ${monitors.indexOf(m) + 1}${m.is_primary ? " (główny)" : ""}`;
  }

  const selectedTarget = $derived<CaptureTarget>(
    targetKind === "monitor"
      ? selectedMonitor
        ? { kind: "monitor", id: selectedMonitor.id }
        : { kind: "primary" }
      : selectedWindowHwnd === null
        ? { kind: "primary" }
        : { kind: "window", hwnd: selectedWindowHwnd, title: selectedWindowTitle },
  );

  $effect(() => {
    onTargetChange(selectedTarget);
  });

  $effect(() => {
    void refreshWindows();
    void refreshMonitors();
    return () => {
      windows = [];
      monitors = [];
    };
  });

  async function refreshWindows() {
    loadingWindows = true;
    try {
      windows = await commands.listWindows();
    } finally {
      loadingWindows = false;
    }
  }

  async function refreshMonitors() {
    loadingMonitors = true;
    try {
      monitors = await commands.listMonitors();
      // Keep a still-connected choice; otherwise start on the main display.
      if (!monitors.some((m) => m.id === selectedMonitorId)) {
        selectedMonitorId = defaultMonitor(monitors)?.id ?? null;
      }
    } finally {
      loadingMonitors = false;
    }
  }

  function openWindowPicker() {
    windowPickerOpen = true;
    windowSearch = "";
    void refreshWindows();
  }

  const kinds: { value: TargetKind; label: string; icon: typeof Monitor }[] = [
    { value: "monitor", label: "Monitor", icon: Monitor },
    { value: "window", label: "Okno", icon: AppWindow },
  ];

  const triggerLabel = $derived(
    targetKind === "monitor"
      ? selectedMonitor
        ? monitorLabel(selectedMonitor)
        : "Wybierz monitor…"
      : selectedWindowLabel || "Wybierz okno…",
  );
  const loading = $derived(targetKind === "monitor" ? loadingMonitors : loadingWindows);
</script>

<div class="grid gap-2">
  <div
    class="border-border bg-background grid grid-cols-2 gap-0.5 rounded-md border p-0.5"
    role="group"
    aria-label="Rodzaj źródła"
  >
    {#each kinds as kind (kind.value)}
      {@const Icon = kind.icon}
      <button
        type="button"
        aria-pressed={targetKind === kind.value}
        class="focus-visible:ring-ring inline-flex h-7 items-center justify-center gap-1.5 rounded-sm text-xs font-medium outline-none transition-colors duration-(--duration-fast) focus-visible:ring-2 {targetKind ===
        kind.value
          ? 'bg-surface text-foreground'
          : 'text-foreground-muted hover:text-foreground'}"
        onclick={() => (targetKind = kind.value)}
      >
        <Icon class="size-3.5" aria-hidden="true" />
        {kind.label}
      </button>
    {/each}
  </div>

  <div class="flex items-center gap-1">
    <Button
      variant="outline"
      size="lg"
      class="min-w-0 flex-1 justify-between font-normal"
      onclick={() => (targetKind === "monitor" ? (monitorPickerOpen = true) : openWindowPicker())}
      title={triggerLabel}
    >
      <span class="truncate">{triggerLabel}</span>
      <ChevronsUpDown class="text-foreground-muted" aria-hidden="true" />
    </Button>
    <Button
      variant="ghost"
      size="icon-lg"
      onclick={() => void (targetKind === "monitor" ? refreshMonitors() : refreshWindows())}
      disabled={loading}
      aria-label={targetKind === "monitor" ? "Odśwież listę monitorów" : "Odśwież listę okien"}
      data-tooltip={targetKind === "monitor" ? "Odśwież listę monitorów" : "Odśwież listę okien"}
    >
      <RefreshCcw class={loading ? "animate-spin motion-reduce:animate-none" : ""} />
    </Button>
  </div>
</div>

<Dialog.Root bind:open={monitorPickerOpen}>
  <Dialog.Content class="max-w-md">
    <Dialog.Header>
      <Dialog.Title>Wybierz monitor</Dialog.Title>
      <Dialog.Description>Ekran, z którego podgląd przechwytuje ROI.</Dialog.Description>
    </Dialog.Header>
    <div class="scrollbar-thin max-h-80 overflow-y-auto px-6 pb-6">
      <div class="flex flex-col gap-1">
        {#each monitors as m (m.id)}
          <button
            type="button"
            class="hover:bg-surface flex items-center justify-between rounded-md border px-3 py-2 text-left transition-colors {m.id ===
            selectedMonitorId
              ? 'border-accent bg-accent-soft'
              : 'border-border bg-background'}"
            onclick={() => {
              selectedMonitorId = m.id;
              monitorPickerOpen = false;
            }}
          >
            <span class="text-sm font-medium">{monitorLabel(m)}</span>
            <span class="text-foreground-muted font-mono text-xs tabular-nums"
              >{m.width}×{m.height}</span
            >
          </button>
        {/each}
      </div>
    </div>
  </Dialog.Content>
</Dialog.Root>

<Dialog.Root bind:open={windowPickerOpen}>
  <Dialog.Content class="max-w-lg">
    <Dialog.Header>
      <Dialog.Title>Wybierz okno</Dialog.Title>
      <Dialog.Description>Okno gry, z którego podgląd przechwytuje ROI.</Dialog.Description>
    </Dialog.Header>
    <div class="px-6 pb-3">
      <Input
        value={windowSearch}
        oninput={(e) => (windowSearch = e.currentTarget.value)}
        placeholder="Szukaj okna…"
        aria-label="Szukaj okna"
      />
    </div>
    <div class="scrollbar-thin max-h-80 overflow-y-auto px-6 pb-6">
      <div class="flex flex-col gap-1">
        {#each filteredWindows as w (w.hwnd)}
          <button
            type="button"
            class="hover:bg-surface flex items-center justify-between gap-3 rounded-md border px-3 py-2 text-left transition-colors {w.hwnd ===
            selectedWindowHwnd
              ? 'border-accent bg-accent-soft'
              : 'border-border bg-background'}"
            onclick={() => {
              selectedWindowHwnd = w.hwnd;
              selectedWindowTitle = w.title;
              windowPickerOpen = false;
            }}
          >
            <span class="min-w-0 flex-1 truncate text-sm font-medium">{windowLabel(w)}</span>
            <span class="text-foreground-muted shrink-0 font-mono text-xs tabular-nums">
              hwnd {w.hwnd}
            </span>
          </button>
        {:else}
          <p class="text-foreground-muted px-3 py-6 text-center text-sm">
            Żadne okno nie pasuje do wyszukiwania.
          </p>
        {/each}
      </div>
    </div>
  </Dialog.Content>
</Dialog.Root>
