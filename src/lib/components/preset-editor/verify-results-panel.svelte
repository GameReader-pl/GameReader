<script lang="ts">
  import ArrowRight from "@lucide/svelte/icons/arrow-right";
  import CircleAlert from "@lucide/svelte/icons/circle-alert";
  import CircleCheck from "@lucide/svelte/icons/circle-check";
  import CircleHelp from "@lucide/svelte/icons/circle-help";
  import ImagePlus from "@lucide/svelte/icons/image-plus";
  import Loader2 from "@lucide/svelte/icons/loader-2";
  import ShieldCheck from "@lucide/svelte/icons/shield-check";
  import { Button } from "#lib/components/ui/button/index.ts";
  import FrameLabelControl from "./frame-label-control.svelte";
  import MaskTuningSummary from "./mask-tuning-summary.svelte";
  import type { SectionId } from "./editor-sections";
  import { frameOutcome } from "./frame-outcome";
  import { scoreLabels, suggestThresholds } from "./mask-tuning";
  import type { TuningSuggestion } from "./mask-tuning";
  import { rejectReason } from "./signal-verdict";
  import type { FrameLabel, VerifyResult } from "./preset-editor-state.svelte";
  import type { RoiPreset, SubtitleDetectionConfig, UiScale } from "#lib/bindings.ts";
  import { diagnoseScaling, type ScalingSample } from "./resolution-scaling";

  type Props = {
    results: VerifyResult[] | null;
    progress: { done: number; total: number } | null;
    verifying: boolean;
    /** The settings or screenshots changed after these results. */
    stale?: boolean;
    /** Why the test cannot run, or `null` when it can. */
    blocker?: string | null;
    /** Opens the file dialog for more screenshots. */
    onAddShots?: () => void;
    /** The active area's mask; minimum suggestions need one. */
    mask?: SubtitleDetectionConfig | null;
    labels?: Record<string, FrameLabel>;
    roiArea?: number | null;
    /** The tested area, for comparing results across resolutions. */
    roi?: RoiPreset | null;
    onRun: () => void;
    onSelectFrame: (frameId: string) => void;
    onLabel: (frameId: string, label: FrameLabel | null) => void;
    onApplySuggestion: (suggestion: TuningSuggestion) => void;
    /**
     * Opens the section that fixes a problem, with its screenshot active, and
     * brings `focus` (a `data-repair-target` in that section) into view.
     */
    onRepair: (frameId: string, section: SectionId, focus?: string) => void;
    /** Applies a scaling fix to the tested area. */
    onSetUiScale?: (uiScale: UiScale) => void;
  };

  let {
    results,
    progress,
    verifying,
    stale = false,
    blocker = null,
    onAddShots,
    mask = null,
    labels = {},
    roiArea = null,
    roi = null,
    onRun,
    onSelectFrame,
    onLabel,
    onApplySuggestion,
    onRepair,
    onSetUiScale,
  }: Props = $props();

  const rows = $derived(
    (results ?? []).map((result) => ({
      result,
      outcome: frameOutcome(result, labels[result.frameId], mask !== null),
    })),
  );
  const passed = $derived(rows.filter((r) => r.outcome.tone === "ok").length);
  const problems = $derived(rows.filter((r) => r.outcome.tone === "problem").length);
  const unanswered = $derived(rows.length - passed - problems);

  const samples = $derived<ScalingSample[]>(
    rows
      .filter(({ result }) => result.frameWidth && result.frameHeight)
      .map(({ result, outcome }) => ({
        frameId: result.frameId,
        width: result.frameWidth ?? 0,
        height: result.frameHeight ?? 0,
        hasSubtitle: labels[result.frameId] === "text",
        ok: outcome.tone === "ok",
        answered: outcome.tone !== "neutral",
        lineHeightRatios: result.lineHeightRatios ?? [],
      })),
  );
  const scaling = $derived(stale ? null : diagnoseScaling(samples, roi));

  const score = $derived(scoreLabels(results ?? [], labels));
  const suggestion = $derived(mask && results ? suggestThresholds(results, labels, mask) : null);

  // Without one, the test cannot notice text read from the background.
  const noEmptyShot = $derived(
    results !== null && !results.some((r) => labels[r.frameId] === "no_text"),
  );

  function blockedText(r: VerifyResult): string {
    const reason =
      r.signalDiagnostics && mask
        ? rejectReason(r.signalDiagnostics, r.signalPixelCounts, mask)
        : null;
    return reason ? `Maska: ${reason}` : `Maska pominęła zrzut (${r.signalPixelCount} px)`;
  }
</script>

<section class="grid min-w-0 gap-4" aria-label="Test zrzutów">
  <div class="grid gap-1.5">
    <Button
      variant={results && !stale ? "outline" : "default"}
      class="justify-self-start"
      disabled={verifying || blocker !== null}
      onclick={onRun}
    >
      {#if verifying}
        <Loader2 class="animate-spin" /> Testuję zrzuty…
      {:else}
        <ShieldCheck /> Testuj wszystkie zrzuty
      {/if}
    </Button>
    {#if verifying && progress}
      <p class="text-foreground-muted text-sm tabular-nums" role="status">
        Zrzut {progress.done} z {progress.total}
      </p>
    {:else if blocker}
      <p class="text-foreground-muted text-sm">{blocker}</p>
    {/if}
  </div>

  {#if results}
    {#if stale && !verifying}
      <p class="text-warning flex items-start gap-2 text-sm" role="status">
        <CircleAlert class="mt-0.5 size-4 shrink-0" aria-hidden="true" />
        Coś się zmieniło od ostatniego testu. Uruchom go ponownie.
      </p>
    {:else}
      <p
        class="flex flex-wrap gap-x-4 gap-y-1 text-sm tabular-nums"
        role="status"
        data-testid="verify-summary"
      >
        <span>Bez problemu: <strong class="font-semibold">{passed}</strong></span>
        <span class={problems > 0 ? "text-warning" : ""}>
          Problemy: <strong class="font-semibold">{problems}</strong>
        </span>
        {#if unanswered > 0}
          <span>Bez odpowiedzi: <strong class="font-semibold">{unanswered}</strong></span>
        {/if}
      </p>
    {/if}

    {#if noEmptyShot}
      <div class="grid justify-items-start gap-1.5">
        <p class="text-foreground-muted text-sm">
          Nie masz zrzutu bez napisu, więc test nie sprawdzi, czy aplikacja nie czyta tła.
        </p>
        {#if onAddShots}
          <Button variant="outline" size="sm" onclick={onAddShots}>
            <ImagePlus /> Dodaj zrzut bez napisu
          </Button>
        {/if}
      </div>
    {/if}

    {#if scaling}
      {#each scaling.problems as problem (problem.text)}
        <div class="grid justify-items-start gap-1.5" data-testid="scaling-problem">
          <p class="text-warning flex items-start gap-2 text-sm text-pretty">
            <CircleAlert class="mt-0.5 size-4 shrink-0" aria-hidden="true" />
            {problem.text}
          </p>
          <div class="flex flex-wrap gap-1.5">
            {#if problem.fix && onSetUiScale}
              {@const fix = problem.fix}
              <Button size="sm" onclick={() => onSetUiScale(fix.uiScale)}>{fix.label}</Button>
            {/if}
            <Button
              variant="outline"
              size="sm"
              onclick={() => onRepair(problem.frameId, problem.repair.section, problem.focus)}
            >
              {problem.repair.label}
              <ArrowRight />
            </Button>
          </div>
        </div>
      {/each}
      {#if scaling.hint}
        <p class="text-foreground-muted text-sm text-pretty" data-testid="scaling-hint">
          {scaling.hint}
        </p>
      {/if}
    {/if}

    <ul class="divide-border border-border divide-y border-y">
      {#each rows as { result: r, outcome } (r.frameId)}
        <li class="flex items-start gap-3 py-3">
          <div class="grid shrink-0 justify-items-center gap-0.5">
            <button
              type="button"
              class="hover:border-border-strong focus-visible:ring-ring overflow-hidden rounded-md border-2 border-transparent outline-none focus-visible:ring-2"
              aria-label="Pokaż zrzut {r.originLabel}"
              title={r.frameWidth && r.frameHeight
                ? `${r.originLabel} · ${r.frameWidth}×${r.frameHeight}`
                : r.originLabel}
              onclick={() => onSelectFrame(r.frameId)}
            >
              <img src={r.thumbBlobUrl} alt="" class="h-12 w-20 object-cover" draggable="false" />
            </button>
            {#if r.frameWidth && r.frameHeight}
              <span class="text-foreground-muted text-xs tabular-nums">
                {r.frameWidth}×{r.frameHeight}
              </span>
            {/if}
          </div>
          <div class="grid min-w-0 flex-1 gap-1">
            <p class="flex items-start gap-1.5 text-sm font-medium">
              {#if outcome.tone === "ok"}
                <CircleCheck class="text-success mt-0.5 size-4 shrink-0" aria-hidden="true" />
              {:else if outcome.tone === "problem"}
                <CircleAlert class="text-warning mt-0.5 size-4 shrink-0" aria-hidden="true" />
              {:else}
                <CircleHelp
                  class="text-foreground-muted mt-0.5 size-4 shrink-0"
                  aria-hidden="true"
                />
              {/if}
              <span class="min-w-0 wrap-break-word">{outcome.text}</span>
            </p>
            {#if r.recognizedText.length > 0}
              <p class="text-sm wrap-break-word">„{r.recognizedText.join(" ")}”</p>
            {:else if r.signalBlocked}
              <p class="text-foreground-muted text-xs">{blockedText(r)}</p>
            {/if}
            <div class="mt-0.5 flex flex-wrap items-center gap-1.5">
              <!-- Always here: a "problem" is often just a wrong answer. -->
              <FrameLabelControl
                frameName={r.originLabel}
                label={labels[r.frameId]}
                onLabel={(label) => onLabel(r.frameId, label)}
              />
              {#if outcome.repair}
                {@const repair = outcome.repair}
                <Button
                  variant="outline"
                  size="sm"
                  onclick={() => onRepair(r.frameId, repair.section)}
                >
                  {repair.label}
                  <ArrowRight />
                </Button>
              {/if}
            </div>
          </div>
        </li>
      {/each}
    </ul>

    {#if mask}
      <MaskTuningSummary {score} {suggestion} config={mask} {roiArea} onApply={onApplySuggestion} />
    {/if}
  {/if}
</section>
