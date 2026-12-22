<script lang="ts">
  import type { AudioMappingMode } from "#lib/bindings.ts";
  import Hash from "@lucide/svelte/icons/hash";
  import ListOrdered from "@lucide/svelte/icons/list-ordered";
  import Info from "@lucide/svelte/icons/info";
  import { Switch } from "#lib/components/ui/switch/index.ts";
  import type { PackWizardState } from "./wizard-state.svelte";
  let { wizard }: { wizard: PackWizardState } = $props();

  function mapping(value: AudioMappingMode) {
    void wizard.updateAudioOptions({ ...wizard.audioOptions, mapping: value });
  }

  /**
   * Silence is the one option that can act on clips already inside the pack.
   * When nothing is selected, ticking it has to be planned as an in-place
   * reprocess of `audio/` — and because the wizard's state must stay free of
   * native calls, the directory is resolved here through the `path` plugin
   * (and only on the one path that needs it).
   */
  async function setTrimSilence(checked: boolean) {
    const needsAudioDir =
      checked && wizard.pendingPaths.length === 0 && wizard.clipIds.size > 0 && !!wizard.folderPath;
    let audioDir: string | undefined;
    if (needsAudioDir) {
      const { join } = await import("@tauri-apps/api/path");
      audioDir = await join(wizard.folderPath!, "audio");
    }
    await wizard.updateAudioOptions({ ...wizard.audioOptions, trim_silence: checked }, audioDir);
  }

  const options = [
    {
      value: "id" as AudioMappingMode,
      title: "Po identyfikatorze",
      hint: "Nazwa pliku (bez rozszerzenia) musi być równa ID napisu — kolejność plików nie ma znaczenia.",
      icon: Hash,
    },
    {
      value: "order" as AudioMappingMode,
      title: "Po kolejności",
      hint: "Kolejny plik trafia do kolejnego napisu, po naturalnym posortowaniu nazw (1, 2, 10…). Liczba nagrań musi być równa liczbie napisów.",
      icon: ListOrdered,
    },
  ];

  const activeHint = $derived(
    options.find((option) => option.value === wizard.audioOptions.mapping)!.hint,
  );
</script>

<div class="studio-panel">
  <div class="studio-panel-heading studio-mapping-head">
    <h3>Powiązanie z napisami</h3>
    <div
      class="studio-segmented studio-mapping-seg"
      role="radiogroup"
      aria-label="Powiązanie z napisami"
    >
      {#each options as option (option.value)}
        {@const Icon = option.icon}
        {@const selected = !wizard.reprocessingPack && wizard.audioOptions.mapping === option.value}
        <button
          type="button"
          role="radio"
          aria-checked={selected}
          disabled={wizard.reprocessingPack || wizard.busy}
          onclick={() => mapping(option.value)}
        >
          <Icon class="size-3" />
          {option.title}
        </button>
      {/each}
    </div>
  </div>
  <fieldset class="studio-panel-body studio-mapping-body" disabled={wizard.busy}>
    <p class="text-foreground-muted text-sm leading-relaxed">
      {#if wizard.reprocessingPack}
        Każdy klip w paczce nosi nazwę swojego napisu, więc w miejscu działa tylko dopasowanie po
        identyfikatorze. Wskaż pliki źródłowe, jeśli chcesz użyć kolejności.
      {:else}
        {activeHint}
      {/if}
    </p>
    <div class="studio-mapping-silence border-t border-border/60">
      <label class="studio-silence-toggle">
        <Switch
          checked={wizard.trimSilence}
          disabled={wizard.busy}
          onCheckedChange={(checked) => void setTrimSilence(checked)}
          size="sm"
          aria-label="Usuń ciszę"
        />
        Usuń ciszę
      </label>
      <p class="text-foreground-muted text-sm leading-relaxed">
        {#if wizard.trimSilence}
          <strong class="text-foreground">Włączone</strong> — przycina brzegi i skraca pauzy od 0,2 s
          do 0,08 s, bez zmiany tempa mowy.
        {:else}
          <strong class="text-foreground">Wyłączone</strong> — klipy trafią do voicepacka bez zmian.
          Domyślnie włączone dla MP3, WAV i innych formatów; wyłączone dla Opus.
        {/if}
      </p>
      {#if wizard.trimSilence}
        <p class="studio-alert" data-tone="warning">
          <Info class="mt-0.5 size-3.5 shrink-0" />
          <span>
            Wyłącz tę opcję, jeśli chcesz tylko dodać brakujące nagrania — teraz zostaną
            przetworzone ponownie również klipy już obecne w paczce.
          </span>
        </p>
      {/if}
    </div>
  </fieldset>
</div>
