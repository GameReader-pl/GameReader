<script lang="ts">
  import CircleAlert from "@lucide/svelte/icons/circle-alert";
  import CircleCheck from "@lucide/svelte/icons/circle-check";
  import CircleX from "@lucide/svelte/icons/circle-x";
  import FolderOpen from "@lucide/svelte/icons/folder-open";
  import RefreshCcw from "@lucide/svelte/icons/refresh-ccw";
  import TriangleAlert from "@lucide/svelte/icons/triangle-alert";
  import Filter from "@lucide/svelte/icons/filter";
  import CircleSlash from "@lucide/svelte/icons/circle-slash";
  import Circle from "@lucide/svelte/icons/circle";
  import StepIntro from "./step-intro.svelte";
  import { Button } from "#lib/components/ui/button/index.ts";
  import { Progress } from "#lib/components/ui/progress/index.ts";
  import { Switch } from "#lib/components/ui/switch/index.ts";
  import { plural } from "#lib/utils/format.ts";
  import { packChecklist } from "./stage-status";
  import type { PackWizardState } from "./wizard-state.svelte";

  type Props = { wizard: PackWizardState };
  let { wizard }: Props = $props();

  let issueFilter = $state<"all" | "errors" | "warnings" | "skipped">("all");

  const structuralWarnings = $derived(
    wizard.validationReport?.warnings.filter((w) => w.path !== null) ?? [],
  );
  const skipWarnings = $derived(
    wizard.validationReport?.warnings.filter((w) => w.path === null) ?? [],
  );

  const progressPct = $derived.by(() => {
    if (!wizard.validationProgress || !wizard.validationProgress.total) return null;
    return Math.round((wizard.validationProgress.done / wizard.validationProgress.total) * 100);
  });

  const errorCount = $derived(wizard.validationReport?.errors.length ?? 0);
  const warningCount = $derived(wizard.validationReport?.warnings.length ?? 0);

  const tone = $derived(errorCount > 0 ? "destructive" : warningCount > 0 ? "warning" : "success");

  const issueTabs = $derived([
    { id: "all" as const, label: "Wszystkie", count: errorCount + warningCount, tone: "muted" },
    { id: "errors" as const, label: "Błędy", count: errorCount, tone: "destructive" },
    {
      id: "warnings" as const,
      label: "Ostrzeżenia",
      count: structuralWarnings.length,
      tone: "warning",
    },
    { id: "skipped" as const, label: "Pominięte", count: skipWarnings.length, tone: "muted" },
  ]);

  function showSection(section: "errors" | "warnings" | "skipped"): boolean {
    if (issueFilter === "all") return true;
    return issueFilter === section;
  }

  const checklist = $derived(packChecklist(wizard));
  const checklistDone = $derived(checklist.filter((item) => item.ok).length);
</script>

<section class="flex flex-col gap-4">
  <StepIntro
    title="Kontrola przed wydaniem"
    description="Walidacja sprawdza strukturę, kompletność napisów i dekoduje każde nagranie. Tutaj zobaczysz wszystko, co wymaga poprawy."
  >
    {#snippet side()}
      {#if wizard.validationReport && !wizard.validating}
        <span class="studio-tag" data-tone={tone === "success" ? "success" : tone}>
          {errorCount > 0
            ? `${errorCount} ${plural(errorCount, "błąd", "błędy", "błędów")}`
            : warningCount > 0
              ? `${warningCount} ${plural(warningCount, "ostrzeżenie", "ostrzeżenia", "ostrzeżeń")}`
              : "Czysto"}
        </span>
      {/if}
    {/snippet}
  </StepIntro>
  {#if wizard.validating}
    <div class="studio-panel">
      <div class="studio-panel-body flex flex-col gap-3">
        <div
          class="text-foreground-muted flex items-center gap-2 text-sm"
          role="status"
          aria-live="polite"
        >
          <span
            class="border-current size-4 animate-spin rounded-full border-2 border-t-transparent"
          ></span>
          Dekodowanie i sprawdzanie plików…
          {#if wizard.validationProgress && wizard.validationProgress.total > 0}
            <span class="tabular-nums">
              ({wizard.validationProgress.done} / {wizard.validationProgress.total} plików{progressPct !==
              null
                ? ` · ${progressPct}%`
                : ""})
            </span>
          {/if}
        </div>
        {#if wizard.validationProgress && wizard.validationProgress.total > 0}
          <Progress value={progressPct ?? undefined} max={100} />
        {/if}
      </div>
    </div>
  {:else if wizard.validationReport}
    <div class="studio-report" data-tone={tone} role="status" aria-live="polite">
      <div class="studio-report-headline">
        {#if errorCount > 0}
          <CircleAlert class="size-5" />
          <span>
            {errorCount}
            {plural(errorCount, "błąd", "błędy", "błędów")}{warningCount > 0
              ? ` · ${warningCount} ${plural(warningCount, "ostrzeżenie", "ostrzeżenia", "ostrzeżeń")}`
              : ""} — popraw przed budową
          </span>
        {:else if warningCount > 0}
          <TriangleAlert class="size-5" />
          <span>
            {warningCount}
            {plural(warningCount, "ostrzeżenie", "ostrzeżenia", "ostrzeżeń")} — możesz kontynuować po
            potwierdzeniu
          </span>
        {:else}
          <CircleCheck class="size-5" />
          <span>Walidacja czysta — gotowe do budowy</span>
        {/if}
      </div>
      <div class="text-foreground-muted flex items-center gap-2 text-sm">
        <span class="tabular-nums">{wizard.validationElapsedMs ?? "?"} ms</span>
        <Button
          variant="ghost"
          size="sm"
          onclick={() => void wizard.runValidation()}
          disabled={wizard.validating}
        >
          <RefreshCcw class="size-3.5" />
          Sprawdź ponownie
        </Button>
      </div>
    </div>

    <div class="studio-split">
      <div class="flex min-w-0 flex-col gap-4">
        {#if errorCount + warningCount > 0}
          <div class="studio-segmented flex-wrap" role="group" aria-label="Filtr problemów">
            {#each issueTabs as tab (tab.id)}
              <button
                type="button"
                aria-pressed={issueFilter === tab.id}
                disabled={tab.count === 0}
                onclick={() => (issueFilter = tab.id)}
              >
                {tab.label}
                <span class="tabular-nums opacity-70">{tab.count}</span>
              </button>
            {/each}
          </div>
        {:else}
          <div class="studio-panel studio-empty">
            <CircleCheck class="text-success size-6" />
            <strong>Nic do poprawy</strong>
            <p>
              Zdekodowano {wizard.validationReport.subtitle_count}
              {plural(wizard.validationReport.subtitle_count, "napis", "napisy", "napisów")} i
              {wizard.validationReport.clip_count}
              {plural(wizard.validationReport.clip_count, "klip", "klipy", "klipów")} bez zastrzeżeń
              — voicepack jest gotowy do budowy.
            </p>
          </div>
        {/if}

        {#if errorCount > 0 && showSection("errors")}
          <div class="studio-panel">
            <div class="studio-panel-heading">
              <div class="flex items-center gap-2">
                <CircleAlert class="text-destructive size-4" />
                <h3>Błędy blokujące budowę</h3>
              </div>
              <span class="studio-tag" data-tone="destructive">{errorCount}</span>
            </div>
            <div class="studio-issues">
              {#each wizard.validationReport.errors as issue, i (i)}
                <div class="studio-issue" data-tone="destructive">
                  <CircleX class="text-destructive mt-0.5 size-3.5 shrink-0" />
                  <div class="min-w-0">
                    <p class="studio-issue-message">{issue.message}</p>
                    {#if issue.path}
                      <code class="studio-issue-path">{issue.path}</code>
                    {/if}
                  </div>
                </div>
              {/each}
            </div>
          </div>
        {/if}

        {#if structuralWarnings.length > 0 && showSection("warnings")}
          <div class="studio-panel">
            <div class="studio-panel-heading">
              <div class="flex items-center gap-2">
                <TriangleAlert class="text-warning size-4" />
                <h3>Ostrzeżenia plików</h3>
              </div>
              <span class="studio-tag" data-tone="warning">{structuralWarnings.length}</span>
            </div>
            <div class="studio-issues">
              {#each structuralWarnings as issue, i (i)}
                <div class="studio-issue" data-tone="warning">
                  <TriangleAlert class="text-warning mt-0.5 size-3.5 shrink-0" />
                  <div class="min-w-0">
                    <p class="studio-issue-message">{issue.message}</p>
                    {#if issue.path}
                      <code class="studio-issue-path">{issue.path}</code>
                    {/if}
                  </div>
                </div>
              {/each}
            </div>
          </div>
        {/if}

        {#if skipWarnings.length > 0 && showSection("skipped")}
          <div class="studio-panel">
            <div class="studio-panel-heading">
              <div class="flex items-center gap-2">
                <FolderOpen class="text-foreground-muted size-4" />
                <h3>Pliki pominięte przy budowaniu</h3>
              </div>
              <span class="studio-tag">{skipWarnings.length}</span>
            </div>
            <div class="studio-issues">
              {#each skipWarnings as issue, i (i)}
                <div class="studio-issue" data-tone="muted">
                  <CircleSlash class="studio-dim mt-0.5 size-3.5 shrink-0" />
                  <div class="min-w-0">
                    <p class="studio-issue-message text-foreground-muted">{issue.message}</p>
                    {#if issue.path}
                      <code class="studio-issue-path">{issue.path}</code>
                    {/if}
                  </div>
                </div>
              {/each}
            </div>
          </div>
        {/if}

        {#if warningCount > 0}
          <label class="studio-ack" data-on={wizard.warningsAcknowledged}>
            <Switch
              checked={wizard.warningsAcknowledged}
              onCheckedChange={(v) => (wizard.warningsAcknowledged = v)}
            />
            <span>Akceptuję ostrzeżenia — chcę kontynuować mimo nich.</span>
          </label>
        {/if}
      </div>
      <aside>
        <div class="studio-panel">
          <div class="studio-panel-heading">
            <h3>Kompletność voicepacka</h3>
            <span
              class="studio-tag"
              data-tone={checklistDone === checklist.length ? "success" : tone}
              >{checklistDone} z {checklist.length}</span
            >
          </div>
          <div class="studio-panel-body">
            <ul class="studio-checklist">
              {#each checklist as item (item.key)}
                <li class="studio-checklist-item" data-ok={item.ok}>
                  {#if item.ok}
                    <CircleCheck class="text-success size-3.5 shrink-0" aria-label="Gotowe" />
                  {:else}
                    <Circle class="studio-dim size-3.5 shrink-0" aria-label="Brak" />
                  {/if}
                  <span class="studio-checklist-label">{item.label}</span>
                  <span class="studio-checklist-value">{item.note}</span>
                </li>
              {/each}
            </ul>
          </div>
        </div>
      </aside>
    </div>
  {:else if wizard.validationError}
    <div class="studio-alert" data-tone="destructive" role="alert">
      Walidacja nie powiodła się: {wizard.validationError}
    </div>
    <Button
      variant="outline"
      onclick={() => void wizard.runValidation()}
      disabled={!wizard.folderPath}
    >
      <RefreshCcw class="size-3.5" />
      Spróbuj ponownie
    </Button>
  {:else}
    <div class="studio-panel studio-empty">
      <Filter class="studio-dim size-6" />
      <strong>Brak wyników walidacji</strong>
      <p>Wybierz folder w pierwszym etapie, aby uruchomić kontrolę zawartości voicepacka.</p>
    </div>
  {/if}
</section>
