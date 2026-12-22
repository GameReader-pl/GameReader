<script lang="ts">
  import Play from "@lucide/svelte/icons/play";
  import Square from "@lucide/svelte/icons/square";
  import ScanLine from "@lucide/svelte/icons/scan-line";
  import { Button } from "#lib/components/ui/button/index.ts";
  import type { LiveOcrState } from "./live-ocr-state.svelte";

  interface Props {
    state: LiveOcrState;
  }

  let { state }: Props = $props();

  const canRun = $derived(!state.sessionActive && !!state.preset && !!state.roiName);

  /** Why the run buttons are disabled, or what the preview is doing now. */
  const status = $derived.by((): { tone: "idle" | "live" | "busy" | "off"; text: string } => {
    if (state.sessionActive) return { tone: "off", text: "Sesja używa OCR" };
    if (!state.preset) return { tone: "off", text: "Wczytaj preset, aby zacząć" };
    if (!state.roiName) return { tone: "off", text: "Wybierz ROI" };
    if (state.looping) return { tone: "live", text: `Pętla co ${state.captureInterval} ms` };
    if (state.running) return { tone: "busy", text: "Odczyt…" };
    return { tone: "idle", text: "Gotowy" };
  });

  const lampClass = $derived(
    {
      live: "bg-success",
      busy: "bg-accent",
      idle: "border-foreground-muted border",
      off: "border-foreground-subtle border border-dashed",
    }[status.tone],
  );
</script>

<div class="grid gap-2.5">
  <div class="grid grid-cols-[minmax(0,1fr)_auto] gap-2">
    <Button
      size="lg"
      variant={state.looping ? "destructive" : "default"}
      onclick={() => state.toggleLoop()}
      disabled={!canRun}
      data-tooltip={state.looping
        ? "Zatrzymaj ciągłe przechwytywanie OCR"
        : "Przechwytuj i czytaj ROI w pętli"}
    >
      {#if state.looping}
        <Square />
        Zatrzymaj
      {:else}
        <Play />
        Czytaj w pętli
      {/if}
    </Button>
    <Button
      size="lg"
      variant="outline"
      onclick={() => void state.runOnce()}
      disabled={!canRun || state.running || state.looping}
      data-tooltip="Przechwyć i odczytaj jedną klatkę"
    >
      <ScanLine />
      Uruchom raz
    </Button>
  </div>
  <p class="text-foreground-muted flex items-center gap-2 text-xs" aria-live="polite">
    <span
      class="size-2 shrink-0 rounded-full {lampClass} {status.tone === 'live'
        ? 'motion-safe:animate-pulse'
        : ''}"
      aria-hidden="true"
    ></span>
    <span class="min-w-0 flex-1 truncate">{status.text}</span>
    {#if state.frames > 0}
      <span class="font-mono tabular-nums">klatka {state.frames}</span>
    {/if}
  </p>
</div>
