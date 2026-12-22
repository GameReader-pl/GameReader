<script lang="ts">
  import { open as openFileDialog } from "@tauri-apps/plugin-dialog";
  import Plus from "@lucide/svelte/icons/plus";
  import Trash2 from "@lucide/svelte/icons/trash-2";
  import FileText from "@lucide/svelte/icons/file-text";
  import Upload from "@lucide/svelte/icons/upload";
  import Braces from "@lucide/svelte/icons/braces";
  import Save from "@lucide/svelte/icons/save";
  import Search from "@lucide/svelte/icons/search";
  import Keyboard from "@lucide/svelte/icons/keyboard";
  import CircleAlert from "@lucide/svelte/icons/circle-alert";
  import { Button } from "#lib/components/ui/button/index.ts";
  import { VirtualList } from "#lib/components/ui/virtual-list/index.ts";
  import StepIntro from "./step-intro.svelte";
  import ConfirmDialog from "./confirm-dialog.svelte";
  import JumpToLine from "./jump-to-line.svelte";
  import type { PackWizardState } from "./wizard-state.svelte";
  import { DEFAULT_LANGUAGE, SUBTITLE_LANGUAGES, subtitleTextKey } from "./subtitle-languages";
  import { countLabel } from "#lib/utils/format.ts";
  import type { SubtitleEntryDto } from "#lib/bindings.ts";

  type Props = { wizard: PackWizardState };
  let { wizard }: Props = $props();

  type Mode = "lines" | "json";
  let mode = $state<Mode>("lines");
  let linesText = $state("");
  let jsonText = $state("");

  let importLanguage = $state<string>(DEFAULT_LANGUAGE);
  let query = $state("");
  let emptyOnly = $state(false);

  const ROW_H = 46;
  const rows = $derived(wizard.subtitles);

  const emptyCount = $derived(
    rows.filter((row) => !(row as Record<string, string>)[subtitleTextKey(importLanguage)]?.trim())
      .length,
  );

  // Filtering keeps the row's original index alongside it: without it, an
  // edit made while a filter is active would be applied to the filtered
  // position instead of the real subtitle. Built in one pass so a 150k-entry
  // pack does not pay an `indexOf` per visible row.
  const visibleRows = $derived.by(() => {
    const needle = query.trim().toLowerCase();
    const key = subtitleTextKey(importLanguage);
    if (!needle && !emptyOnly) return rows.map((row, index) => ({ row, index }));
    const out: { row: SubtitleEntryDto; index: number }[] = [];
    for (let index = 0; index < rows.length; index += 1) {
      const row = rows[index]!;
      const text = (row as Record<string, string>)[key];
      if (emptyOnly && text?.trim()) continue;
      if (
        needle &&
        !row.id.toLowerCase().includes(needle) &&
        !text?.toLowerCase().includes(needle)
      ) {
        continue;
      }
      out.push({ row, index });
    }
    return out;
  });

  let list = $state<{ scrollToIndex(index: number): void } | null>(null);

  $effect(() => {
    void query;
    void emptyOnly;
    void importLanguage;
    list?.scrollToIndex(0);
  });

  async function applyLines() {
    const lang = importLanguage === DEFAULT_LANGUAGE ? null : importLanguage.trim();
    await wizard.applyLines(linesText, lang);
  }

  async function pickFile() {
    const picked = await openFileDialog({
      multiple: false,
      filters: [
        { name: "Napisy", extensions: ["json", "txt"] },
        { name: "Wszystkie", extensions: ["*"] },
      ],
    });
    if (typeof picked === "string") await wizard.applyFromFile(picked);
  }

  function rowText(row: SubtitleEntryDto): string {
    return (row as Record<string, string>)[subtitleTextKey(importLanguage)] ?? "";
  }

  const modes: { id: Mode; label: string; icon: typeof Upload }[] = [
    { id: "lines", label: "Linie", icon: FileText },
    { id: "json", label: "JSON", icon: Braces },
  ];

  const JSON_PLACEHOLDER = '{ "entries": [ { "id": "subtitle_0000001", "text": "…" } ] }';

  const hasRows = $derived(rows.length > 0);

  /**
   * Every load path replaces the whole row list, so a load started over unsaved
   * edits silently discards them — the rows are only persisted by the explicit
   * "Zapisz napisy" button. The guard is deliberately limited to dirty state:
   * an empty or saved list replaces without ceremony.
   */
  let pendingReplace = $state<null | (() => void | Promise<void>)>(null);

  function guardReplace(action: () => void | Promise<void>) {
    if (wizard.subtitlesDirty) {
      pendingReplace = () => void action();
      return;
    }
    void action();
  }
</script>

<section class="flex min-h-0 flex-1 flex-col gap-4">
  {#snippet languagePicker()}
    <label class="text-foreground-muted flex items-center gap-2 text-sm whitespace-nowrap">
      Język
      <select
        id="subtitle-edit-language"
        bind:value={importLanguage}
        aria-label="Język edycji"
        data-tooltip="Steruje kolumną tekstu i wyszukiwaniem"
        class="studio-select"
      >
        {#each SUBTITLE_LANGUAGES as lang (lang.value)}
          <option value={lang.value}>{lang.label}</option>
        {/each}
      </select>
    </label>
  {/snippet}

  <StepIntro
    title="Edytor napisów"
    description="Wczytaj dialogi, sprawdź tekst i nadaj im identyfikatory. Nagrania połączysz z nimi w następnym kroku."
  >
    {#snippet side()}
      <div class="flex items-center gap-2">
        {#if emptyCount > 0}
          <span class="studio-tag" data-tone="warning">{emptyCount} bez tekstu</span>
        {/if}
      </div>
    {/snippet}
  </StepIntro>
  <div class="studio-editor">
    <aside class="studio-editor-tools">
      <div class="studio-panel">
        <div class="studio-panel-heading">
          <div>
            <h3>Źródło napisów</h3>
            <p>Wczytanie zastąpi bieżącą listę.</p>
          </div>
        </div>
        <div class="studio-panel-body studio-panel-body-dense">
          <Button
            size="sm"
            variant="outline"
            class="h-auto w-full justify-start whitespace-normal py-2"
            onclick={() => guardReplace(pickFile)}
          >
            <Upload class="size-3.5" /> Wczytaj .txt lub subtitles.json
          </Button>

          <!-- Pasting is the other half of the same decision, so it shares the
               panel instead of hiding behind a pair of mode cards: the segment
               says what the box below means, and the box is always there. -->
          <div
            class="studio-segmented self-start"
            role="radiogroup"
            aria-label="Rodzaj wklejanego tekstu"
          >
            {#each modes as option (option.id)}
              {@const Icon = option.icon}
              <button
                type="button"
                role="radio"
                aria-checked={mode === option.id}
                onclick={() => (mode = option.id)}
              >
                <Icon class="size-3" />
                {option.label}
              </button>
            {/each}
          </div>

          {#if mode === "json"}
            <textarea
              aria-label="Dokument JSON z napisami"
              bind:value={jsonText}
              rows="4"
              placeholder={JSON_PLACEHOLDER}
              class="studio-paste"></textarea>
            <p class="studio-section-label">zachowuje ID i warianty językowe</p>
            <Button
              size="sm"
              onclick={() => guardReplace(() => wizard.applyJson(jsonText))}
              disabled={!jsonText.trim()}
            >
              <Upload class="size-3.5" /> Wczytaj JSON
            </Button>
          {:else}
            <textarea
              aria-label="Napisy po jednej linii"
              bind:value={linesText}
              rows="4"
              placeholder="Jedna linia napisu na wiersz…"
              class="studio-paste"></textarea>
            <p class="studio-section-label">
              {countLabel(
                linesText.split("\n").filter((l) => l.trim()).length,
                "niepusta linia",
                "niepuste linie",
                "niepustych linii",
              )}
            </p>
            <Button size="sm" onclick={() => guardReplace(applyLines)} disabled={!linesText.trim()}>
              <Plus class="size-3.5" /> Zamień na wpisy
            </Button>
          {/if}
        </div>
      </div>

      {#if wizard.subtitlesError}
        <div class="studio-alert" data-tone="destructive" role="alert">
          <CircleAlert class="mt-0.5 size-3.5 shrink-0" />
          <span>{wizard.subtitlesError}</span>
        </div>
      {/if}
    </aside>
    <div class="studio-editor-content studio-panel">
      <div class="studio-panel-heading">
        <div class="flex min-w-0 flex-wrap items-center gap-2.5">
          <h3 class="tabular-nums">{countLabel(rows.length, "wpis", "wpisy", "wpisów")}</h3>
          {#if wizard.subtitlesDirty}
            <span class="studio-tag" data-tone="warning">Niezapisane zmiany</span>
          {:else if hasRows}
            <span class="studio-tag" data-tone="success">Zapisane</span>
          {/if}
          <p>Kliknij komórkę, aby edytować ID lub tekst.</p>
        </div>
        <div class="flex flex-wrap items-center gap-2">
          <Button size="sm" variant="outline" onclick={() => wizard.addSubtitleRow()}>
            <Plus class="size-3.5" /> Dodaj wiersz
          </Button>
          <Button
            size="sm"
            onclick={() => wizard.saveSubtitles()}
            disabled={wizard.subtitlesSaving || !wizard.subtitlesDirty}
            data-tooltip={wizard.subtitlesDirty
              ? "Zapisz zmiany w subtitles.json"
              : "Brak zmian do zapisania"}
          >
            <Save class="size-3.5" />
            {wizard.subtitlesSaving ? "Zapisywanie…" : "Zapisz napisy"}
          </Button>
        </div>
      </div>

      {#if rows.length === 0}
        <div class="studio-toolbar border-t-0">
          {@render languagePicker()}
          <span class="studio-tail">Wybrany język dotyczy też wklejanego tekstu.</span>
        </div>
        <div class="studio-empty">
          <FileText class="studio-dim size-8" />
          <strong>Tu pojawią się Twoje dialogi</strong>
          <p>
            Wczytaj plik z panelu obok, wklej tekst albo dodaj pierwszy wiersz przyciskiem powyżej.
          </p>
          <Button variant="outline" size="sm" onclick={() => guardReplace(pickFile)}>
            <Upload class="size-3.5" /> Wczytaj plik
          </Button>
        </div>
      {:else}
        <div class="studio-toolbar border-t-0">
          <label class="studio-search">
            <Search class="size-3.5 shrink-0" />
            <input
              type="search"
              aria-label="Szukaj napisu"
              placeholder="Szukaj po ID lub tekście…"
              bind:value={query}
            />
          </label>
          <button
            type="button"
            class="studio-filter"
            aria-pressed={emptyOnly}
            onclick={() => (emptyOnly = !emptyOnly)}
            disabled={emptyCount === 0}>Bez tekstu <span>{emptyCount}</span></button
          >
          {#if !query.trim() && !emptyOnly}
            <JumpToLine count={rows.length} onJump={(index) => list?.scrollToIndex(index)} />
          {/if}
          {@render languagePicker()}
          <span class="studio-tail" aria-live="polite"
            >{visibleRows.length.toLocaleString("pl-PL")} / {rows.length.toLocaleString(
              "pl-PL",
            )}</span
          >
        </div>
        {#if visibleRows.length === 0}
          <div class="studio-empty">
            <Search class="studio-dim size-6" />
            <strong>Brak pasujących wpisów</strong>
            <p>Zmień wyszukiwanie lub wyłącz filtr.</p>
            <Button
              size="sm"
              variant="outline"
              onclick={() => {
                query = "";
                emptyOnly = false;
              }}>Wyczyść filtry</Button
            >
          </div>
        {:else}
          <div class="studio-table-heading studio-rows py-2">
            <span>Lp.</span>
            <span class="studio-rows-id">Identyfikator</span>
            <span>Tekst napisu</span>
            <span></span>
          </div>
          <VirtualList
            bind:this={list}
            items={visibleRows}
            rowHeight={ROW_H}
            getKey={(entry) => entry.index}
            class="min-h-48 flex-1"
          >
            {#snippet row(entry: { row: SubtitleEntryDto; index: number })}
              {@const originalIndex = entry.index}
              {@const row = entry.row}
              <div class="studio-data-row studio-rows border-border/60 h-full border-b">
                <span class="studio-rows-index">{originalIndex + 1}</span>
                <input
                  aria-label={`Identyfikator napisu ${originalIndex + 1}`}
                  value={row.id}
                  oninput={(e) => wizard.editSubtitle(originalIndex, "id", e.currentTarget.value)}
                  class="studio-rows-id hover:border-border focus:border-accent text-foreground-muted h-8 min-w-0 truncate rounded border border-transparent bg-transparent px-2 font-mono text-sm"
                />
                <input
                  aria-label={`Tekst napisu ${originalIndex + 1}`}
                  value={rowText(row)}
                  oninput={(e) =>
                    wizard.editSubtitle(
                      originalIndex,
                      subtitleTextKey(importLanguage),
                      e.currentTarget.value,
                    )}
                  placeholder="Tekst napisu…"
                  class="hover:border-border focus:border-accent text-foreground h-8 min-w-0 truncate rounded border border-transparent bg-transparent px-2 text-sm"
                />
                <span class="flex items-center justify-end gap-1.5">
                  {#if !rowText(row).trim()}
                    <Keyboard class="text-warning size-3.5 shrink-0" aria-label="Brak tekstu" />
                  {/if}
                  <button
                    type="button"
                    onclick={() => wizard.removeSubtitleRow(originalIndex)}
                    class="studio-row-action studio-row-action-destructive"
                    aria-label="Usuń wiersz"
                    data-tooltip="Usuń wiersz"
                  >
                    <Trash2 class="size-4" />
                  </button>
                </span>
              </div>
            {/snippet}
          </VirtualList>
        {/if}
      {/if}
    </div>
  </div>

  <ConfirmDialog
    open={pendingReplace !== null}
    onOpenChange={(v) => {
      if (!v) pendingReplace = null;
    }}
    title="Zastąpić bieżące napisy?"
    description="Masz niezapisane zmiany w edytorze. Wczytanie nowego źródła zastąpi całą listę i porzuci te zmiany — najpierw zapisz je przyciskiem „Zapisz napisy”, jeśli chcesz je zachować."
    confirmLabel="Zastąp listę"
    cancelLabel="Zachowaj i wróć"
    onConfirm={() => {
      const action = pendingReplace;
      pendingReplace = null;
      void action?.();
    }}
  />
</section>
