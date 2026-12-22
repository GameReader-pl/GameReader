<script lang="ts">
  import * as Select from "#lib/components/ui/select/index.ts";
  import { packOverridesStore } from "#lib/stores/pack-overrides.svelte.ts";
  import PackOverrideField, {
    type OverrideSource,
  } from "#lib/components/library/pack-override-field.svelte";
  import type { MatchStrategy } from "#lib/bindings.ts";

  const view = $derived(packOverridesStore.view);

  function fieldSource(userVal: unknown, authorVal: unknown): OverrideSource {
    if (userVal != null) return "user";
    if (authorVal != null) return "author";
    return "default";
  }

  const options: { value: MatchStrategy; label: string }[] = [
    { value: "wholetext", label: "Rozmyte (cały tekst)" },
    { value: "startswith", label: "Zaczyna się od" },
    { value: "typewriter", label: "Maszyna do pisania" },
  ];
</script>

<svelte:head>
  <title>Dopasowanie tekstu · Ustawienia voicepacka · GameReader</title>
</svelte:head>

{#if packOverridesStore.loading && !view}
  <p class="text-foreground-muted text-sm">Ładowanie…</p>
{:else if packOverridesStore.error}
  <p class="text-destructive text-sm">{packOverridesStore.error}</p>
{:else if view}
  {@const matchStrategy = view.effective_ocr.match_strategy ?? "wholetext"}
  <div class="flex flex-col gap-3">
    <PackOverrideField
      label="Strategia dopasowania"
      description="Jak odczyt z ekranu jest dopasowywany do kwestii."
      source={fieldSource(view.user.ocr?.match_strategy, view.author.ocr?.match_strategy)}
      hasOverride={view.user.ocr?.match_strategy != null}
      onReset={() => packOverridesStore.queueOcr({ match_strategy: null })}
    >
      <Select.Root
        type="single"
        value={matchStrategy}
        onValueChange={(v) => packOverridesStore.queueOcr({ match_strategy: v as MatchStrategy })}
      >
        <Select.Trigger class="w-full">
          {options.find((o) => o.value === matchStrategy)?.label ?? "—"}
        </Select.Trigger>
        <Select.Content>
          {#each options as opt (opt.value)}
            <Select.Item value={opt.value} label={opt.label} />
          {/each}
        </Select.Content>
      </Select.Root>
    </PackOverrideField>
  </div>
{/if}
