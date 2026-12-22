<script lang="ts">
  import ImageIcon from "@lucide/svelte/icons/image";
  import Trash2 from "@lucide/svelte/icons/trash-2";
  import Info from "@lucide/svelte/icons/info";
  import Wand2 from "@lucide/svelte/icons/wand-2";
  import { open as openFileDialog } from "@tauri-apps/plugin-dialog";
  import { Button } from "#lib/components/ui/button/index.ts";
  import StepIntro from "./step-intro.svelte";
  import ConfirmDialog from "./confirm-dialog.svelte";
  import CoverCropper from "#lib/components/pack-builder/cover-cropper.svelte";
  import { commands, type CoverCrop, type CoverFormat } from "#lib/bindings.ts";
  import type { PackWizardState } from "./wizard-state.svelte";

  type Props = { wizard: PackWizardState; onSkip: () => void };
  let { wizard, onSkip }: Props = $props();

  const TIPS = [
    "Wybierz szeroki kadr z gry, najlepiej bez interfejsu HUD.",
    "Ważne elementy trzymaj blisko środka — krawędzie bywają przycinane.",
    "Tytuł i identyfikator gry trafiają na dolny pas — zostaw tam spokój.",
  ];

  let coverSrc = $state<string | null>(null);
  let selectedPreview = $state<string | null>(null);
  let removeConfirmOpen = $state(false);

  $effect(() => {
    const path = wizard.folderPath;
    const cover = wizard.folderSummary?.cover;
    if (!path || !cover) {
      coverSrc = null;
      return;
    }
    let cancelled = false;
    // Read through the backend rather than `convertFileSrc`: the wizard folder
    // is an arbitrary path outside `assetProtocol.scope`, and widening that
    // scope to cover it would grant the whole webview filesystem read access.
    // Imported lazily: the prerender pass compiles this effect away, which
    // leaves a static `@tauri-apps` import looking unused in that bundle.
    import("@tauri-apps/api/path")
      .then(({ join }) => join(path, cover))
      .then((absolute) => commands.readImageFile(absolute))
      .then((src) => {
        if (!cancelled) coverSrc = src;
      })
      .catch(() => {
        if (!cancelled) coverSrc = null;
      });
    return () => {
      cancelled = true;
    };
  });

  async function pickCover() {
    const selected = (await openFileDialog({
      multiple: false,
      filters: [{ name: "Obrazy", extensions: ["jpg", "jpeg", "png", "webp"] }],
    })) as string | null;
    if (!selected) return;
    wizard.coverError = null;
    try {
      selectedPreview = await commands.readImageFile(selected);
      // Stage immediately so leaving the step persists the pick (centre-crop
      // default) even if the cropper never reports a rectangle.
      wizard.stageCover(selected);
    } catch (e) {
      wizard.coverError = String(e);
    }
  }

  /** Cropper reported its live rectangle/format — keep the staged selection
   * current so a step leave applies exactly what the author is looking at. */
  function stageCrop(crop: CoverCrop, format: CoverFormat) {
    const pending = wizard.pendingCover;
    if (pending) wizard.stageCover(pending.sourcePath, format, crop);
  }

  async function applyCover(crop: CoverCrop, format: CoverFormat) {
    const pending = wizard.pendingCover;
    if (!pending) return;
    const ok = await wizard.setCover(pending.sourcePath, format, crop);
    if (ok) selectedPreview = null;
  }

  function cancelCrop() {
    wizard.stageCover(null);
    selectedPreview = null;
  }

  async function removeCover() {
    const ok = await wizard.setCover(null);
    if (ok) selectedPreview = null;
  }
</script>

<section class="flex flex-col gap-4">
  <StepIntro
    title="Okładka voicepacka"
    description="Wybierz kadr, po którym gracze rozpoznają Twój voicepack w bibliotece."
  >
    {#snippet side()}
      <span class="studio-tag" data-tone={wizard.folderSummary?.cover ? "success" : undefined}>
        {wizard.folderSummary?.cover ? "Okładka ustawiona" : "Brak okładki"}
      </span>
    {/snippet}
  </StepIntro>
  <div class="studio-split">
    <div class="min-w-0">
      {#if wizard.coverError}
        <div class="studio-alert mb-4" data-tone="destructive" role="alert">
          <span>Nie udało się zapisać okładki: {wizard.coverError}</span>
        </div>
      {/if}

      {#if selectedPreview}
        <CoverCropper
          sourcePath={selectedPreview}
          onApply={applyCover}
          onCancel={cancelCrop}
          onCropChange={stageCrop}
          loading={wizard.coverLoading}
          packName={wizard.manifestForm.name}
        />
      {:else if coverSrc}
        <div class="studio-panel">
          <div class="studio-panel-heading">
            <div>
              <h3>Aktualna okładka</h3>
              <p>Kadr zapisany w folderze voicepacka — gotowy do biblioteki.</p>
            </div>
            <div class="flex items-center gap-2">
              <Button
                variant="outline"
                size="sm"
                onclick={pickCover}
                disabled={wizard.coverLoading}
              >
                <ImageIcon class="size-3.5" />
                Zmień obraz
              </Button>
              <Button
                variant="ghost"
                size="sm"
                class="text-destructive/80 hover:text-destructive"
                onclick={() => (removeConfirmOpen = true)}
                disabled={wizard.coverLoading}
              >
                <Trash2 class="size-3.5" />
                Usuń
              </Button>
            </div>
          </div>
          <div class="studio-panel-body">
            <div class="studio-preview-cover mx-auto flex max-w-2xl items-center justify-center">
              <img src={coverSrc} alt="Aktualna okładka" />
            </div>
            <p class="text-foreground-muted mt-4 flex items-center gap-2 text-sm">
              <Wand2 class="size-3.5 shrink-0" /> Podmień obraz, aby ponownie dopasować kadr w edytorze
              zbliżenia.
            </p>
          </div>
        </div>
      {:else}
        <div class="studio-panel">
          <div class="studio-empty">
            <span class="studio-icon"><ImageIcon class="size-6" /></span>
            <strong>Miejsce na Twoją okładkę</strong>
            <p>
              Wczytaj JPG, PNG lub WebP — dopasujesz kadr w edytorze. Okładkę możesz też dodać
              później.
            </p>
            <div class="flex items-center gap-2">
              <Button
                variant="outline"
                size="sm"
                onclick={pickCover}
                disabled={wizard.coverLoading}
              >
                <ImageIcon class="size-3.5" />
                Wybierz
              </Button>
              <Button variant="ghost" size="sm" onclick={onSkip} disabled={wizard.coverLoading}>
                Pomiń
              </Button>
            </div>
          </div>
        </div>
      {/if}
    </div>
    <aside class="studio-panel">
      <div class="studio-panel-heading">
        <h3>Parametry kadru</h3>
        <span class="studio-tag">460 × 215</span>
      </div>
      <div class="studio-panel-body">
        <dl class="studio-ro-list">
          <div class="studio-ro">
            <dt>Docelowy rozmiar</dt>
            <dd>460 × 215</dd>
          </div>
          <div class="studio-ro">
            <dt>Proporcja</dt>
            <dd>2,14 : 1</dd>
          </div>
          <div class="studio-ro">
            <dt>Format</dt>
            <dd>JPG lub PNG</dd>
          </div>
        </dl>
        <ul class="studio-tips">
          {#each TIPS as tip (tip)}
            <li><Info class="text-accent-ink mt-0.5 size-3 shrink-0" /><span>{tip}</span></li>
          {/each}
        </ul>
      </div>
    </aside>
  </div>

  <ConfirmDialog
    bind:open={removeConfirmOpen}
    title="Usunąć okładkę?"
    description="Plik okładki zostanie usunięty z folderu voicepacka. Wybór obrazu zajmie chwilę, jeśli zechcesz go przywrócić."
    confirmLabel="Usuń okładkę"
    onConfirm={removeCover}
  />
</section>
