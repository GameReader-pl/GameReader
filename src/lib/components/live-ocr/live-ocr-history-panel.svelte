<script lang="ts">
  import Copy from "@lucide/svelte/icons/copy";
  import Check from "@lucide/svelte/icons/check";
  import Trash2 from "@lucide/svelte/icons/trash-2";
  import { Button } from "#lib/components/ui/button/index.ts";
  import { Switch } from "#lib/components/ui/switch/index.ts";
  import type { SubtitleDetectionConfig } from "#lib/bindings.ts";
  import { copyWithFeedback } from "#lib/utils/clipboard.ts";
  import { explainFrame, fixed, TONE_CLASS } from "./live-ocr-diagnostics";
  import { HISTORY_LIMIT, type HistoryEntry, type OcrHistory } from "./live-ocr-history.svelte";
  import LiveOcrLineVerdicts from "./live-ocr-line-verdicts.svelte";

  interface Props {
    history: OcrHistory;
    /** The selected ROI's signal mask, for the mask's wording. */
    signalConfig: SubtitleDetectionConfig | null;
  }

  let { history, signalConfig }: Props = $props();

  type Filter = "all" | "emitted" | "discarded";
  let filter = $state<Filter>("all");
  let showEmpty = $state(false);
  let copied = $state(false);
  let copyError = $state<string | null>(null);

  const filters: { value: Filter; label: string }[] = [
    { value: "all", label: "Wszystko" },
    { value: "emitted", label: "Wyemitowane" },
    { value: "discarded", label: "Odrzucone" },
  ];

  const visible = $derived(
    history.entries.filter((e) => {
      if (e.kind === "empty") return showEmpty && filter !== "emitted";
      return filter === "all" || e.kind === filter;
    }),
  );

  const time = (iso: string) =>
    new Date(iso).toLocaleTimeString("pl-PL", { hour12: false, fractionalSecondDigits: 1 });

  function summary(entry: HistoryEntry): string {
    if (entry.emitted.length > 0) return entry.emitted.join(" / ");
    const read = entry.diagnostics.lines.map((l) => l.text.trim()).filter(Boolean);
    return read.length > 0 ? read.join(" / ") : "(bez tekstu)";
  }

  async function copyJson() {
    copyError = null;
    const outcome = await copyWithFeedback(history.toJson(), (v) => (copied = v));
    if (!outcome.ok) copyError = "Nie udało się skopiować do schowka.";
  }
</script>

<section class="grid content-start gap-3" aria-labelledby="lo-history-title">
  <header class="flex flex-wrap items-center justify-between gap-3">
    <div class="grid gap-0.5">
      <h2 id="lo-history-title" class="text-sm font-semibold">Historia decyzji</h2>
      <p class="text-foreground-muted text-xs">
        Ostatnie {HISTORY_LIMIT} wyemitowanych i odrzuconych odczytów z tej sesji aplikacji. Kolejne
        identyczne klatki są łączone.
      </p>
    </div>
    <div class="flex items-center gap-1">
      <Button
        variant="outline"
        size="sm"
        onclick={() => void copyJson()}
        disabled={history.entries.length === 0}
      >
        {#if copied}<Check aria-hidden="true" />{:else}<Copy aria-hidden="true" />{/if}
        {copied ? "Skopiowano" : "Kopiuj JSON"}
      </Button>
      <Button
        variant="ghost"
        size="sm"
        onclick={() => history.clear()}
        disabled={history.entries.length === 0}
      >
        <Trash2 aria-hidden="true" />
        Wyczyść
      </Button>
    </div>
  </header>
  {#if copyError}
    <p class="text-destructive text-xs" role="alert">{copyError}</p>
  {/if}

  <div class="flex flex-wrap items-center gap-3">
    <div
      class="border-border bg-background inline-grid grid-cols-3 gap-0.5 rounded-md border p-0.5"
      role="group"
      aria-label="Filtr historii"
    >
      {#each filters as f (f.value)}
        <button
          type="button"
          aria-pressed={filter === f.value}
          class="focus-visible:ring-ring h-7 rounded-sm px-2.5 text-xs font-medium outline-none transition-colors duration-(--duration-fast) focus-visible:ring-2 {filter ===
          f.value
            ? 'bg-surface text-foreground'
            : 'text-foreground-muted hover:text-foreground'}"
          onclick={() => (filter = f.value)}
        >
          {f.label}
        </button>
      {/each}
    </div>
    <label class="text-foreground-muted flex items-center gap-2 text-xs">
      <Switch bind:checked={showEmpty} size="sm" aria-label="Klatki bez tekstu" />
      Klatki bez tekstu
    </label>
    <span class="text-foreground-muted ml-auto text-xs tabular-nums">
      {visible.length} / {history.entries.length}
    </span>
  </div>

  <div class="border-border bg-card rounded-md border">
    {#if visible.length === 0}
      <p class="text-foreground-muted px-4 py-3 text-sm">
        {history.entries.length === 0
          ? "Uruchom podgląd — tu pojawi się każda decyzja z tekstem."
          : "Żaden wpis nie pasuje do filtra."}
      </p>
    {:else}
      <ol class="divide-border divide-y" data-testid="history-list">
        {#each visible as entry (entry.id)}
          {@const why = explainFrame(entry.diagnostics.verdict, {
            signal: entry.signal,
            perSignal: entry.perSignal,
            signalConfig,
            replayed: entry.diagnostics.recognition_replayed,
          })}
          <li>
            <details class="group">
              <summary
                class="hover:bg-surface grid cursor-pointer grid-cols-[auto_minmax(0,1fr)_auto] items-baseline gap-3 px-4 py-2 text-sm"
              >
                <span class="text-foreground-muted font-mono text-xs tabular-nums"
                  >{time(entry.firstAt)}</span
                >
                <span class="min-w-0 truncate" title={summary(entry)}>{summary(entry)}</span>
                <span class="flex items-baseline gap-2 text-xs">
                  <span class="font-medium {TONE_CLASS[why.tone]}">{why.label}</span>
                  {#if entry.frames > 1}
                    <span class="text-foreground-muted tabular-nums">×{entry.frames}</span>
                  {/if}
                </span>
              </summary>
              <div class="border-border grid gap-3 border-t px-4 py-3">
                <dl class="grid grid-cols-[8rem_minmax(0,1fr)] gap-x-3 gap-y-1 text-xs">
                  <dt class="text-foreground-muted">Powód</dt>
                  <dd>{why.detail}</dd>
                  {#if why.fix}
                    <dt class="text-foreground-muted">Popraw</dt>
                    <dd><code class="font-mono">{why.fix}</code></dd>
                  {/if}
                  <dt class="text-foreground-muted">Preset / ROI</dt>
                  <dd class="break-words">{entry.presetName || "—"} · {entry.roiName || "—"}</dd>
                  <dt class="text-foreground-muted">Progi</dt>
                  <dd class="font-mono tabular-nums">
                    pewność {fixed(entry.settings.confidence_threshold, 2)} · min. długość {entry
                      .settings.min_text_length} · podobieństwo {fixed(
                      entry.settings.emission_similarity,
                      2,
                    )} · stabilne {entry.settings.stable_frames}
                  </dd>
                  <dt class="text-foreground-muted">Czas</dt>
                  <dd class="font-mono tabular-nums">
                    {time(entry.firstAt)}{#if entry.frames > 1}
                      – {time(entry.lastAt)} ({entry.frames} klatek){/if}
                  </dd>
                </dl>
                {#if entry.capturedPng}
                  <img
                    src="data:image/png;base64,{entry.capturedPng}"
                    alt="Przechwycony obszar ROI"
                    class="border-border max-h-40 w-auto max-w-full rounded-sm border object-contain"
                  />
                {/if}
                <div class="border-border rounded-md border">
                  <LiveOcrLineVerdicts lines={entry.diagnostics.lines} />
                </div>
              </div>
            </details>
          </li>
        {/each}
      </ol>
    {/if}
  </div>
</section>
