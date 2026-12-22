<script lang="ts">
  import { onDestroy } from "svelte";
  import { open as openFileDialog } from "@tauri-apps/plugin-dialog";
  import { getCurrentWebview } from "@tauri-apps/api/webview";
  import Search from "@lucide/svelte/icons/search";
  import FolderOpen from "@lucide/svelte/icons/folder-open";
  import Upload from "@lucide/svelte/icons/upload";
  import Play from "@lucide/svelte/icons/play";
  import Square from "@lucide/svelte/icons/square";
  import Trash2 from "@lucide/svelte/icons/trash-2";
  import CircleCheck from "@lucide/svelte/icons/circle-check";
  import Circle from "@lucide/svelte/icons/circle";
  import AudioLines from "@lucide/svelte/icons/audio-lines";
  import Volume2 from "@lucide/svelte/icons/volume-2";
  import X from "@lucide/svelte/icons/x";
  import CircleAlert from "@lucide/svelte/icons/circle-alert";
  import TriangleAlert from "@lucide/svelte/icons/triangle-alert";
  import RefreshCcw from "@lucide/svelte/icons/refresh-ccw";
  import ArrowRight from "@lucide/svelte/icons/arrow-right";
  import { Button } from "#lib/components/ui/button/index.ts";
  import { Progress } from "#lib/components/ui/progress/index.ts";
  import { VirtualList } from "#lib/components/ui/virtual-list/index.ts";
  import StepIntro from "./step-intro.svelte";
  import ConfirmDialog from "./confirm-dialog.svelte";
  import AudioImportOptions from "./audio-import-options.svelte";
  import AudioMappingPreview from "./audio-mapping-preview.svelte";
  import JumpToLine from "./jump-to-line.svelte";
  import { type PackWizardState } from "./wizard-state.svelte";
  import { DEFAULT_LANGUAGE, SUBTITLE_LANGUAGES, subtitleTextKey } from "./subtitle-languages";
  import { plural, countLabel } from "#lib/utils/format.ts";
  import { clipCoverage } from "./stage-status";
  import type { UnmatchedClip } from "#lib/bindings.ts";

  type Props = { wizard: PackWizardState };
  let { wizard }: Props = $props();

  let showUnmatched = $state(false);
  let showClips = $state(false);
  let query = $state("");
  let missingOnly = $state(false);
  let viewLanguage = $state<string>(DEFAULT_LANGUAGE);
  let unmatchedError = $state<string | null>(null);
  let clipPendingRemoval = $state<string | null>(null);

  const nf = new Intl.NumberFormat("pl-PL");

  const timingSummary = $derived.by(() => {
    const t = wizard.transcodeTimings;
    if (!t || t.total_secs === null) return null;
    return {
      files: t.files_processed,
      totalSecs: t.total_secs,
      avgPerFile: t.total_secs / Math.max(t.files_processed, 1),
    };
  });

  const ROW_H = 46;
  const rows = $derived(wizard.subtitles);
  const coverage = $derived(clipCoverage(wizard));
  const coveragePct = $derived(coverage === null ? null : Math.round(coverage * 100));
  const matchedClipCount = $derived(rows.length - wizard.missingClipCount);
  const visibleRows = $derived.by(() => {
    const needle = query.trim().toLowerCase();
    if (!needle && !missingOnly) return rows;
    return rows.filter(
      (row) =>
        (!missingOnly || !wizard.clipIds.has(row.id)) &&
        (!needle ||
          row.id.toLowerCase().includes(needle) ||
          rowText(row).toLowerCase().includes(needle)),
    );
  });
  $effect(() => {
    void query;
    void missingOnly;
    void viewLanguage;
    list?.scrollToIndex(0);
  });

  let list = $state<{ scrollToIndex(index: number): void } | null>(null);

  function rowText(row: { text?: string } & Record<string, string>): string {
    return row[subtitleTextKey(viewLanguage)] ?? "";
  }

  // Picking sources only *scans* — walking even a 150k-file folder takes
  // about a second. Nothing is converted until the author presses „Importuj
  // audio” (or moves on from the stage, which runs the reviewed plan).
  //
  // New sources form a new batch: the in-place reprocess intent is dropped
  // first (otherwise the fresh plan would be mislabelled as "przetwarzanie
  // paczki" and mapping would stay pinned to `id`), and the silence choice
  // resets to the automatic format-aware default. A manual tick belongs to the
  // batch it was made for, and carrying it onto a different set of files would
  // silently re-encode them.
  async function pick(paths: string[]) {
    if (wizard.busy) return;
    wizard.clearSources();
    wizard.audioOptions = { ...wizard.audioOptions, trim_silence: null };
    unmatchedError = null;
    showUnmatched = false;
    showClips = false;
    await wizard.scanSources(paths);
  }

  async function addFiles() {
    const picked = await openFileDialog({
      multiple: true,
      filters: [{ name: "Audio", extensions: ["opus", "wav", "mp3", "flac", "ogg", "m4a"] }],
    });
    if (Array.isArray(picked)) await pick(picked as string[]);
    else if (typeof picked === "string") await pick([picked]);
  }

  async function addFolder() {
    const picked = await openFileDialog({ directory: true, multiple: false });
    if (typeof picked === "string") await pick([picked]);
  }

  async function startTranscode() {
    await wizard.transcodeSources(wizard.pendingPaths);
  }

  async function importUnmatched(entry: UnmatchedClip, index: number) {
    const id = entry.id.trim();
    if (!id) {
      unmatchedError = "Wpisz ID napisu, do którego przypisać ten plik.";
      return;
    }
    if (!wizard.subtitles.some((row) => row.id === id)) {
      unmatchedError = `Nie ma napisu o ID „${id}”. Skopiuj ID z etapu Napisy.`;
      return;
    }
    unmatchedError = null;
    const outcomes = await wizard.importClips([
      {
        source: entry.source,
        id,
        trim_silence: wizard.trimSilence,
      },
    ]);
    if (outcomes.length === 0) {
      unmatchedError = "Import jest już w toku — poczekaj na jego zakończenie.";
      return;
    }
    if (outcomes[0]?.ok) {
      wizard.unmatched = wizard.unmatched.filter((_, i) => i !== index);
      wizard.unmatchedTotal = Math.max(0, wizard.unmatchedTotal - 1);
      wizard.scanSummary = null;
    } else if (outcomes[0]?.error) unmatchedError = outcomes[0].error;
  }

  async function preview(id: string) {
    await wizard.previewClip(id);
  }
  async function stop() {
    await wizard.stopPreview();
  }

  // OS drag-drop onto the webview. Drops may include files *or* folders; the
  // backend walks whatever it is handed, so no file-info plugin is needed.
  let dropActive = $state(false);
  const unlistenPromise = getCurrentWebview().onDragDropEvent((event) => {
    if (event.payload.type === "over" || event.payload.type === "enter") dropActive = true;
    else if (event.payload.type === "leave") dropActive = false;
    else if (event.payload.type === "drop") {
      dropActive = false;
      if (event.payload.paths.length > 0) void pick(event.payload.paths);
    }
  });

  onDestroy(() => {
    void wizard.stopPreview();
    void unlistenPromise.then((un) => un());
  });
</script>

<!-- min-h-0 + flex-1 so the step is exactly as tall as the pane it sits in;
     everything long inside it scrolls locally instead of pushing the
     wizard's stage rail and action bar off screen. -->
<section class="flex min-h-0 flex-1 flex-col gap-4">
  <StepIntro
    title="Nagrania i powiązania"
    description="Wybierz nagrania, sprawdź powiązania i zaimportuj gotowe klipy do voicepacka."
  >
    {#snippet side()}
      {#if rows.length > 0 && (wizard.clipsReadFailed || wizard.busy)}
        <div class="flex items-center gap-2">
          {#if wizard.clipsReadFailed}
            <span class="studio-tag" data-tone="destructive">Nie odczytano klipów</span>
          {/if}
          {#if wizard.busy}
            <span class="studio-tag" data-tone="accent"
              >{wizard.transcoding ? "Importowanie…" : "Skanowanie…"}</span
            >
          {/if}
        </div>
      {/if}
    {/snippet}
  </StepIntro>
  <div class="studio-editor">
    <aside class="studio-editor-tools">
      <div class="studio-dropzone" data-active={dropActive}>
        <span class="studio-panel-glyph"><Upload class="size-4" /></span>
        <div class="min-w-0 flex-1 text-left">
          <strong>Przeciągnij nagrania</strong>
          <span>Pliki lub foldery — nic nie zmieni się bez Twojej zgody.</span>
        </div>
        <div class="flex shrink-0 gap-1.5">
          <Button size="xs" variant="outline" onclick={addFiles} disabled={wizard.busy}>
            Pliki
          </Button>
          <Button size="xs" variant="outline" onclick={addFolder} disabled={wizard.busy}>
            <FolderOpen class="size-3" /> Folder
          </Button>
        </div>
      </div>

      {#if wizard.pendingPaths.length > 0}
        <div class="studio-panel">
          <div class="studio-panel-heading">
            <div class="min-w-0">
              <h3>Wybrane źródła</h3>
              <p class="studio-section-label">
                {countLabel(
                  wizard.pendingPaths.length,
                  "lokalizacja",
                  "lokalizacje",
                  "lokalizacji",
                )}
              </p>
            </div>
            <Button
              variant="ghost"
              size="xs"
              onclick={() => wizard.clearSources()}
              disabled={wizard.busy}
            >
              <X class="size-3" /> Wyczyść
            </Button>
          </div>
          <ul class="studio-source-list scrollbar-thin">
            {#each wizard.pendingPaths.slice(0, 5) as path (path)}
              <li class="font-mono" title={path}>
                <FolderOpen class="studio-dim size-3 shrink-0" />
                <span class="truncate">{path}</span>
              </li>
            {/each}
            {#if wizard.pendingPaths.length > 5}
              <li class="text-foreground-muted">
                …i {wizard.pendingPaths.length - 5}
                {plural(wizard.pendingPaths.length - 5, "kolejna", "kolejne", "kolejnych")}
              </li>
            {/if}
          </ul>
        </div>
      {/if}

      <AudioImportOptions {wizard} />

      <!-- Scan result + the action that actually costs time. Kept on screen
           while an import runs: the author approved those numbers a moment
           ago, and hiding them during a long conversion leaves nothing to
           check the running job against. -->
      {#if wizard.scanSummary}
        {@const s = wizard.scanSummary}
        <div class="studio-panel">
          <div class="studio-panel-heading">
            <div>
              <h3>
                {wizard.reprocessingPack ? "Wynik przetwarzania voicepacka" : "Wynik skanowania"}
              </h3>
              <p>
                {wizard.reprocessingPack
                  ? "Te klipy są już w paczce — import przetworzy je w miejscu."
                  : "Import uruchomisz osobno — najpierw sprawdź liczby."}
              </p>
            </div>
            <Button
              size="xs"
              variant="outline"
              onclick={() => wizard.scanSources(wizard.pendingPaths)}
              data-tooltip="Powtórz skanowanie tych samych źródeł"
            >
              <RefreshCcw class="size-3" /> Ponów
            </Button>
          </div>
          <div class="studio-panel-body flex flex-col gap-3">
            <dl class="studio-ro-list">
              <div class="studio-ro">
                <dt>Znaleziono</dt>
                <dd>{nf.format(s.scanned)}</dd>
              </div>
              <div class="studio-ro">
                <dt>Dopasowano</dt>
                <dd>{nf.format(s.matched)}</dd>
              </div>
              {#if s.already_current > 0}
                <div class="studio-ro">
                  <dt>Aktualne</dt>
                  <dd data-tone="success">{nf.format(s.already_current)}</dd>
                </div>
              {/if}
              <div class="studio-ro">
                <dt>{wizard.reprocessingPack ? "Do przetworzenia" : "Do importu"}</dt>
                <dd data-tone="accent">{nf.format(s.to_transcode)}</dd>
              </div>
              {#if s.overwrite_count > 0}
                <div class="studio-ro">
                  <dt>{wizard.reprocessingPack ? "Przetworzy" : "Nadpisze"}</dt>
                  <dd data-tone="destructive">{nf.format(s.overwrite_count)}</dd>
                </div>
              {/if}
            </dl>

            {#if wizard.reprocessingPack}
              <p class="studio-note">
                <strong>Przetwarzanie w miejscu.</strong> Źródłem są klipy już zapisane w paczce, więc
                import odtworzy je z tej samej ścieżki. Napisy bez nagrania możesz uzupełnić osobno,
                wskazując pliki źródłowe.
              </p>
            {/if}

            {#if s.unmatched_total > 0}
              <button
                type="button"
                class="studio-dataleaf studio-leaf-quiet"
                aria-pressed={showUnmatched}
                aria-label={`${nf.format(s.unmatched_total)} bez dopasowania`}
                onclick={() => (showUnmatched = !showUnmatched)}
              >
                <CircleAlert class="text-warning size-4 shrink-0" />
                <span class="min-w-0 flex-1">
                  <span class="studio-dataleaf-label text-warning"
                    >{nf.format(s.unmatched_total)} bez dopasowania</span
                  >
                  <span class="text-foreground-muted block text-sm"
                    >Nazwy nie odpowiadają identyfikatorom napisów</span
                  >
                </span>
                <ArrowRight class="text-foreground-muted size-3.5 shrink-0" />
              </button>
            {/if}

            <div class="flex flex-col gap-2">
              <Button
                class="w-full"
                onclick={startTranscode}
                disabled={s.to_transcode === 0 || s.problems.length > 0 || wizard.transcoding}
              >
                <AudioLines class="size-4" />
                {#if s.to_transcode === 0}
                  Audio jest aktualne
                {:else if wizard.reprocessingPack}
                  Przetwórz klipy · {nf.format(s.to_transcode)}
                {:else if s.overwrite_count > 0}
                  Importuj audio · {nf.format(s.to_transcode)} (nadpisze {nf.format(
                    s.overwrite_count,
                  )})
                {:else}
                  Importuj audio · {nf.format(s.to_transcode)}
                {/if}
              </Button>
              {#if wizard.reprocessingPack}
                <Button variant="ghost" onclick={() => wizard.clearSources()}>
                  <X class="size-3.5" /> Porzuć plan
                </Button>
              {/if}
            </div>
          </div>
        </div>
      {/if}

      {#if wizard.scanSummary && !wizard.busy}
        {#each wizard.scanSummary.problems as problem (problem)}
          <p class="studio-alert" data-tone="destructive" role="alert">
            {problem}
          </p>
        {/each}
      {/if}

      {#if wizard.lastTranscode && !wizard.busy}
        {@const t = wizard.lastTranscode}
        <div class="studio-panel">
          <div class="studio-panel-heading">
            <div>
              <h3>Ostatni import</h3>
              <p>Wynik zapisania klipów w folderze audio.</p>
            </div>
            {#if t.transcoded_failed > 0}
              <TriangleAlert class="text-warning size-4" />
            {:else}
              <CircleCheck class="text-success size-4" />
            {/if}
          </div>
          <div class="studio-panel-body flex flex-col gap-3">
            {#if t.transcoded_failed > 0}
              <p class="studio-alert" data-tone="warning" role="alert">
                <TriangleAlert class="mt-0.5 size-3.5 shrink-0" />
                <span>
                  Część plików nie została zaimportowana — napisy bez nagrania pokaże filtr
                  „Brakujące”. Szczegóły poniżej.
                </span>
              </p>
            {/if}
            <div class="studio-metrics">
              <div class="studio-metric" data-tone="success">
                <span class="studio-metric-value">{nf.format(t.transcoded_ok)}</span>
                <span class="studio-metric-label">Zaimportowane</span>
              </div>
              {#if t.transcoded_failed > 0}
                <div class="studio-metric" data-tone="destructive">
                  <span class="studio-metric-value">{nf.format(t.transcoded_failed)}</span>
                  <span class="studio-metric-label">Błędy</span>
                </div>
              {/if}
            </div>
            <p class="text-foreground-muted text-sm">
              Zaimportowano <span class="text-success">{nf.format(t.transcoded_ok)}</span
              >{#if t.transcoded_failed > 0}, <span class="text-destructive"
                  >{nf.format(t.transcoded_failed)}
                  {plural(t.transcoded_failed, "błąd", "błędy", "błędów")}</span
                >{/if}{#if timingSummary}, {timingSummary.totalSecs.toFixed(1)} s ({timingSummary.avgPerFile.toFixed(
                  3,
                )} s/plik){/if}.
            </p>
            {#if t.backup_dir}
              <p class="text-warning text-sm leading-relaxed">
                Poprzedni folder <code>audio/</code> zawierał pliki inne niż <code>.opus</code> i
                został przeniesiony do <code>{t.backup_dir}</code>.
              </p>
            {/if}
            {#if t.failures.length}
              <details class="border-destructive/40 rounded-lg border p-3 text-sm">
                <summary class="text-destructive cursor-pointer"
                  >Pliki, których nie udało się zaimportować</summary
                >
                <ul class="mt-2 max-h-32 overflow-auto">
                  {#each t.failures as failure (failure.id)}<li class="py-1">
                      <strong>{failure.id}</strong>: {failure.error}
                    </li>{/each}
                </ul>
              </details>
            {/if}
          </div>
        </div>
      {/if}

      {#if wizard.audioError}
        <div class="studio-alert" data-tone="destructive" role="alert">
          <CircleAlert class="mt-0.5 size-3.5 shrink-0" />
          <span>{wizard.audioError}</span>
        </div>
      {/if}
    </aside>
    <div class="studio-editor-content studio-panel">
      <!-- Import progress sits above the table (pen design): the band spans
           the full content width while the batch runs, and stays out of the
           rail where it competed with the scan numbers. -->
      {#if wizard.transcodeProgress}
        {@const p = wizard.transcodeProgress}
        {@const pct = p.total ? Math.round((p.done / p.total) * 100) : null}
        <div class="studio-progress-band" role="status" aria-live="polite">
          <div class="flex items-center justify-between text-sm font-medium tabular-nums">
            <span class="studio-progress-label"
              >Import audio: {nf.format(p.done)} / {nf.format(p.total)}{pct !== null
                ? ` (${pct}%)`
                : ""}</span
            >
          </div>
          <Progress value={pct ?? undefined} max={100} />
        </div>
      {:else if wizard.scanning}
        <div
          class="border-border flex shrink-0 items-center gap-2 border-b px-4 py-2.5 text-sm tabular-nums"
          role="status"
          aria-live="polite"
        >
          <span
            class="border-accent size-3.5 shrink-0 animate-spin rounded-full border-2 border-t-transparent"
          ></span>
          <span class="text-foreground-muted"
            >Skanowanie…{#if wizard.scanProgress}
              znaleziono {nf.format(wizard.scanProgress.scanned)}, dopasowano {nf.format(
                wizard.scanProgress.matched,
              )}
            {/if}</span
          >
          <Progress class="ml-auto w-40" indeterminate />
        </div>
      {/if}
      <div class="studio-panel-heading">
        <div class="studio-segmented" role="group" aria-label="Widok audio">
          <button
            type="button"
            aria-pressed={!showClips && !!wizard.scanSummary}
            disabled={!wizard.scanSummary}
            onclick={() => (showClips = false)}>Powiązania</button
          >
          <button
            type="button"
            aria-pressed={showClips || !wizard.scanSummary}
            aria-label={`Klipy w paczce ${wizard.clipIds.size}`}
            onclick={() => (showClips = true)}
            >Klipy w paczce
            <span class="studio-segmented-count">{nf.format(wizard.clipIds.size)}</span></button
          >
        </div>
        <!-- Coverage travels with the clip list it measures. It used to sit in
             a top bar over every stage, where it read as a project-wide score
             detached from the rows that produce it. -->
        {#if coveragePct !== null && rows.length > 0}
          <div class="studio-coverage" title="Udział napisów z nagraniem">
            <span class="studio-section-label">Pokrycie</span>
            <span
              class="studio-coverage-value"
              data-tone={coveragePct === 100 ? "success" : undefined}>{coveragePct}%</span
            >
            <span class="studio-meter" data-tone={coveragePct === 100 ? "success" : "accent"}>
              <span style="width: {coveragePct}%"></span>
            </span>
          </div>
        {/if}
      </div>
      <!-- Unmatched: opt-in, and bounded both by the backend's sample cap and by
       its own scroll area, so it can never grow the step. -->
      {#if showUnmatched && wizard.unmatched.length > 0}
        <div
          class="border-warning/30 bg-warning/5 flex shrink-0 flex-col gap-2 border-b border-border p-3"
        >
          <p class="text-foreground text-sm font-medium">
            Bez dopasowania: {nf.format(wizard.unmatchedTotal)}
            {#if wizard.unmatchedTotal > wizard.unmatched.length}
              — pokazano pierwszych {wizard.unmatched.length}. Zwykle oznacza to, że nazwy plików
              nie odpowiadają identyfikatorom napisów.
            {/if}
          </p>
          <div class="flex max-h-40 flex-col gap-1.5 overflow-y-auto pr-1">
            {#each wizard.unmatched as u, i (`${u.source}-${i}`)}
              <div class="flex items-center gap-2">
                <span
                  class="text-foreground-muted w-40 shrink-0 truncate font-mono text-sm"
                  title={u.source}
                >
                  {u.filename}
                </span>
                <input
                  aria-label={`ID napisu dla ${u.filename}`}
                  value={u.id ?? ""}
                  oninput={(e) => {
                    u.id = e.currentTarget.value;
                    unmatchedError = null;
                  }}
                  placeholder="ID napisu…"
                  aria-invalid={!!unmatchedError}
                  class="studio-input-sm flex-1 font-mono text-sm"
                />
                <Button
                  size="sm"
                  variant="outline"
                  onclick={() => importUnmatched(u, i)}
                  disabled={wizard.busy}
                >
                  Importuj
                </Button>
              </div>
            {/each}
          </div>
          {#if unmatchedError}
            <p class="text-destructive text-sm" role="alert">{unmatchedError}</p>
          {/if}
        </div>
      {/if}

      {#if wizard.scanSummary && !showClips}
        <AudioMappingPreview scan={wizard.scanSummary} />
      {:else if rows.length === 0}
        <div class="studio-placeholder shrink-0 p-6">Najpierw dodaj napisy w poprzednim kroku.</div>
      {:else if wizard.clipsReadFailed}
        <!-- The clip set is unknown, so every row would render "Brak nagrania"
             and the missing-clip filter would count every subtitle. Say that the
             read failed instead of presenting a false full-miss list. -->
        <div class="studio-empty">
          <CircleAlert class="text-destructive size-6" />
          <strong>Nie udało się odczytać klipów z voicepacka</strong>
          <p>
            Lista nagrań jest nieznana, więc nie pokazujemy powiązań — odśwież odczyt, aby zobaczyć
            stan voicepacka.
          </p>
          <Button variant="outline" size="sm" onclick={() => void wizard.loadClips()}>
            <RefreshCcw class="size-3.5" /> Spróbuj ponownie
          </Button>
        </div>
      {:else}
        <div class="studio-toolbar">
          <label class="studio-search">
            <Search class="size-3.5 shrink-0" />
            <input
              type="search"
              aria-label="Szukaj nagrania"
              placeholder="Szukaj po ID lub tekście…"
              bind:value={query}
            />
          </label>
          <button
            type="button"
            class="studio-filter"
            aria-pressed={missingOnly}
            onclick={() => (missingOnly = !missingOnly)}
            disabled={wizard.clipsReadFailed}
            >Brakujące <span>{nf.format(rows.length - matchedClipCount)}</span></button
          >
          {#if !query.trim() && !missingOnly}
            <JumpToLine count={rows.length} onJump={(index) => list?.scrollToIndex(index)} />
          {/if}
          <label class="text-foreground-muted flex items-center gap-1.5 text-sm">
            <span class="whitespace-nowrap">Język</span>
            <select bind:value={viewLanguage} aria-label="Język podglądu" class="studio-select">
              {#each SUBTITLE_LANGUAGES as lang (lang.value)}
                <option value={lang.value}>{lang.label}</option>
              {/each}
            </select>
          </label>
          <span class="studio-tail" aria-live="polite"
            >{countLabel(visibleRows.length, "wynik", "wyniki", "wyników")}</span
          >
        </div>
        {#if visibleRows.length === 0}
          <div class="studio-empty">
            <Search class="text-foreground-muted size-6" />
            <strong>Brak pasujących nagrań</strong>
            <p>Zmień wyszukiwanie lub wyłącz filtr brakujących klipów.</p>
            <Button
              size="sm"
              variant="outline"
              onclick={() => {
                query = "";
                missingOnly = false;
              }}>Wyczyść filtry</Button
            >
          </div>
        {:else}
          <div class="studio-table-heading studio-rows py-2">
            <span></span>
            <span class="studio-rows-id">Identyfikator</span>
            <span>Tekst napisu</span>
            <span class="text-right">Odsłuch</span>
          </div>
          <VirtualList
            bind:this={list}
            items={visibleRows}
            rowHeight={ROW_H}
            getKey={(row) => row.id}
            class="min-h-48 flex-1"
          >
            {#snippet row(row)}
              {@const has = wizard.clipIds.has(row.id)}
              {@const playing = wizard.previewingId === row.id}
              <div
                class="studio-data-row studio-rows border-border/60 h-full border-b"
                class:studio-row-playing={playing}
              >
                {#if has}
                  {#if playing}
                    <Volume2 class="studio-playing-glyph size-4" aria-label="Odtwarzanie" />
                  {:else}
                    <CircleCheck class="text-success size-4" aria-label="Nagranie gotowe" />
                  {/if}
                {:else}
                  <Circle class="text-foreground-muted size-4" aria-label="Brak nagrania" />
                {/if}
                <span
                  class="studio-rows-id text-foreground-muted truncate font-mono text-sm"
                  title={row.id}>{row.id}</span
                >
                <span class="text-foreground min-w-0 truncate text-sm" title={rowText(row)}
                  >{rowText(row)}</span
                >
                <span class="flex justify-end gap-0.5">
                  {#if has}
                    {#if playing}
                      <button
                        type="button"
                        onclick={stop}
                        class="studio-row-action studio-row-playing-btn"
                        aria-label="Zatrzymaj"
                        data-tooltip="Zatrzymaj odsłuch"
                      >
                        <Square class="size-4" />
                      </button>
                    {:else}
                      <button
                        type="button"
                        onclick={() => preview(row.id)}
                        class="studio-row-action"
                        aria-label="Odtwórz"
                        data-tooltip="Odsłuchaj klip"
                      >
                        <Play class="size-4" />
                      </button>
                    {/if}
                    <button
                      type="button"
                      disabled={wizard.busy}
                      onclick={() => (clipPendingRemoval = row.id)}
                      class="studio-row-action studio-row-action-destructive"
                      aria-label={`Usuń klip ${row.id}`}
                      data-tooltip="Usuń klip z voicepacka"
                    >
                      <Trash2 class="size-4" />
                    </button>
                  {/if}
                </span>
              </div>
            {/snippet}
          </VirtualList>
        {/if}
      {/if}
    </div>
  </div>

  <ConfirmDialog
    open={clipPendingRemoval !== null}
    onOpenChange={(v) => {
      if (!v) clipPendingRemoval = null;
    }}
    title="Usunąć nagranie?"
    description={`Klip ${clipPendingRemoval ?? ""} zostanie trwale usunięty z folderu audio. Napis pozostanie, ale straci nagranie.`}
    confirmLabel="Usuń klip"
    onConfirm={() => {
      const id = clipPendingRemoval;
      if (id) void wizard.removeClip(id);
      clipPendingRemoval = null;
    }}
  />
</section>
