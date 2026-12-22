<script lang="ts">
  import { goto } from "$app/navigation";
  import { page } from "$app/state";
  import { onMount } from "svelte";
  import ArrowLeft from "@lucide/svelte/icons/arrow-left";
  import { Button } from "#lib/components/ui/button/index.ts";
  import type { Preset, VoicePackId } from "#lib/bindings.ts";
  import { ROUTES } from "#lib/routes.ts";
  import { packOverridesStore } from "#lib/stores/pack-overrides.svelte.ts";
  import MinimalPresetEditor from "../../../developer/preset-editor/minimal-preset-editor.svelte";

  const packId = $derived(page.params.packId as VoicePackId);

  onMount(() => {
    void packOverridesStore.load(packId);
  });

  async function saveRoi(preset: Preset): Promise<void> {
    await packOverridesStore.savePreset(preset);
    goto(ROUTES.libraryPackSettings(packId));
  }
</script>

<div class="bg-background text-foreground flex h-full w-full flex-col overflow-hidden">
  <header class="bg-surface/40 border-border flex shrink-0 items-center gap-2 border-b px-4 py-2">
    <Button variant="ghost" size="sm" onclick={() => goto(ROUTES.libraryPackSettings(packId))}>
      <ArrowLeft class="size-3.5" />
      Ustawienia voicepacka
    </Button>
  </header>

  <div class="min-h-0 flex-1">
    {#if packOverridesStore.view}
      <MinimalPresetEditor
        title="Obszary napisów"
        initialPreset={packOverridesStore.view.effective_preset}
        ocrSettingsOverride={packOverridesStore.view.effective_ocr}
        onSave={saveRoi}
        showExport
        saveHint="Zmiany zapiszą się tylko u Ciebie i zadziałają od następnej sesji. Autorskie ustawienia przywrócisz w ustawieniach voicepacka."
      />
    {:else if packOverridesStore.error}
      <div class="grid justify-items-start gap-3 p-6 text-sm" role="alert">
        <p class="font-medium">Nie udało się wczytać ustawień paczki</p>
        <p class="text-foreground-muted">{packOverridesStore.error}</p>
        <Button variant="outline" size="sm" onclick={() => void packOverridesStore.load(packId)}>
          Spróbuj ponownie
        </Button>
      </div>
    {:else}
      <p class="text-foreground-muted p-6 text-sm" role="status">Wczytywanie…</p>
    {/if}
  </div>
</div>
