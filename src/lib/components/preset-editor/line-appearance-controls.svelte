<script lang="ts">
  import { Pipette, Plus, Trash2, X } from "@lucide/svelte";
  import { Button } from "#lib/components/ui/button/index.ts";
  import { Input } from "#lib/components/ui/input/index.ts";
  import { Label } from "#lib/components/ui/label/index.ts";
  import { Switch } from "#lib/components/ui/switch/index.ts";
  import SignalColorPicker from "./signal-color-picker.svelte";
  import SignalModelControl from "./signal-model-control.svelte";
  import AdvancedSettings from "./advanced-settings.svelte";
  import SectionIntro from "./section-intro.svelte";
  import { APPEARANCE_HELP } from "./section-help";
  import { formatRgb, rgbCss } from "./signal-color";
  import HelpHint from "./help-hint.svelte";
  import RecentSampleNote from "./recent-sample-note.svelte";
  import { withLegacyTolerance } from "./signal-fit";
  import type { Rgb } from "./signal-color";
  import type {
    LineAppearance,
    LineHeightRange,
    RoiPreset,
    SubtitleSignal,
  } from "#lib/bindings.ts";
  import {
    DEFAULT_INK_MIN_RATIO,
    MAX_APPEARANCE_COLORS,
    type AppearanceColorList,
  } from "./line-appearance";
  import type { RecentSample } from "./preset-editor-state.svelte";
  import PxRangeField from "./px-range-field.svelte";
  import {
    heightMaxPxFromShare,
    heightMaxShareFromPx,
    heightMinPxFromShare,
    heightMinShareFromPx,
    type RoiPixelSize,
  } from "./pixel-share";

  type Props = {
    roi: RoiPreset;
    /** The ROI's crop on the active screenshot; line heights are typed in its pixels. */
    roiSize?: RoiPixelSize | null;
    /** Index of the colour being sampled, per list; null when none is. */
    samplingInkIdx: number | null;
    samplingBackgroundIdx: number | null;
    recentSample?: RecentSample | null;
    canSample: boolean;
    onMatchPreview?: (preview: SubtitleSignal | null) => void;
    onToggle: () => void;
    onToggleCondition: (condition: keyof LineAppearance, on: boolean) => void;
    onUpdate: (updater: (appearance: LineAppearance) => LineAppearance) => void;
    onAddColor: (list: AppearanceColorList) => void;
    onRemoveColor: (list: AppearanceColorList, idx: number) => void;
    onStartSampling: (list: AppearanceColorList, idx: number) => void;
    onCancelSampling: () => void;
  };

  let {
    roi,
    roiSize = null,
    samplingInkIdx,
    samplingBackgroundIdx,
    recentSample = null,
    canSample,
    onMatchPreview,
    onToggle,
    onToggleCondition,
    onUpdate,
    onAddColor,
    onRemoveColor,
    onStartSampling,
    onCancelSampling,
  }: Props = $props();

  const appearance = $derived(roi.line_appearance ?? null);
  const rotates = $derived((roi.preprocessing ?? []).some((step) => step.kind === "rotate"));

  const GROUPS: {
    list: AppearanceColorList;
    title: string;
    hint: string;
    itemLabel: string;
    addLabel: string;
  }[] = [
    {
      list: "ink",
      title: "Kolor liter",
      hint: "Linia zostaje, gdy wystarczająca część jej liter ma jeden z tych kolorów. Działa też bez ramki pod napisami: przy napisach z obrysem dodaj kolor wypełnienia i kolor obrysu.",
      itemLabel: "Kolor liter",
      addLabel: "Dodaj kolor liter",
    },
    {
      list: "background",
      title: "Kolor tła",
      hint: "Tylko dla napisów na stałej ramce lub pasku. Linia zostaje, gdy tło wokół niej ma jeden z tych kolorów.",
      itemLabel: "Kolor tła",
      addLabel: "Dodaj kolor tła",
    },
  ];

  function samplingIdx(list: AppearanceColorList): number | null {
    return list === "ink" ? samplingInkIdx : samplingBackgroundIdx;
  }

  function updateColor(
    list: AppearanceColorList,
    idx: number,
    update: (signal: SubtitleSignal) => SubtitleSignal,
  ) {
    onUpdate((a) => {
      const rule = a[list];
      if (!rule) return a;
      return {
        ...a,
        [list]: { ...rule, colors: (rule.colors ?? []).map((s, i) => (i === idx ? update(s) : s)) },
      };
    });
  }

  function setColor(list: AppearanceColorList, idx: number, rgb: Rgb) {
    updateColor(list, idx, (s) => withLegacyTolerance({ ...s, color: [...rgb] }));
  }

  function toggleSampling(list: AppearanceColorList, idx: number) {
    if (samplingIdx(list) === idx) onCancelSampling();
    else onStartSampling(list, idx);
  }

  function parsePercent(raw: string): number {
    const percent = Number(raw.replace(",", "."));
    return Number.isFinite(percent) ? percent / 100 : Number.NaN;
  }

  function percent(ratio: number | null | undefined, fallback: number): number {
    return Math.round((ratio ?? fallback) * 1000) / 10;
  }

  function setInkRatio(raw: string) {
    onUpdate((a) => (a.ink ? { ...a, ink: { ...a.ink, min_ratio: parsePercent(raw) } } : a));
  }

  /** The height range in the unit it is typed in: pixels, else percent. */
  function heightRange(height: LineHeightRange) {
    const min = height.min_ratio ?? 0;
    const max = height.max_ratio ?? 1;
    if (roiHeight !== null) {
      return {
        unit: "px" as const,
        max: roiHeight,
        from: heightMinPxFromShare(min, roiHeight),
        to: heightMaxPxFromShare(max, roiHeight),
      };
    }
    return { unit: "%" as const, max: 100, step: 0.5, from: min * 100, to: max * 100 };
  }

  /** The same range as a share of the area height, which is what is saved. */
  function heightHint(height: LineHeightRange): string | null {
    if (roiHeight === null) return null;
    const pct = (v: number) => (v * 100).toLocaleString("pl-PL", { maximumFractionDigits: 1 });
    return `≈ ${pct(height.min_ratio ?? 0)}–${pct(height.max_ratio ?? 1)}% wysokości obszaru`;
  }

  function setHeightRange(from: number | null, to: number | null) {
    const min = roiHeight !== null ? heightMinShareFromPx(from ?? 0, roiHeight) : (from ?? 0) / 100;
    const max =
      roiHeight !== null ? heightMaxShareFromPx(to ?? roiHeight, roiHeight) : (to ?? 100) / 100;
    onUpdate((a) => (a.height ? { ...a, height: { min_ratio: min, max_ratio: max } } : a));
  }

  const roiHeight = $derived(roiSize?.height ?? null);

  const inkRatioError = $derived.by(() => {
    const ratio = appearance?.ink?.min_ratio ?? DEFAULT_INK_MIN_RATIO;
    return Number.isFinite(ratio) && ratio > 0 && ratio <= 1
      ? null
      : "Podaj wartość większą od 0 i najwyżej 100%.";
  });

  const heightError = $derived.by(() => {
    const height = appearance?.height;
    if (!height) return null;
    const min = height.min_ratio ?? Number.NaN;
    const max = height.max_ratio ?? Number.NaN;
    const valid = (v: number) => Number.isFinite(v) && v >= 0 && v <= 1;
    if (roiHeight !== null) {
      if (!valid(min) || !valid(max)) return `Podaj wartości od 0 do ${roiHeight} px.`;
      const minPx = heightMinPxFromShare(min, roiHeight);
      const maxPx = heightMaxPxFromShare(max, roiHeight);
      if (minPx > maxPx) {
        return `„Od” (${minPx} px) nie może być większe od „do” (${maxPx} px).`;
      }
      return null;
    }
    if (!valid(min) || !valid(max)) return "Podaj wartości od 0 do 100%.";
    if (min > max) return "„Od” nie może być większe od „do”.";
    return null;
  });
</script>

<section class="grid min-w-0 gap-4">
  <SectionIntro help={APPEARANCE_HELP} checked={appearance !== null} {onToggle} />

  {#if appearance}
    {#if rotates}
      <p class="text-destructive text-xs" role="alert">
        Filtr wyglądu nie działa z obrotem obrazu. Usuń obrót w sekcji „Obraz” albo wyłącz ten
        filtr.
      </p>
    {/if}

    {#if (appearance.ink?.colors ?? []).length > 0}
      <div class="grid gap-1.5">
        <h4 class="text-sm font-semibold">Zapamiętane kolory liter</h4>
        <ul class="flex flex-wrap gap-x-4 gap-y-1.5" aria-label="Zapamiętane kolory liter">
          {#each appearance.ink?.colors ?? [] as color, i (i)}
            <li class="flex items-center gap-2 text-sm tabular-nums">
              <span
                class="border-border-strong size-5 rounded border"
                style="background-color: {rgbCss(color.color)}"
              ></span>
              {formatRgb(color.color)}
            </li>
          {/each}
        </ul>
        <p class="text-foreground-muted text-xs">
          Nowe dodasz pod zrzutem: odczytaj tekst i kliknij „To&nbsp;jest&nbsp;napis”.
        </p>
      </div>
    {/if}

    <AdvancedSettings
      section="appearance"
      inUse={[
        ...(appearance.background ? ["kolor tła"] : []),
        ...(appearance.height ? ["wysokość liter"] : []),
      ]}
      onClose={onCancelSampling}
    >
      {#each GROUPS as group (group.list)}
        {@const rule = appearance[group.list] ?? null}
        <div class="flex flex-col gap-1.5">
          <div class="flex items-center justify-between gap-2">
            <div class="flex items-center gap-1.5">
              <h4 class="text-sm font-medium">{group.title}</h4>
              <HelpHint topic={group.title} text={group.hint} />
            </div>
            <Switch
              aria-label={`Warunek: ${group.title}`}
              checked={rule !== null}
              onCheckedChange={(on) => onToggleCondition(group.list, on)}
            />
          </div>
          {#if rule}
            {@const colors = rule.colors ?? []}
            <ul class="flex flex-col gap-1.5">
              {#each colors as sig, cIdx (cIdx)}
                {@const sampling = samplingIdx(group.list) === cIdx}
                {@const name = `${group.itemLabel} ${cIdx + 1}`}
                {@const justSampled =
                  recentSample?.list === `appearance_${group.list}` &&
                  recentSample.signalIdx === cIdx
                    ? recentSample
                    : null}
                <li
                  class="flex flex-col gap-2 border-b px-1 py-2 {sampling || justSampled
                    ? 'border-accent bg-accent-soft/40'
                    : 'border-border'}"
                >
                  <div class="flex flex-wrap items-center gap-1.5">
                    <SignalColorPicker
                      value={sig.color}
                      signalNumber={cIdx + 1}
                      colorLabel={name}
                      onChange={(rgb) => setColor(group.list, cIdx, rgb)}
                    />
                    <button
                      type="button"
                      class="focus-visible:ring-ring/60 inline-flex h-7 w-7 shrink-0 items-center justify-center rounded-md border border-transparent outline-none transition-colors focus-visible:ring-2 disabled:pointer-events-none disabled:opacity-40 {sampling
                        ? 'bg-surface text-foreground'
                        : 'text-foreground-muted hover:bg-accent-soft hover:text-accent'}"
                      aria-label={sampling
                        ? `Anuluj pobieranie: ${name}`
                        : `Pobierz ze zrzutu: ${name}`}
                      aria-pressed={sampling}
                      title={canSample
                        ? "Pobierz kolor ze zrzutu"
                        : "Wczytaj zrzut, aby pobrać z niego kolor"}
                      disabled={!canSample}
                      onclick={() => toggleSampling(group.list, cIdx)}
                    >
                      {#if sampling}
                        <X class="h-3.5 w-3.5" />
                      {:else}
                        <Pipette class="h-3.5 w-3.5" />
                      {/if}
                    </button>
                    <button
                      type="button"
                      class="text-foreground-muted hover:text-destructive focus-visible:ring-ring/60 ml-auto inline-flex h-6 w-6 shrink-0 items-center justify-center rounded-md outline-none transition-colors focus-visible:ring-2"
                      aria-label="Usuń: {name}"
                      onclick={() => onRemoveColor(group.list, cIdx)}
                    >
                      <Trash2 class="h-3.5 w-3.5" />
                    </button>
                  </div>
                  <details class="group">
                    <summary
                      class="text-foreground-muted hover:bg-surface cursor-pointer rounded px-1.5 py-1 text-xs"
                    >
                      Dopasowanie koloru ({name})
                    </summary>
                    <div class="border-border mt-1 border-t px-1 pt-2">
                      <SignalModelControl
                        signal={sig}
                        name="({name})"
                        toleranceLabel="Tolerancja: {name}"
                        number={cIdx + 1}
                        models={["cube", "rgb", "hsv"]}
                        onChange={(next) => updateColor(group.list, cIdx, () => next)}
                        onPreview={onMatchPreview}
                      />
                    </div>
                  </details>
                  {#if justSampled}
                    <RecentSampleNote sample={justSampled} />
                  {/if}
                </li>
              {/each}
            </ul>
            <Button
              variant="outline"
              size="sm"
              class="self-start"
              disabled={colors.length >= MAX_APPEARANCE_COLORS}
              onclick={() => onAddColor(group.list)}
            >
              <Plus />
              {group.addLabel}
            </Button>
            {#if group.list === "ink" && appearance.ink}
              <div class="grid gap-1">
                <div class="flex items-center gap-1.5">
                  <Label class="text-xs" for="appearance-ink-ratio"
                    >Minimalny udział koloru w linii (%)</Label
                  >
                  <HelpHint
                    topic="Minimalny udział koloru liter"
                    text="Jaka część liter (razem z obrysem i wygładzeniem krawędzi) musi mieć jeden z kolorów. „To jest napis” ustawia go z zapasem."
                  />
                </div>
                <Input
                  id="appearance-ink-ratio"
                  type="number"
                  class="w-24"
                  min={1}
                  max={100}
                  step={1}
                  value={percent(appearance.ink.min_ratio, DEFAULT_INK_MIN_RATIO)}
                  aria-invalid={inkRatioError !== null}
                  oninput={(e) => setInkRatio((e.target as HTMLInputElement).value)}
                />
                {#if inkRatioError}
                  <p class="text-destructive text-xs">{inkRatioError}</p>
                {/if}
              </div>
            {/if}
          {/if}
        </div>
      {/each}

      <div class="flex flex-col gap-1.5">
        <div class="flex items-center justify-between gap-2">
          <div class="flex items-center gap-1.5">
            <h4 class="text-sm font-medium">Wysokość liter</h4>
            <HelpHint
              topic="Wysokość liter"
              text="Wysokość liter w pikselach na wybranym zrzucie, mierzona na samych literach (bez ogonków, akcentów i marginesu ramki). Pomija znacznie większy lub mniejszy tekst, np. szyld albo drobny napis w tle. Obie granice się liczą: linia o wysokości dokładnie „od” lub „do” zostaje."
            />
          </div>
          <Switch
            aria-label="Warunek: Wysokość liter"
            checked={appearance.height != null}
            onCheckedChange={(on) => onToggleCondition("height", on)}
          />
        </div>
        {#if appearance.height}
          {@const range = heightRange(appearance.height)}
          <PxRangeField
            id="appearance-height"
            fromAria="Wysokość liter od{roiHeight === null ? ' (% wysokości obszaru)' : ' (px)'}"
            toAria="Wysokość liter do{roiHeight === null ? ' (% wysokości obszaru)' : ' (px)'}"
            {...range}
            hint={heightHint(appearance.height)}
            storedError={heightError}
            onCommit={setHeightRange}
          />
        {/if}
      </div>

      {#if !canSample}
        <p class="text-foreground-muted text-xs leading-snug">
          Wczytaj zrzut, aby pobrać z niego kolor.
        </p>
      {/if}
    </AdvancedSettings>
  {/if}
</section>
