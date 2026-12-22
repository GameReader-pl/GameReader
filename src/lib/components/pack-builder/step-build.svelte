<script lang="ts">
  import { save as saveDialog } from "@tauri-apps/plugin-dialog";
  import CircleAlert from "@lucide/svelte/icons/circle-alert";
  import CircleCheck from "@lucide/svelte/icons/circle-check";
  import FileUp from "@lucide/svelte/icons/file-up";
  import Package from "@lucide/svelte/icons/package";
  import ArrowUpRight from "@lucide/svelte/icons/arrow-up-right";
  import CopyIcon from "@lucide/svelte/icons/copy";
  import RotateCcw from "@lucide/svelte/icons/rotate-ccw";
  import StepIntro from "./step-intro.svelte";
  import ConfirmDialog from "./confirm-dialog.svelte";
  import { Button } from "#lib/components/ui/button/index.ts";
  import { Progress } from "#lib/components/ui/progress/index.ts";
  import { copyWithFeedback } from "#lib/utils/clipboard.ts";
  import type { PackWizardState } from "./wizard-state.svelte";

  type Props = {
    wizard: PackWizardState;
    onOpenDistribution: () => void;
  };
  let { wizard, onOpenDistribution }: Props = $props();

  const BYTES_PER_UNIT = 1024;

  let copiedChecksum = $state(false);
  let resetConfirmOpen = $state(false);

  function formatBytes(n: number): string {
    if (!Number.isFinite(n) || n <= 0) return "0 B";
    const units = ["B", "KB", "MB", "GB", "TB"];
    let i = 0;
    let v = n;
    while (v >= BYTES_PER_UNIT && i < units.length - 1) {
      v /= BYTES_PER_UNIT;
      i += 1;
    }
    return `${v.toFixed(v >= 100 || i === 0 ? 0 : v >= 10 ? 1 : 2)} ${units[i]}`;
  }

  function slug(s: string): string {
    return (
      s
        .toLowerCase()
        .normalize("NFKD")
        .replace(/[\u0300-\u036f]/g, "")
        .replace(/[^a-z0-9]+/g, "-")
        .replace(/^-+|-+$/g, "") || "pack"
    );
  }

  async function pickOutPath() {
    wizard.buildError = null;
    try {
      const picked = await saveDialog({
        defaultPath: `${slug(wizard.manifestForm.name)}.zip`,
        filters: [{ name: "Voice pack", extensions: ["zip"] }],
      });
      if (picked) {
        // A new destination invalidates the previous export: leaving the old
        // result card up would claim the archive was written to a path the
        // author has just moved away from.
        if (picked !== wizard.buildResult?.outPath) wizard.buildResult = null;
        wizard.outPath = picked;
      }
    } catch (e) {
      wizard.buildError = String(e);
    }
  }

  async function copyChecksum() {
    if (!wizard.buildResult) return;
    await copyWithFeedback(wizard.buildResult.checksum, (v) => (copiedChecksum = v));
  }

  const progressPct = $derived.by(() => {
    if (!wizard.buildProgress || !wizard.buildProgress.total) return null;
    return Math.round((wizard.buildProgress.done / wizard.buildProgress.total) * 100);
  });
</script>

<section class="flex flex-col gap-4">
  <StepIntro
    title={wizard.buildResult ? "Voicepack zbudowany" : "Budowa voicepacka"}
    description="Zbuduj archiwum ZIP z zawartością projektu. Po zbudowaniu otrzymasz sumę kontrolną i gotowy wpis do repozytorium."
  >
    {#snippet side()}
      {#if wizard.buildResult}
        <span class="studio-tag" data-tone="success"><CircleCheck class="size-3" /> Zbudowano</span>
      {:else}
        <span class="studio-tag">ZIP</span>
      {/if}
    {/snippet}
  </StepIntro>
  <div class="flex flex-col gap-4">
    {#if wizard.buildError}
      <div class="studio-alert" data-tone="destructive" role="alert">
        <CircleAlert class="mt-0.5 size-4 shrink-0" />
        <span>{wizard.buildError}</span>
      </div>
    {/if}

    <div class="studio-panel">
      <div class="studio-panel-heading">
        <div>
          <h3>Plik wynikowy</h3>
          <p>Kompletny voicepack do importu w GameReader.</p>
        </div>
        <span class="studio-tag">ZIP</span>
      </div>
      <div class="studio-panel-body flex flex-col gap-4">
        <!-- The archive states itself the way the library will read it: its
             filename, then version, locale and the size it will occupy. -->
        <div class="flex items-center gap-3.5">
          <span class="studio-file-glyph"><Package class="size-5" /></span>
          <div class="min-w-0">
            <p class="studio-file-name">{slug(wizard.manifestForm.name)}.zip</p>
            <p class="studio-file-meta">
              v{wizard.manifestForm.version || "1.0.0"} · {wizard.manifestForm.locale ||
                "pl-PL"}{#if wizard.buildResult}
                · {formatBytes(wizard.buildResult.fileSizeBytes)}{/if}
            </p>
          </div>
        </div>
        <div class="studio-subcard flex-row items-center justify-between gap-3">
          <div class="min-w-0">
            <p class="studio-section-label">Lokalizacja zapisu</p>
            <p class="text-foreground-muted mt-1 break-all font-mono text-sm">
              {wizard.outPath ?? "Wybierz miejsce na gotowy voicepack"}
            </p>
          </div>
          <Button variant="outline" size="sm" onclick={pickOutPath} disabled={wizard.building}>
            <FileUp class="size-3.5" />
            {wizard.outPath ? "Zmień" : "Wybierz lokalizację"}
          </Button>
        </div>
      </div>
    </div>

    {#if wizard.building}
      <div class="studio-panel">
        <div class="studio-panel-body flex flex-col gap-3">
          <div
            class="text-foreground-muted flex items-center justify-between text-sm"
            role="status"
            aria-live="polite"
          >
            <span>
              Budowanie…
              {#if wizard.buildProgress && wizard.buildProgress.filesTotal > 0}
                <span class="tabular-nums">
                  ({wizard.buildProgress.filesDone} / {wizard.buildProgress.filesTotal} plików)
                </span>
              {/if}
            </span>
            <span class="tabular-nums">
              {wizard.buildProgress
                ? `${formatBytes(wizard.buildProgress.done)} / ${formatBytes(wizard.buildProgress.total ?? 0)}`
                : "—"}
            </span>
          </div>
          <Progress value={progressPct ?? undefined} max={100} />
        </div>
      </div>
    {/if}

    {#if wizard.buildResult}
      <div class="studio-report" data-tone="success" role="status">
        <div class="studio-report-headline">
          <CircleCheck class="size-4 shrink-0" />
          <div class="flex min-w-0 flex-col gap-1">
            <span>Zapisano voicepack</span>
            <code class="studio-checksum" title={wizard.buildResult.outPath}
              >blake3: {wizard.buildResult.checksum}</code
            >
          </div>
        </div>
        <Button variant="outline" size="sm" onclick={copyChecksum}>
          <CopyIcon class="size-3.5" />
          {copiedChecksum ? "Skopiowano" : "Kopiuj sumę"}
        </Button>
      </div>
      <div class="flex flex-wrap gap-2.5">
        <Button onclick={onOpenDistribution}>
          <ArrowUpRight class="size-4" />
          Pokaż wpis index.json
        </Button>
        <Button
          variant="outline"
          class="text-destructive-ink hover:text-destructive"
          onclick={() => (resetConfirmOpen = true)}
        >
          <RotateCcw class="size-4" />
          Zacznij od nowa
        </Button>
      </div>
    {/if}
  </div>

  <ConfirmDialog
    bind:open={resetConfirmOpen}
    title="Zacząć od nowa?"
    description="Wyczyścimy formularz, listę napisów i wybrany folder — pliki na dysku zostaną. Tej operacji nie można cofnąć."
    confirmLabel="Wyczyść projekt"
    onConfirm={() => wizard.resetForNewPack()}
  />
</section>
