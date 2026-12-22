<script lang="ts">
  import { Switch } from "#lib/components/ui/switch/index.ts";
  import AdvancedSettings from "./advanced-settings.svelte";
  import ColorExactSettings from "./color-exact-settings.svelte";
  import ColorList, { type ColorFigure } from "./color-list.svelte";
  import MaskRuleControl from "./mask-rule-control.svelte";
  import SectionIntro from "./section-intro.svelte";
  import SignalMaskStatus from "./signal-mask-status.svelte";
  import { hasVariants } from "./mask-variants";
  import { MASK_HELP } from "./section-help";
  import { formatRgb } from "./signal-color";
  import { formatPixelCoverage } from "./signal-detection-model";
  import { countWithShare } from "./signal-verdict";
  import type { RecentSample } from "./preset-editor-state.svelte";
  import type { RoiPixelSize } from "./pixel-share";
  import type {
    RoiPreset,
    SignalDiagnostics,
    SubtitleDetectionConfig,
    SubtitleSignal,
  } from "#lib/bindings.ts";

  type MaskList = "signal" | "signal_exclude";

  type Props = {
    roi: RoiPreset;
    signalPixelCounts: number[] | null;
    /** The backend's full mask account for the active frame. */
    diagnostics: SignalDiagnostics | null;
    /** The ROI's pixels on the reference frame (`null` without one). */
    roiArea: number | null;
    /** The ROI's crop on the active screenshot, for pixel thresholds. */
    roiSize: RoiPixelSize | null;
    /** Index being sampled per list; the list length while adding a colour. */
    samplingSignalIdx: number | null;
    samplingExcludeIdx: number | null;
    /** The colour a sample was just written to, for a short confirmation. */
    recentSample: RecentSample | null;
    canSample: boolean;
    /** Whether the full mask is painted over the screenshot. */
    showMask: boolean;
    onShowMask: (show: boolean) => void;
    /** Live highlight of what a colour would match on the frame. */
    onMatchPreview: (preview: SubtitleSignal | null) => void;
    onToggleSignalDetection: () => void;
    onSignalConfigChange: (
      updater: (cfg: SubtitleDetectionConfig) => SubtitleDetectionConfig,
    ) => void;
    onSetFloorFromFrame: (variant?: number) => void;
    onAddSignal: () => void;
    onRemoveSignal: (idx: number) => void;
    onAddExclude: () => void;
    onRemoveExclude: (idx: number) => void;
    onStartSampling: (idx: number, list: MaskList) => void;
    onAppendColor: (list: MaskList) => void;
    onCancelSampling: () => void;
  };

  let {
    roi,
    signalPixelCounts,
    diagnostics,
    roiArea,
    roiSize,
    samplingSignalIdx,
    samplingExcludeIdx,
    recentSample,
    canSample,
    showMask,
    onShowMask,
    onMatchPreview,
    onToggleSignalDetection,
    onSignalConfigChange,
    onSetFloorFromFrame,
    onAddSignal,
    onRemoveSignal,
    onAddExclude,
    onRemoveExclude,
    onStartSampling,
    onAppendColor,
    onCancelSampling,
  }: Props = $props();

  const cfg = $derived(roi.signal_detection);
  const signals = $derived(cfg?.signals ?? []);
  const excluded = $derived(cfg?.exclude ?? []);
  const counts = $derived(signalPixelCounts ?? []);

  // One colour is open for editing per list. The picked index can outlive its
  // colour (deleted, another region), so it is clamped where it is read.
  let pickedSignal = $state(0);
  let pickedExclude = $state(0);
  const signalIdx = $derived(Math.min(pickedSignal, signals.length - 1));
  const excludeIdx = $derived(Math.min(pickedExclude, excluded.length - 1));

  // A sampled colour is the one the author wants to adjust next.
  $effect(() => {
    if (recentSample?.list === "signal") pickedSignal = recentSample.signalIdx;
    if (recentSample?.list === "signal_exclude") pickedExclude = recentSample.signalIdx;
  });

  function setColor(list: MaskList, idx: number, next: SubtitleSignal) {
    const key = list === "signal" ? "signals" : "exclude";
    onSignalConfigChange((c) => ({
      ...c,
      [key]: (c[key] ?? []).map((s, i) => (i === idx ? next : s)),
    }));
  }

  function figure(idx: number): ColorFigure | null {
    const count = counts[idx];
    if (count === undefined || !diagnostics || !cfg) return null;
    const ceiling = diagnostics.ceilings[idx] ?? null;
    let problem: string | null = null;
    // A colour's own maximum always counts. Only a mask that needs every
    // colour judges a single one by the minimum; variants have their own.
    const needsEach = cfg.combinator === "all" && !hasVariants(cfg);
    if (ceiling !== null && count > ceiling) problem = "za dużo";
    else if (needsEach && count < diagnostics.floor) problem = "za mało";
    return {
      text: formatPixelCoverage(count, diagnostics.total),
      title: problem ? `${count} px — ${problem}` : `${count} px`,
      problem,
    };
  }

  function closeExcluded() {
    if (samplingExcludeIdx !== null) onCancelSampling();
  }
</script>

<section class="grid min-w-0 gap-5">
  <SectionIntro help={MASK_HELP} checked={cfg != null} onToggle={onToggleSignalDetection} />

  {#if cfg}
    {#if signals.length > 0}
      <div class="grid gap-2.5">
        {#if diagnostics}
          <SignalMaskStatus {cfg} {diagnostics} perSignal={counts} />
        {/if}
        <div class="flex items-center justify-between gap-2 text-sm">
          Pokaż maskę na zrzucie
          <Switch
            checked={showMask}
            onCheckedChange={(v) => onShowMask(v)}
            aria-label="Pokaż maskę na zrzucie"
          />
        </div>
      </div>
    {/if}

    <div class="grid min-w-0 gap-2">
      <h4 class="text-sm font-semibold">Szukane kolory</h4>
      <p class="text-foreground-muted text-sm text-pretty">
        Kolor liter, a jeśli napisy mają własne tło, także kolor tego tła.
      </p>
      <ColorList
        colors={signals}
        label="Szukane kolory"
        itemName={(i) => `Kolor ${i + 1}`}
        itemGenitive={(i) => `koloru ${i + 1}`}
        selected={signalIdx}
        {figure}
        sampleLabel="Pobierz kolor ze zrzutu"
        manualLabel="Dodaj ręcznie szukany kolor"
        primary
        samplingIdx={samplingSignalIdx}
        recentSample={recentSample?.list === "signal" ? recentSample : null}
        {canSample}
        onSelect={(i) => (pickedSignal = i)}
        onChange={(i, next) => setColor("signal", i, next)}
        onRemove={(i) => {
          if (i < signalIdx) pickedSignal = signalIdx - 1;
          onRemoveSignal(i);
        }}
        onAppend={() => onAppendColor("signal")}
        onResample={(i) => onStartSampling(i, "signal")}
        onAddManually={() => {
          pickedSignal = signals.length;
          onAddSignal();
        }}
        {onCancelSampling}
        {onMatchPreview}
      >
        {#snippet options(i: number)}
          <ColorExactSettings
            color={signals[i]}
            number={i + 1}
            nameGenitive="koloru {i + 1}"
            showOutline
            showMaximum={!hasVariants(cfg) || signals[i].max_ratio != null}
            areaPx={roiSize?.area ?? null}
            onChange={(next) => setColor("signal", i, next)}
            {onMatchPreview}
          />
        {/snippet}
      </ColorList>
    </div>

    {#if signals.length > 0}
      <MaskRuleControl
        {cfg}
        {roiArea}
        {roiSize}
        {diagnostics}
        perSignal={counts}
        onChange={onSignalConfigChange}
        onSetFromFrame={onSetFloorFromFrame}
      />
    {/if}

    <AdvancedSettings
      section="mask-exclude"
      label="Kolory wykluczone"
      inUse={excluded.map((color) => formatRgb(color.color))}
      onClose={closeExcluded}
    >
      <div class="grid min-w-0 gap-3">
        <p class="text-foreground-muted text-sm text-pretty">
          Nie licz kolorów sceny podobnych do szukanych, na przykład jasnego nieba.
          {#if diagnostics && excluded.length > 0}
            Na zrzucie pominięto {countWithShare(diagnostics.excluded, diagnostics.total)}.
          {/if}
        </p>
        <ColorList
          colors={excluded}
          label="Kolory wykluczone"
          itemName={(i) => `Kolor wykluczony ${i + 1}`}
          itemGenitive={(i) => `koloru wykluczonego ${i + 1}`}
          selected={excludeIdx}
          sampleLabel="Pobierz kolor do wykluczenia"
          manualLabel="Dodaj ręcznie kolor wykluczony"
          samplingIdx={samplingExcludeIdx}
          recentSample={recentSample?.list === "signal_exclude" ? recentSample : null}
          {canSample}
          onSelect={(i) => (pickedExclude = i)}
          onChange={(i, next) => setColor("signal_exclude", i, next)}
          onRemove={(i) => {
            if (i < excludeIdx) pickedExclude = excludeIdx - 1;
            onRemoveExclude(i);
          }}
          onAppend={() => onAppendColor("signal_exclude")}
          onResample={(i) => onStartSampling(i, "signal_exclude")}
          onAddManually={() => {
            pickedExclude = excluded.length;
            onAddExclude();
          }}
          {onCancelSampling}
          {onMatchPreview}
        >
          {#snippet options(i: number)}
            <ColorExactSettings
              color={excluded[i]}
              number={i + 1}
              nameGenitive="koloru wykluczonego {i + 1}"
              onChange={(next) => setColor("signal_exclude", i, next)}
              {onMatchPreview}
            />
          {/snippet}
        </ColorList>
      </div>
    </AdvancedSettings>
  {/if}
</section>
