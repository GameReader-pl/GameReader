<script lang="ts">
  import StepIntro from "./step-intro.svelte";
  import { open as openFolderDialog } from "@tauri-apps/plugin-dialog";
  import FolderOpen from "@lucide/svelte/icons/folder-open";
  import { Button } from "$lib/components/ui/button/index.js";
  import type { PackWizardState } from "./wizard-state.svelte";

  type Props = { wizard: PackWizardState };
  let { wizard }: Props = $props();

  // The field mirrors the workspace folder — a pick (wherever it came from)
  // shows up as the path value — and doubles as the paste target. Typing alone
  // changes nothing until Enter runs `setFolder`, so the wizard is the source
  // of truth and this stays a plain mirror; a writable `$derived` re-syncs to
  // it whenever `folderPath` changes while still accepting local edits.
  let typedPath = $derived(wizard.folderPath ?? "");

  async function pickFolder() {
    try {
      const picked = await openFolderDialog({ multiple: false, directory: true });
      if (!picked) return;
      await wizard.setFolder(picked);
    } catch (e) {
      wizard.summaryError = String(e);
    }
  }

  async function submitTypedPath() {
    const path = typedPath.trim();
    if (!path) return;
    await wizard.setFolder(path);
  }
</script>

<section class="flex min-h-0 flex-1 flex-col gap-4">
  <StepIntro
    title="Projekt voicepacka"
    description="Wybierz folder projektu. Tu zbierasz napisy, nagrania i ustawienia voicepacka."
  />

  {#if wizard.summaryError}
    <p class="studio-alert" data-tone="destructive" role="alert">
      {wizard.summaryError}
    </p>
  {/if}

  <!-- The picker never changes shape: picking a folder only pastes its path
       into the field below. -->
  <div class="studio-pick-center">
    <div class="studio-pick">
      <div class="studio-pick-head">
        <span class="studio-pick-glyph"><FolderOpen class="size-6" /></span>
        <h3>Wskaż folder projektu</h3>
        <p>Wskaż istniejący folder z napisami i nagraniami — pracujemy tylko w tym, co wskażesz.</p>
      </div>
      <div class="studio-pick-body">
        <div class="studio-pick-row">
          <input
            class="studio-path"
            type="text"
            bind:value={typedPath}
            placeholder="Wklej ścieżkę do folderu…"
            onkeydown={(e) => e.key === "Enter" && void submitTypedPath()}
            aria-label="Ścieżka folderu projektu"
          />
          <Button
            class="shrink-0"
            size="icon-lg"
            onclick={pickFolder}
            aria-label="Wybierz folder"
            data-tooltip="Wybierz folder projektu"
          >
            <FolderOpen class="size-4" />
          </Button>
        </div>
      </div>
    </div>
  </div>
</section>
