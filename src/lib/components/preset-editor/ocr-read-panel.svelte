<script lang="ts">
  import type { Snippet } from "svelte";
  import ScanText from "@lucide/svelte/icons/scan-text";
  import Loader2 from "@lucide/svelte/icons/loader-2";
  import AlertTriangle from "@lucide/svelte/icons/alert-triangle";
  import ShieldOff from "@lucide/svelte/icons/shield-off";
  import Check from "@lucide/svelte/icons/check";
  import { Button } from "#lib/components/ui/button/index.ts";
  import type { LineMeasurement, RoiPreviewResult } from "#lib/bindings.ts";
  import { countLabel } from "#lib/utils/format.ts";
  import { MISS_LABELS } from "./line-appearance";
  import type { MaskGate } from "./signal-verdict";
  import { rejectReason } from "./signal-verdict";

  type Props = {
    loading: boolean;
    result: RoiPreviewResult | null;
    error: string | null;
    /** Whether the active ROI opted into per-line tracking — changes what the
     *  recognised text means, so the panel says so. */
    multiLine: boolean;
    /** The preview's configured `confidence_threshold`, shown next to a
     *  low-confidence rejection so the author knows how far to lower it. */
    confidenceThreshold?: number | null;
    /** How the active ROI's mask combines its colours, for the reject reason. */
    signalGate?: MaskGate;
    onReadOcr: () => void;
    canRead?: boolean;
    emptyMessage?: string;
    /** Teaches the ROI's line-appearance check that a line is a subtitle.
     *  Without it the panel offers no learn buttons. */
    onLearnLine?: (measured: LineMeasurement) => void;
    /** Follow-up actions shown beside the read button. */
    actions?: Snippet;
  };

  let {
    loading,
    result,
    error,
    multiLine,
    confidenceThreshold = null,
    signalGate = { combinator: "any" },
    onReadOcr,
    canRead = true,
    emptyMessage = "Odczytaj tekst z zaznaczonego obszaru.",
    onLearnLine,
    actions,
  }: Props = $props();

  const appearanceRejected = $derived(result?.appearance_rejected ?? []);

  function percent(value: number): string {
    return `${Math.round(value * 100)}%`;
  }

  function rgb(color: readonly number[]): string {
    return color.join("/");
  }

  const REJECT_LABELS: Record<NonNullable<RoiPreviewResult["rejected_reason"]>, string> = {
    center_line: "poza pasem filtra położenia",
    too_short: "za krótkie",
    low_confidence: "niepewny odczyt",
    speaker_color: "kolor imienia mówcy",
    line_appearance: "wygląd linii",
  };

  const maskReason = $derived(
    result?.signal_diagnostics
      ? rejectReason(result.signal_diagnostics, result.signal_pixel_counts, signalGate)
      : null,
  );

  const rejectedLabel = $derived.by(() => {
    if (!result?.rejected_reason) return null;
    const base = REJECT_LABELS[result.rejected_reason];
    if (result.rejected_reason === "low_confidence" && result.rejected_confidence != null) {
      // One decimal: 69.6% against a required 70% must not read as equal.
      const value = `${(result.rejected_confidence * 100).toFixed(1).replace(".", ",")}%`;
      const threshold =
        confidenceThreshold != null ? `, wymagane ${percent(confidenceThreshold)}` : "";
      return `Odrzucone (${base}: ${value}${threshold}):`;
    }
    return `Odrzucone (${base}):`;
  });
</script>

<!-- The result sits beside the button and scrolls in its own box: a panel that
     grew with the text would rescale the screenshot under the author's pointer. -->
<section class="flex h-full min-w-0 flex-col" aria-label="Odczytany tekst">
  <!-- A pane head as in the inspector: its name, and the action on the right. -->
  <div class="flex min-h-8 items-center justify-between gap-2 px-3 pt-1">
    <h2 class="text-xs font-semibold">Odczyt</h2>
    <Button size="xs" variant="outline" onclick={onReadOcr} disabled={loading || !canRead}>
      {#if loading}
        <Loader2 class="animate-spin" /> Czytam…
      {:else}
        <ScanText /> Odczytaj tekst
      {/if}
    </Button>
  </div>
  <div class="flex min-h-0 min-w-0 flex-1 flex-col gap-1 overflow-y-auto px-3 pb-1.5">
    {#if loading}
      <p class="text-foreground-muted text-xs" role="status">Rozpoznaję tekst w ramce…</p>
    {:else if !result && !error}
      <p class="text-foreground-subtle text-xs">{emptyMessage}</p>
    {/if}

    {#if error}
      <p class="text-destructive flex items-start gap-2 text-sm" role="alert">
        <AlertTriangle class="mt-0.5 size-4 shrink-0" aria-hidden="true" />
        {error}
      </p>
    {:else if result && !loading}
      {#if result.signal_blocked}
        <p class="flex items-start gap-2 text-sm">
          <ShieldOff class="text-warning mt-0.5 size-4 shrink-0" aria-hidden="true" />
          <span>
            {#if maskReason}
              Maska kolorów pominęła ten zrzut: {maskReason}.
            {:else}
              Maska kolorów pominęła ten zrzut (pasuje {result.signal_pixel_count} px). Zwiększ podobieństwo
              koloru lub zmniejsz minimum.
            {/if}
          </span>
        </p>
      {:else if result.ocr_error}
        <p class="text-destructive flex items-start gap-2 text-sm" role="alert">
          <AlertTriangle class="mt-0.5 size-4 shrink-0" aria-hidden="true" />
          {result.ocr_error}
        </p>
      {/if}

      {#if result.recognized.length > 0}
        <!-- One row per line, numbered as on the screenshot. The text wraps: the
             author compares every word with the screenshot, so none may be cut. -->
        <ol class="divide-border grid divide-y" aria-label="Odczytane linie">
          {#each result.recognized as line, i (i)}
            <li class="flex items-start gap-2 py-1.5">
              <span
                class="bg-success mt-0.5 grid size-4 shrink-0 place-items-center rounded-sm text-[0.625rem] font-semibold text-black tabular-nums"
                aria-hidden="true">{i + 1}</span
              >
              <div class="min-w-0 flex-1">
                <p class="text-[0.8125rem] leading-5 font-medium wrap-anywhere">{line.text}</p>
                <div class="flex flex-wrap items-center justify-between gap-x-2 gap-y-1">
                  <span class="text-foreground-muted text-xs tabular-nums">
                    {line.confidence == null
                      ? "Pewność niedostępna"
                      : `Pewność ${percent(line.confidence)}`}
                  </span>
                  {#if line.appearance && onLearnLine}
                    {@const measured = line.appearance}
                    <Button
                      variant="outline"
                      size="xs"
                      class="shrink-0"
                      data-tooltip="Zapamiętaj kolor i rozmiar liter tej linii"
                      onclick={() => onLearnLine(measured)}
                    >
                      <Check /> To jest napis
                    </Button>
                  {/if}
                </div>
              </div>
            </li>
          {/each}
        </ol>
        {#if multiLine}
          <p class="text-foreground-muted text-xs">
            Podgląd łączy widoczne linie. Osobne kwestie są dopasowywane dopiero podczas sesji.
          </p>
        {/if}
      {:else if !result.ocr_error && !result.signal_blocked}
        <p class="text-foreground-muted text-sm">
          {#if rejectedLabel}
            <span class="text-warning">{rejectedLabel}</span>
          {/if}
          {result.rejected_text ?? "Nie znaleziono tekstu w ramce."}
        </p>
      {/if}
      {#if appearanceRejected.length > 0 && !onLearnLine}
        <p class="text-foreground-muted text-sm">
          Pominięte przez filtr wyglądu: {countLabel(
            appearanceRejected.length,
            "linia",
            "linie",
            "linii",
          )}
        </p>
      {:else if appearanceRejected.length > 0}
        <div class="grid gap-1" data-testid="appearance-rejected">
          <p class="text-foreground-muted text-sm">Pominięte przez filtr wyglądu:</p>
          <ul class="grid gap-1">
            {#each appearanceRejected as rejected, i (i)}
              {@const measured = rejected.line.appearance}
              <li class="flex flex-wrap items-center gap-x-3 gap-y-1 text-sm">
                <span class="text-foreground-muted line-through"
                  >{rejected.line.text.trim() || "nieczytelny tekst"}</span
                >
                <span class="text-warning text-xs">Nie pasuje: {MISS_LABELS[rejected.miss]}</span>
                {#if measured}
                  <span class="text-foreground-muted text-xs tabular-nums">
                    litery {rgb(measured.ink_color)} · tło {rgb(measured.background)}
                  </span>
                  {#if onLearnLine}
                    <Button
                      variant="ghost"
                      size="sm"
                      class="ml-auto"
                      data-tooltip="Dopuść linie, które wyglądają tak jak ta"
                      onclick={() => onLearnLine(measured)}
                    >
                      <Check /> To też jest napis
                    </Button>
                  {/if}
                {/if}
              </li>
            {/each}
          </ul>
        </div>
      {/if}
    {/if}
    {#if actions}<div class="empty:hidden">{@render actions()}</div>{/if}
  </div>
</section>
