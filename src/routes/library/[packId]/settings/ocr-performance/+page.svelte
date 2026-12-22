<script lang="ts">
  import { Slider } from "#lib/components/ui/slider/index.ts";
  import { Switch } from "#lib/components/ui/switch/index.ts";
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
  <title>Wydajność · Ustawienia voicepacka · GameReader</title>
</svelte:head>

{#if packOverridesStore.loading && !view}
  <p class="text-foreground-muted text-sm">Ładowanie…</p>
{:else if packOverridesStore.error}
  <p class="text-destructive text-sm">{packOverridesStore.error}</p>
{:else if view}
  {@const adaptiveCapture = view.effective_ocr.adaptive_capture ?? true}
  {@const backoffAfterQuietTicks = view.effective_ocr.backoff_after_quiet_ticks ?? 12}
  {@const backoffMaxIntervalMs = view.effective_ocr.backoff_max_interval_ms ?? 500}
  {@const holdSkipDetection = view.effective_ocr.hold_skip_detection ?? true}
  {@const holdRedetectTicks = view.effective_ocr.hold_redetect_ticks ?? 3}
  <div class="flex flex-col gap-3">
    <PackOverrideField
      label="Adaptacyjny interwał"
      description="Wydłuża przerwy między zrzutami, gdy ekran się nie zmienia."
      source={fieldSource(view.user.ocr?.adaptive_capture, view.author.ocr?.adaptive_capture)}
      hasOverride={view.user.ocr?.adaptive_capture != null}
      onReset={() => packOverridesStore.queueOcr({ adaptive_capture: null })}
      inline
    >
      <Switch
        checked={adaptiveCapture}
        onCheckedChange={(v) => packOverridesStore.queueOcr({ adaptive_capture: v })}
      />
    </PackOverrideField>

    {#if adaptiveCapture}
      <PackOverrideField
        label="Liczba cichych klatek"
        description="Po tylu klatkach bez zmian interwał zaczyna rosnąć."
        source={fieldSource(
          view.user.ocr?.backoff_after_quiet_ticks,
          view.author.ocr?.backoff_after_quiet_ticks,
        )}
        hasOverride={view.user.ocr?.backoff_after_quiet_ticks != null}
        onReset={() => packOverridesStore.queueOcr({ backoff_after_quiet_ticks: null })}
        valueLabel={`${backoffAfterQuietTicks} klatek`}
      >
        <Slider
          commitOnRelease
          type="single"
          value={backoffAfterQuietTicks}
          min={1}
          max={600}
          step={1}
          onValueInput={(v) =>
            packOverridesStore.previewOcr({ backoff_after_quiet_ticks: v as number })}
          onValueChange={(v) =>
            packOverridesStore.queueOcr({ backoff_after_quiet_ticks: v as number })}
        />
      </PackOverrideField>

      <PackOverrideField
        label="Maksymalny interwał"
        description="Górny limit wydłużonego interwału."
        source={fieldSource(
          view.user.ocr?.backoff_max_interval_ms,
          view.author.ocr?.backoff_max_interval_ms,
        )}
        hasOverride={view.user.ocr?.backoff_max_interval_ms != null}
        onReset={() => packOverridesStore.queueOcr({ backoff_max_interval_ms: null })}
        valueLabel={`${backoffMaxIntervalMs} ms`}
      >
        <Slider
          commitOnRelease
          type="single"
          value={backoffMaxIntervalMs}
          min={100}
          max={5000}
          step={50}
          onValueInput={(v) =>
            packOverridesStore.previewOcr({ backoff_max_interval_ms: v as number })}
          onValueChange={(v) =>
            packOverridesStore.queueOcr({ backoff_max_interval_ms: v as number })}
        />
      </PackOverrideField>
    {/if}

    <PackOverrideField
      label="Pomijaj detekcję przy stałym napisie"
      description="Niezmieniony obszar jest sprawdzany tanim skanem pikseli zamiast modelu OCR."
      source={fieldSource(view.user.ocr?.hold_skip_detection, view.author.ocr?.hold_skip_detection)}
      hasOverride={view.user.ocr?.hold_skip_detection != null}
      onReset={() => packOverridesStore.queueOcr({ hold_skip_detection: null })}
      inline
    >
      <Switch
        checked={holdSkipDetection}
        onCheckedChange={(v) => packOverridesStore.queueOcr({ hold_skip_detection: v })}
      />
    </PackOverrideField>

    {#if holdSkipDetection}
      <PackOverrideField
        label="Wymuszona ponowna detekcja"
        description="Po tylu pominiętych klatkach model uruchamia się mimo to."
        source={fieldSource(
          view.user.ocr?.hold_redetect_ticks,
          view.author.ocr?.hold_redetect_ticks,
        )}
        hasOverride={view.user.ocr?.hold_redetect_ticks != null}
        onReset={() => packOverridesStore.queueOcr({ hold_redetect_ticks: null })}
        valueLabel={`co ${holdRedetectTicks + 1} klatek`}
      >
        <Slider
          commitOnRelease
          type="single"
          value={holdRedetectTicks}
          min={1}
          max={40}
          step={1}
          onValueInput={(v) => packOverridesStore.previewOcr({ hold_redetect_ticks: v as number })}
          onValueChange={(v) => packOverridesStore.queueOcr({ hold_redetect_ticks: v as number })}
        />
      </PackOverrideField>
    {/if}
  </div>
{/if}
