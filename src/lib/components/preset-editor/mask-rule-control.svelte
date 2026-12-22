<script lang="ts">
  import { Button } from "#lib/components/ui/button/index.ts";
  import { Label } from "#lib/components/ui/label/index.ts";
  import MaskVariantsEditor from "./mask-variants-editor.svelte";
  import { floorFromFrame } from "./mask-tuning";
  import { hasVariants, seedVariants, withVariantLegacyFloor } from "./mask-variants";
  import PxShareField from "./px-share-field.svelte";
  import PxReferenceNote from "./px-reference-note.svelte";
  import { floorShareFromPx, type RoiPixelSize } from "./pixel-share";
  import type {
    SignalCombinator,
    SignalDiagnostics,
    SubtitleDetectionConfig,
  } from "#lib/bindings.ts";

  type Props = {
    cfg: SubtitleDetectionConfig;
    /** The ROI's pixels on the reference frame; turns a pixel minimum into %. */
    roiArea: number | null;
    /** The ROI's crop on the active screenshot; the minimum is typed in its pixels. */
    roiSize: RoiPixelSize | null;
    diagnostics: SignalDiagnostics | null;
    perSignal: readonly number[];
    onChange: (updater: (cfg: SubtitleDetectionConfig) => SubtitleDetectionConfig) => void;
    /** Measures the active screenshot; `variant` is set for one variant's minimums. */
    onSetFromFrame: (variant?: number) => void;
  };
  let { cfg, roiArea, roiSize, diagnostics, perSignal, onChange, onSetFromFrame }: Props = $props();

  const id = $props.id();

  // "variants" is editor-only: the mode is "variants is not empty".
  type Mode = SignalCombinator | "variants";
  const MODES: { value: Mode; label: string; text: string }[] = [
    {
      value: "any",
      label: "Dowolny kolor",
      text: "Wystarczy jeden z kolorów. Wybierz, gdy napisy bywają w różnych kolorach.",
    },
    {
      value: "all",
      label: "Wszystkie kolory",
      text: "Każdy kolor musi być widoczny. Wybierz, gdy napisy mają własne tło.",
    },
    {
      value: "variants",
      label: "Warianty",
      text: "Musi pasować cały jeden wariant. Wybierz, gdy tło napisów jest stałe, a litery zmieniają kolor.",
    },
  ];
  const mode = $derived<Mode>(hasVariants(cfg) ? "variants" : cfg.combinator);
  const several = $derived((cfg.signals ?? []).length > 1);

  function setMode(next: Mode) {
    if (next === mode) return;
    if (next === "variants") {
      onChange((c) => withVariantLegacyFloor({ ...c, variants: seedVariants(c, roiArea) }));
      return;
    }
    onChange((c) => {
      const plain: SubtitleDetectionConfig = { ...c, combinator: next };
      delete plain.variants;
      return plain;
    });
  }

  // Older presets store pixels. They read as that pixel count (or a share of
  // the reference area without a screenshot) and keep their stored value until
  // the author edits it.
  const areaPx = $derived(roiSize?.area ?? null);
  const area = $derived(roiArea ?? diagnostics?.total ?? null);
  const minimum = $derived(
    cfg.min_ratio ??
      (areaPx !== null
        ? floorShareFromPx(cfg.min_signal_pixels, areaPx)
        : area
          ? cfg.min_signal_pixels / area
          : null),
  );
  const measurable = $derived(floorFromFrame(cfg, diagnostics, perSignal) !== null);
</script>

<div class="grid min-w-0 gap-3">
  <div class="grid gap-2">
    <h4 class="text-sm font-semibold">Kiedy czytać</h4>
    {#if several || mode === "variants"}
      <div
        class="border-border flex flex-wrap gap-0.5 rounded-md border p-0.5"
        role="group"
        aria-label="Kiedy czytać"
      >
        {#each MODES as option (option.value)}
          <button
            type="button"
            class="focus-visible:ring-ring min-h-8 flex-auto rounded px-1.5 text-xs whitespace-nowrap font-medium outline-none focus-visible:ring-2 {mode ===
            option.value
              ? 'bg-accent-soft text-foreground'
              : 'text-foreground-muted hover:text-foreground'}"
            aria-pressed={mode === option.value}
            onclick={() => setMode(option.value)}>{option.label}</button
          >
        {/each}
      </div>
      <p class="text-foreground-muted text-sm text-pretty">
        {MODES.find((m) => m.value === mode)?.text}
      </p>
    {/if}
  </div>

  {#if mode === "variants"}
    <MaskVariantsEditor {cfg} {areaPx} {diagnostics} {onChange} {onSetFromFrame} />
    <PxReferenceNote size={roiSize} />
  {:else}
    <div class="grid gap-1.5">
      <Label for="{id}-min" class="text-sm">
        {!several
          ? "Minimum koloru"
          : mode === "all"
            ? "Minimum każdego koloru"
            : "Minimum wszystkich kolorów razem"}
      </Label>
      <div class="flex flex-wrap items-center gap-2">
        <PxShareField
          id="{id}-min"
          ratio={minimum}
          size={areaPx}
          kind="floor"
          of="obszaru"
          onChange={(ratio) => onChange((c) => ({ ...c, min_ratio: ratio ?? 0 }))}
        />
        <Button variant="outline" size="sm" disabled={!measurable} onclick={() => onSetFromFrame()}>
          Ustaw na podstawie zrzutu
        </Button>
      </div>
      {#if areaPx === null && cfg.min_ratio == null && cfg.min_signal_pixels > 0}
        <p class="text-foreground-muted text-xs">
          Zapisane jako {cfg.min_signal_pixels} px. Wczytaj zrzut, aby edytować minimum w pikselach.
        </p>
      {/if}
      <p class="text-foreground-muted text-xs">
        {#if !diagnostics}
          Wczytaj zrzut z napisem, aby zmierzyć kolor.
        {:else if !measurable}
          Na tym zrzucie nie widać tych kolorów. Wybierz zrzut z napisem.
        {:else}
          Kliknij, gdy na wybranym zrzucie widać napis.
        {/if}
      </p>
      <PxReferenceNote size={roiSize} />
    </div>
  {/if}
</div>
