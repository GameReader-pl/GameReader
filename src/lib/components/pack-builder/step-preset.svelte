<script lang="ts">
  import { onMount } from "svelte";
  import StepIntro from "./step-intro.svelte";
  import ConfirmDialog from "./confirm-dialog.svelte";
  import { Button } from "#lib/components/ui/button/index.ts";
  import { commands, type Preset } from "#lib/bindings.ts";
  import MinimalPresetEditor from "../../../routes/developer/preset-editor/minimal-preset-editor.svelte";
  import type { PackWizardState } from "./wizard-state.svelte";

  type Props = { wizard: PackWizardState };
  let { wizard }: Props = $props();

  let loading = $state(true);
  let loadError = $state<string | null>(null);
  let initialPreset = $state<Preset | null>(null);

  async function presetPath(): Promise<string | null> {
    if (!wizard.folderPath) return null;
    const { join } = await import("@tauri-apps/api/path");
    return join(wizard.folderPath, "preset.json");
  }

  // One-shot per mount, mirroring the per-pack ROI route: `StepPreset` is
  // destroyed and recreated whenever the wizard steps away from "preset" and
  // back (the `{#if}` chain in `+page.svelte` swaps components rather than
  // reusing one across stages), so a fresh mount always matches the current
  // `folderPath` — no reactive re-load is needed.
  onMount(() => {
    void (async () => {
      loading = true;
      loadError = null;
      try {
        const path = await presetPath();
        if (path && wizard.folderSummary?.has_preset) {
          initialPreset = await commands.readLocalPreset(path);
        }
      } catch (e) {
        loadError = String(e);
      } finally {
        loading = false;
      }
    })();
  });

  async function save(preset: Preset): Promise<void> {
    await wizard.writePreset(preset);
  }

  let confirmSkip = $state(false);
</script>

<section class="flex min-h-0 flex-1 flex-col gap-4">
  <StepIntro
    title="Preset OCR"
    description="Pokaż aplikacji, gdzie gra wyświetla napisy i jak je czytać. Bez presetu możesz przejść dalej tylko jako voicepack HOOK."
  >
    {#snippet side()}
      <span
        class="studio-tag"
        data-tone={wizard.presetResolved && !wizard.pendingPreset ? "success" : "warning"}
        data-testid="preset-status"
      >
        {#if wizard.pendingPreset}
          Niezapisane zmiany
        {:else if wizard.folderSummary?.has_preset}
          preset.json zapisany
        {:else if wizard.presetSkipped}
          Pominięto — voicepack tylko HOOK
        {:else}
          Brak preset.json
        {/if}
      </span>
      {#if !wizard.folderSummary?.has_preset && !wizard.presetSkipped}
        <Button variant="outline" size="sm" onclick={() => (confirmSkip = true)}>
          Pomiń — voicepack tylko HOOK
        </Button>
      {/if}
    {/snippet}
  </StepIntro>

  <ConfirmDialog
    bind:open={confirmSkip}
    title="Utworzyć voicepack tylko HOOK?"
    description="Voicepack nie będzie miał preset.json, więc nie zadziała z OCR — tylko z wtyczką HOOK (plugin.dll). Walidacja zgłosi błąd, jeśli w folderze nie będzie też plugin.dll. Możesz wrócić i zapisać preset w dowolnym momencie."
    confirmLabel="Tak, bez presetu"
    onConfirm={() => (wizard.presetSkipped = true)}
  />

  {#if loadError}
    <div class="studio-alert" data-tone="destructive" role="alert">
      <span>Nie udało się wczytać istniejącego presetu: {loadError}</span>
    </div>
  {/if}

  {#if wizard.presetError}
    <div class="studio-alert" data-tone="destructive" role="alert">
      <span>Nie udało się zapisać presetu: {wizard.presetError}</span>
    </div>
  {/if}

  {#if loading}
    <div class="studio-panel studio-empty">
      <span class="border-current size-5 animate-spin rounded-full border-2 border-t-transparent"
      ></span>
      <strong>Wczytywanie presetu…</strong>
    </div>
  {:else}
    <div
      class="flex h-[38rem] min-h-0 flex-1 flex-col overflow-hidden rounded-[var(--r-pane)] border border-border"
    >
      <MinimalPresetEditor
        title="Preset OCR"
        {initialPreset}
        onSave={save}
        draft={wizard.pendingPreset}
        onDraft={(preset) => wizard.stagePreset(preset)}
        showLoad={false}
        embedded
        saveHint="Preset zapisze się w folderze paczki, także gdy przejdziesz do innego etapu generatora."
      />
    </div>
  {/if}
</section>
