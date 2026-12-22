<script lang="ts">
  import * as Select from "#lib/components/ui/select/index.ts";
  import { packOverridesStore } from "#lib/stores/pack-overrides.svelte.ts";
  import { platformStore } from "#lib/stores/platform.svelte.ts";
  import PackOverrideField, {
    type OverrideSource,
  } from "#lib/components/library/pack-override-field.svelte";
  import PlatformCapabilityNotice from "#lib/components/platform-capability-notice.svelte";
  import type { HookMatchStrategy } from "#lib/bindings.ts";

  const view = $derived(packOverridesStore.view);
  const hookAvailable = $derived(platformStore.hooks);

  $effect(() => {
    void platformStore.load();
  });

  function fieldSource(userVal: unknown, authorVal: unknown): OverrideSource {
    if (userVal != null) return "user";
    if (authorVal != null) return "author";
    return "default";
  }

  const options: { value: HookMatchStrategy; label: string }[] = [
    { value: "exact", label: "Dokładne dopasowanie" },
    { value: "wholetext", label: "Rozmyte (cały tekst)" },
    { value: "startswith", label: "Zaczyna się od" },
  ];
</script>

<svelte:head>
  <title>HOOK · Ustawienia voicepacka · GameReader</title>
</svelte:head>

{#if packOverridesStore.loading && !view}
  <p class="text-foreground-muted text-sm">Ładowanie…</p>
{:else if packOverridesStore.error}
  <p class="text-destructive text-sm">{packOverridesStore.error}</p>
{:else if view}
  <div class="flex flex-col gap-3">
    <PlatformCapabilityNotice />
    {#if platformStore.loaded && !hookAvailable}
      <div
        role="status"
        class="border-warning/40 border-l-2 text-warning flex flex-col gap-1.5 rounded-md border px-3 py-2 text-xs"
      >
        <p class="font-semibold">HOOK nie jest dostępny na tej platformie</p>
        <p class="text-warning/85 leading-relaxed">
          Wtryskiwanie wtyczki działa tylko na Windows. Zapisana strategia dopasowania pozostaje w
          paczce i wróci do użycia w wersji Windows.
        </p>
      </div>
    {/if}
    <div>
      <PackOverrideField
        label="Strategia dopasowania"
        description="Jak tekst z gry jest dopasowywany do kwestii."
        source={fieldSource(view.user.hook?.match_strategy, view.author.hook?.match_strategy)}
        hasOverride={view.user.hook?.match_strategy != null}
        disabled={!hookAvailable}
        onReset={() => packOverridesStore.setHookMatchStrategy(null)}
      >
        <Select.Root
          type="single"
          value={view.hook_match_strategy}
          onValueChange={(v) => packOverridesStore.setHookMatchStrategy(v as HookMatchStrategy)}
        >
          <Select.Trigger class="w-full" disabled={!hookAvailable}>
            {options.find((o) => o.value === view.hook_match_strategy)?.label ?? "—"}
          </Select.Trigger>
          <Select.Content>
            {#each options as opt (opt.value)}
              <Select.Item value={opt.value} label={opt.label} />
            {/each}
          </Select.Content>
        </Select.Root>
      </PackOverrideField>
    </div>
  </div>
{/if}
