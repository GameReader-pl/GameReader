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
  <title>Dźwięk · Ustawienia voicepacka · GameReader</title>
</svelte:head>

{#if packOverridesStore.loading && !view}
  <p class="text-foreground-muted text-sm">Ładowanie…</p>
{:else if packOverridesStore.error}
  <p class="text-destructive text-sm">{packOverridesStore.error}</p>
{:else if view}
  <!-- tauri-specta splits `max_catch_up_speed` into a union of "either key
       name" shapes because of its `#[serde(alias = "queue_playback_speed")]`
       on the Rust side; the IPC payload always carries the canonical field. -->
  {@const effectiveSound = view.effective_sound as {
    playback_speed: number;
    max_catch_up_speed: number;
  }}
  {@const baseSpeed = effectiveSound.playback_speed ?? 1.0}
  {@const nextSpeed = effectiveSound.max_catch_up_speed ?? 1.2}
  <div class="flex flex-col gap-3">
    <PackOverrideField
      label="Prędkość bazowa"
      description="Tempo pierwszej kwestii w serii wypowiedzi."
      source={fieldSource(view.user.sound?.playback_speed, view.author.sound?.playback_speed)}
      hasOverride={view.user.sound?.playback_speed != null}
      onReset={() => packOverridesStore.queueSound({ playback_speed: null })}
      valueLabel={`${round2(baseSpeed).toFixed(2)}×`}
    >
      <Slider
        commitOnRelease
        type="single"
        value={baseSpeed}
        min={0.8}
        max={1.8}
        step={0.05}
        onValueInput={(v) =>
          packOverridesStore.previewSound({ playback_speed: round2(v as number) })}
        onValueChange={(v) =>
          packOverridesStore.queueSound({ playback_speed: round2(v as number) })}
      />
    </PackOverrideField>

    <PackOverrideField
      label="Każda następna kwestia"
      description="Tempo kolejnych kwestii czekających w kolejce."
      source={fieldSource(
        view.user.sound?.max_catch_up_speed,
        view.author.sound?.max_catch_up_speed,
      )}
      hasOverride={view.user.sound?.max_catch_up_speed != null}
      onReset={() => packOverridesStore.queueSound({ max_catch_up_speed: null })}
      valueLabel={`${round2(nextSpeed).toFixed(2)}×`}
    >
      <Slider
        commitOnRelease
        type="single"
        value={nextSpeed}
        min={0.8}
        max={1.8}
        step={0.05}
        onValueInput={(v) =>
          packOverridesStore.previewSound({ max_catch_up_speed: round2(v as number) })}
        onValueChange={(v) =>
          packOverridesStore.queueSound({ max_catch_up_speed: round2(v as number) })}
      />
    </PackOverrideField>
  </div>
{/if}
