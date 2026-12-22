<script lang="ts">
  import { Slider } from "#lib/components/ui/slider/index.ts";
  import { round2 } from "#lib/utils/format.ts";
  import { packOverridesStore } from "#lib/stores/pack-overrides.svelte.ts";
  import PackOverrideField, {
    type OverrideSource,
  } from "#lib/components/library/pack-override-field.svelte";

  const view = $derived(packOverridesStore.view);

  function fieldSource(userVal: unknown, authorVal: unknown): OverrideSource {
    if (userVal != null) return "user";
    if (authorVal != null) return "author";
    return "default";
  }
</script>

<svelte:head>
  <title>Jakość OCR · Ustawienia voicepacka · GameReader</title>
</svelte:head>

{#if packOverridesStore.loading && !view}
  <p class="text-foreground-muted text-sm">Ładowanie…</p>
{:else if packOverridesStore.error}
  <p class="text-destructive text-sm">{packOverridesStore.error}</p>
{:else if view}
  {@const confidence = view.effective_ocr.confidence_threshold ?? 0.85}
  {@const emissionSimilarity = view.effective_ocr.emission_similarity ?? 0.85}
  <div class="flex flex-col gap-3">
    <PackOverrideField
      label="Interwał przechwytywania"
      description="Czas między kolejnymi zrzutami ekranu."
      source={fieldSource(view.user.ocr?.capture_interval, view.author.ocr?.capture_interval)}
      hasOverride={view.user.ocr?.capture_interval != null}
      onReset={() => packOverridesStore.queueOcr({ capture_interval: null })}
      valueLabel={`${view.effective_ocr.capture_interval} ms`}
    >
      <Slider
        commitOnRelease
        type="single"
        value={view.effective_ocr.capture_interval}
        min={100}
        max={1000}
        step={10}
        onValueInput={(v) => packOverridesStore.previewOcr({ capture_interval: v as number })}
        onValueChange={(v) => packOverridesStore.queueOcr({ capture_interval: v as number })}
      />
    </PackOverrideField>

    <PackOverrideField
      label="Próg pewności"
      description="Poniżej tej pewności tekst jest odrzucany."
      source={fieldSource(
        view.user.ocr?.confidence_threshold,
        view.author.ocr?.confidence_threshold,
      )}
      hasOverride={view.user.ocr?.confidence_threshold != null}
      onReset={() => packOverridesStore.queueOcr({ confidence_threshold: null })}
      valueLabel={round2(confidence).toFixed(2)}
    >
      <Slider
        commitOnRelease
        type="single"
        value={confidence}
        min={0}
        max={1}
        step={0.01}
        onValueInput={(v) =>
          packOverridesStore.previewOcr({ confidence_threshold: round2(v as number) })}
        onValueChange={(v) =>
          packOverridesStore.queueOcr({ confidence_threshold: round2(v as number) })}
      />
    </PackOverrideField>

    <PackOverrideField
      label="Minimalna długość tekstu"
      description="Krótsze odczyty są odrzucane jako szum."
      source={fieldSource(view.user.ocr?.min_text_length, view.author.ocr?.min_text_length)}
      hasOverride={view.user.ocr?.min_text_length != null}
      onReset={() => packOverridesStore.queueOcr({ min_text_length: null })}
      valueLabel={`${view.effective_ocr.min_text_length} znaków`}
    >
      <Slider
        commitOnRelease
        type="single"
        value={view.effective_ocr.min_text_length}
        min={1}
        max={64}
        step={1}
        onValueInput={(v) => packOverridesStore.previewOcr({ min_text_length: v as number })}
        onValueChange={(v) => packOverridesStore.queueOcr({ min_text_length: v as number })}
      />
    </PackOverrideField>

    <PackOverrideField
      label="Próg stabilizacji tekstu"
      description="Jak bardzo kolejne odczyty muszą być zgodne."
      source={fieldSource(view.user.ocr?.emission_similarity, view.author.ocr?.emission_similarity)}
      hasOverride={view.user.ocr?.emission_similarity != null}
      onReset={() => packOverridesStore.queueOcr({ emission_similarity: null })}
      valueLabel={round2(emissionSimilarity).toFixed(2)}
    >
      <Slider
        commitOnRelease
        type="single"
        value={emissionSimilarity}
        min={0}
        max={1}
        step={0.01}
        onValueInput={(v) =>
          packOverridesStore.previewOcr({ emission_similarity: round2(v as number) })}
        onValueChange={(v) =>
          packOverridesStore.queueOcr({ emission_similarity: round2(v as number) })}
      />
    </PackOverrideField>

    <PackOverrideField
      label="Klatki stabilizacji"
      description="Ile razy z rzędu napis musi się powtórzyć."
      source={fieldSource(view.user.ocr?.stable_frames, view.author.ocr?.stable_frames)}
      hasOverride={view.user.ocr?.stable_frames != null}
      onReset={() => packOverridesStore.queueOcr({ stable_frames: null })}
      valueLabel={`${view.effective_ocr.stable_frames} klatek`}
    >
      <Slider
        commitOnRelease
        type="single"
        value={view.effective_ocr.stable_frames}
        min={0}
        max={5}
        step={1}
        onValueInput={(v) => packOverridesStore.previewOcr({ stable_frames: v as number })}
        onValueChange={(v) => packOverridesStore.queueOcr({ stable_frames: v as number })}
      />
    </PackOverrideField>
  </div>
{/if}
