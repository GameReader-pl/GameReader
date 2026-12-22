<script lang="ts">
  import { tick } from "svelte";
  import ArrowRight from "@lucide/svelte/icons/arrow-right";
  import Check from "@lucide/svelte/icons/check";
  import Expand from "@lucide/svelte/icons/expand";
  import FolderOpen from "@lucide/svelte/icons/folder-open";
  import ImagePlus from "@lucide/svelte/icons/image-plus";
  import Minimize2 from "@lucide/svelte/icons/minimize-2";
  import PanelRightClose from "@lucide/svelte/icons/panel-right-close";
  import PanelRightOpen from "@lucide/svelte/icons/panel-right-open";
  import Redo2 from "@lucide/svelte/icons/redo-2";
  import Save from "@lucide/svelte/icons/save";
  import Undo2 from "@lucide/svelte/icons/undo-2";
  import Upload from "@lucide/svelte/icons/upload";
  import { Button } from "#lib/components/ui/button/index.ts";
  import ActiveFrameBar from "./active-frame-bar.svelte";
  import SectionPages from "./section-pages.svelte";
  import MonitorCaptureButton from "./monitor-capture-button.svelte";
  import CanvasToolbar, { type CanvasLook } from "./canvas-toolbar.svelte";
  import { CanvasZoom } from "./canvas-zoom.svelte";
  import EditorInspector from "./editor-inspector.svelte";
  import EditorOcrReview from "./editor-ocr-review.svelte";
  import type { SectionId } from "./editor-sections";
  import EditorTestPanel from "./editor-test-panel.svelte";
  import { frameOutcome, readOutcome, type FrameOutcome } from "./frame-outcome";
  import FrameThumbnailStrip from "./frame-thumbnail-strip.svelte";
  import RoiCanvas from "./roi-canvas.svelte";
  import { mapSpecToFrameNormalized, stretchGeometry } from "./roi-geometry";
  import { MAX_FRAMES, type PresetEditorState } from "./preset-editor-state.svelte";

  type Props = {
    editor: PresetEditorState;
    title: string;
    /** What happens to the preset after saving. */
    saveHint: string;
    /** In a box smaller than the window, so full screen gets a label. */
    embedded?: boolean;
    saveError: string | null;
    /** There are changes that saving would keep. */
    dirty: boolean;
    /** The settings on screen are the ones last saved from this editor. */
    saved: boolean;
    showLoad: boolean;
    showExport: boolean;
    saving: boolean;
    loading: boolean;
    onSavePreset: () => void;
    onExportPreset: () => void;
    onLoadPreset: () => void;
    importingFrames: boolean;
    onImportFrames: () => void;
  };
  let {
    editor,
    title,
    saveHint,
    embedded = false,
    saveError,
    dirty,
    saved,
    showLoad,
    showExport,
    saving,
    loading,
    onSavePreset,
    onExportPreset,
    onLoadPreset,
    importingFrames,
    onImportFrames,
  }: Props = $props();

  const id = $props.id();
  const zoom = new CanvasZoom();
  // The section a repair or the author pointed at; every section stays open.
  let section = $state<SectionId>("area");
  let comparing = $state(false);
  let settingsOpen = $state(true);
  let testOpen = $state(false);
  /** The read of the active screenshot is shown in place of the settings. */
  let readOpen = $state(false);
  let fullScreen = $state(false);
  let panel: HTMLElement | undefined = $state();

  const frame = $derived(editor.activeFrame);
  const busy = $derived(saving || loading || importingFrames);
  const hasMask = $derived(editor.activeRoiPreset?.signal_detection != null);

  // Without any operation both sides of the comparison are the same picture,
  // and without a colour the mask has nothing to mark.
  const looks = $derived.by<CanvasLook[]>(() => {
    const available: CanvasLook[] = ["area"];
    if (editor.activeRoi?.pipeline.some((s) => s.enabled)) available.push("compare");
    if (editor.activeRoi?.signal_detection?.signals?.length) available.push("mask");
    return available;
  });
  const look = $derived.by<CanvasLook>(() => {
    if (comparing && looks.includes("compare")) return "compare";
    return editor.showSignalMask && looks.includes("mask") ? "mask" : "area";
  });

  function setLook(next: CanvasLook) {
    comparing = next === "compare";
    editor.setShowSignalMask(next === "mask");
  }

  const outcomes = $derived.by<Record<string, FrameOutcome>>(() => {
    if (!editor.verifyResults || editor.verifyStale || editor.verifyingAll) return {};
    return Object.fromEntries(
      editor.verifyResults.map((result) => [
        result.frameId,
        frameOutcome(result, editor.frameLabels[result.frameId], hasMask),
      ]),
    );
  });
  const tally = $derived.by(() => {
    const values = Object.values(outcomes);
    return {
      ok: values.filter((o) => o.tone === "ok").length,
      problem: values.filter((o) => o.tone === "problem").length,
    };
  });

  // The verdict of the read beside the screenshot, once the author said
  // whether the screenshot has a subtitle.
  const label = $derived(frame ? editor.frameLabels[frame.id] : undefined);
  const verdict = $derived(
    editor.ocrResult && label && !editor.ocrLoading
      ? readOutcome(editor.ocrResult, label, hasMask)
      : null,
  );

  $effect(() => editor.recordHistory());

  /** A sample, and a look at one operation, end with the controls they belong to. */
  function leaveControls() {
    editor.cancelSignalSampling();
    if (editor.previewUpToIndex !== null) editor.setPreviewUpTo(null);
  }

  function pointAt(next: SectionId | null) {
    if (next === null) return;
    if (next !== section) leaveControls();
    section = next;
    comparing = next === "image";
  }

  /**
   * Shows the settings that fix a problem, from the read, its verdict or the
   * test. `control` names a `data-repair-target` inside the section: it is
   * brought into view and its first button focused, so the fix is not left to find.
   */
  async function repair(target: SectionId, control?: string) {
    testOpen = false;
    readOpen = false;
    settingsOpen = true;
    pointAt(target);
    await tick();
    const column = panel?.querySelector<HTMLElement>(`[data-section-column="${target}"]`);
    if (!column) return;
    column.scrollIntoView?.({ block: "nearest", inline: "nearest" });
    const body = column.querySelector<HTMLElement>("[data-section-body]");
    const block = control
      ? column.querySelector<HTMLElement>(`[data-repair-target="${control}"]`)
      : null;
    if (block && body) {
      const offset = block.getBoundingClientRect().top - body.getBoundingClientRect().top;
      if (offset < 0 || offset > body.clientHeight / 2) body.scrollTop += offset;
      const focusable = block.matches("button") ? block : block.querySelector("button");
      focusable?.focus({ preventScroll: true });
      return;
    }
    // Otherwise the page's tab in the pages bar: it names what changed.
    document
      .querySelector<HTMLElement>(`nav [data-section="${target}"]`)
      ?.focus({ preventScroll: true });
  }

  function showArea() {
    const roi = editor.activeRoiPreset;
    if (!roi || !frame) return;
    zoom.showRect(
      mapSpecToFrameNormalized(
        roi.rect,
        roi.geometry ?? stretchGeometry(),
        frame.width,
        frame.height,
      ),
    );
  }

  /** Text fields keep their own undo, and an open dialog owns the keyboard. */
  function handlesKeys(target: EventTarget | null): boolean {
    // Checked by shape, not `instanceof Element`: a node from another realm
    // (an iframe, or a test's VM context) fails `instanceof` and its Ctrl+Z
    // would undo an editor step instead of the field's own text.
    if (!target || !("closest" in target)) return false;
    return (target as Element).closest("input:not([type=radio]), textarea, [role=dialog]") !== null;
  }

  function onKeydown(event: KeyboardEvent) {
    const key = event.key.toLowerCase();
    if ((event.ctrlKey || event.metaKey) && !event.altKey && (key === "z" || key === "y")) {
      if (event.defaultPrevented || handlesKeys(event.target)) return;
      event.preventDefault();
      if (key === "y" || event.shiftKey) editor.redo();
      else editor.undo();
      return;
    }
    // The sampler handles its own Escape first; do not close on that press.
    if (event.key !== "Escape" || !fullScreen) return;
    if (editor.signalSampling || event.defaultPrevented) return;
    fullScreen = false;
  }
</script>

<svelte:window onkeydown={onKeydown} />

<div
  class="bg-background text-foreground @container flex w-full flex-col overflow-hidden {fullScreen
    ? 'fixed inset-0 z-50'
    : 'h-full'}"
>
  <h1 class="sr-only">{title}</h1>
  <header
    class="border-border flex shrink-0 flex-wrap items-center justify-between gap-x-3 gap-y-1 border-b px-3 py-1 min-h-11"
  >
    <div class="flex items-center gap-2">
      <div class="flex items-center gap-0.5">
        <Button
          variant="ghost"
          size="icon-sm"
          aria-label="Cofnij"
          data-tooltip="Cofnij zmianę ustawień (Ctrl+Z)"
          disabled={!editor.history.canUndo}
          onclick={() => editor.undo()}
        >
          <Undo2 />
        </Button>
        <Button
          variant="ghost"
          size="icon-sm"
          aria-label="Ponów"
          data-tooltip="Ponów zmianę (Ctrl+Y)"
          disabled={!editor.history.canRedo}
          onclick={() => editor.redo()}
        >
          <Redo2 />
        </Button>
      </div>
      {#if frame}
        <div class="bg-border h-5 w-px" aria-hidden="true"></div>
        <CanvasToolbar
          {zoom}
          {look}
          {looks}
          canShowArea={editor.activeRoiPreset !== null}
          onLook={setLook}
          onShowArea={showArea}
        />
        <div class="bg-border h-5 w-px" aria-hidden="true"></div>
        <ActiveFrameBar {editor} />
        <MonitorCaptureButton {editor} disabled={busy} size="xs" />
      {/if}
    </div>
    <div class="ml-auto flex shrink-0 items-center gap-1">
      {#if showExport}
        <Button
          variant="ghost"
          size="sm"
          aria-label="Eksportuj"
          data-tooltip="Eksportuj do pliku preset.json"
          onclick={onExportPreset}
          disabled={busy}
        >
          <Upload />
          <span class="hidden @min-[62rem]:inline">Eksportuj</span>
        </Button>
      {/if}
      {#if showLoad}
        <Button
          variant="ghost"
          size="sm"
          aria-label="Wczytaj preset"
          aria-busy={loading}
          data-tooltip="Wczytaj plik preset.json"
          onclick={onLoadPreset}
          disabled={busy}
        >
          <FolderOpen />
          <span class="hidden @min-[56rem]:inline"
            >{loading ? "Wczytywanie…" : "Wczytaj preset"}</span
          >
        </Button>
      {/if}
      <Button
        variant={dirty ? "default" : "outline"}
        size="sm"
        data-tooltip={saveHint}
        onclick={onSavePreset}
        disabled={busy}
      >
        {#if saved && !saving}<Check class="text-success" />{:else}<Save />{/if}
        {saving ? "Zapisywanie…" : saved ? "Zapisano" : "Zapisz preset"}
      </Button>
      <Button
        variant="ghost"
        size="icon-sm"
        aria-label={settingsOpen ? "Ukryj ustawienia" : "Pokaż ustawienia"}
        aria-controls="{id}-settings"
        aria-expanded={settingsOpen}
        class="aria-expanded:bg-transparent"
        data-tooltip={settingsOpen
          ? "Ukryj ustawienia, aby powiększyć zrzut"
          : "Pokaż panel ustawień"}
        onclick={() => (settingsOpen = !settingsOpen)}
      >
        {#if settingsOpen}<PanelRightClose />{:else}<PanelRightOpen />{/if}
      </Button>
      <Button
        variant={embedded && !fullScreen ? "outline" : "ghost"}
        size={embedded && !fullScreen ? "sm" : "icon-sm"}
        aria-label={fullScreen ? "Zamknij pełny ekran" : "Pełny ekran"}
        data-tooltip={fullScreen ? "Zamknij pełny ekran (Esc)" : "Pełny ekran"}
        onclick={() => (fullScreen = !fullScreen)}
      >
        {#if fullScreen}<Minimize2 />{:else}<Expand />{#if embedded}Pełny ekran{/if}{/if}
      </Button>
    </div>
  </header>

  {#if saveError}
    <p class="border-border text-destructive shrink-0 border-b px-4 py-2 text-sm" role="alert">
      {saveError}
    </p>
  {/if}

  <div
    class="flex min-h-0 flex-1 flex-col overflow-y-auto @min-[52rem]:flex-row @min-[52rem]:overflow-hidden"
  >
    <!-- The viewer: the screenshot, and below it the author's answer. -->
    <section
      class="flex min-h-[22rem] min-w-0 flex-1 flex-col bg-[var(--chrome)]"
      aria-label="Zrzut z gry"
    >
      {#if frame}
        <div class="relative min-h-[8rem] flex-1">
          <RoiCanvas
            imageBase64={frame.base64}
            imageWidth={frame.width}
            imageHeight={frame.height}
            rois={editor.roisForCanvas}
            activeRoiIdx={editor.activeRoiIdx}
            beforeAfter={editor.visualBeforeAfter}
            mode={look === "compare" ? "preprocessing" : "roi"}
            drawInside={editor.areaUnplaced}
            showBands={section === "filters"}
            sampling={editor.signalSampling}
            matchPreview={editor.matchPreview}
            signalMask={look === "mask" ? (editor.activeRoiPreset?.signal_detection ?? null) : null}
            {zoom}
            onSignalSample={(token, color, fit) => editor.applySignalSample(token, color, fit)}
            onCancelSignalSampling={() => editor.cancelSignalSampling()}
            onRoiRectChange={(idx, rect) => editor.updateRoiRect(idx, rect)}
            onSelectRoi={(idx) => editor.selectRoi(idx)}
          />
        </div>
        {#if editor.visualError}
          <p class="text-destructive px-3 py-2 text-sm" role="alert">
            Nie udało się przygotować podglądu. {editor.visualError}
          </p>
        {/if}
      {:else}
        <div class="grid flex-1 place-items-center p-6">
          <div class="grid max-w-[26rem] justify-items-center gap-4 text-center">
            <!-- A schematic game screen: the subtitle sits inside the frame. -->
            <div
              class="border-border-strong bg-surface relative aspect-video w-36 overflow-hidden rounded-md border"
              aria-hidden="true"
            >
              <div
                class="border-accent bg-accent-soft absolute inset-x-[14%] bottom-[9%] grid h-[30%] place-content-center justify-items-center gap-1.5 rounded-sm border-2"
              >
                <span class="bg-foreground h-1 w-28 rounded-full"></span>
                <span class="bg-foreground h-1 w-16 rounded-full"></span>
              </div>
            </div>
            <p class="text-foreground-muted text-sm text-balance">
              Wczytaj kilka zrzutów całego ekranu gry, z napisem i bez napisu. Narysujesz na nich
              ramkę i od razu sprawdzisz odczyt. Preset zapisuje ustawienia, bez obrazów.
            </p>
            <div class="flex flex-wrap items-start justify-center gap-2">
              <Button
                size="lg"
                onclick={onImportFrames}
                disabled={busy}
                aria-busy={importingFrames}
              >
                <ImagePlus />
                {importingFrames ? "Wczytywanie zrzutów…" : "Wczytaj zrzuty z gry"}
              </Button>
              <MonitorCaptureButton {editor} disabled={busy} size="lg" />
            </div>
            <p class="text-foreground-muted text-xs">
              Pliki PNG, JPG, WebP lub BMP, albo zrzut ekranu z otwartej gry.
            </p>
            <ActiveFrameBar {editor} />
          </div>
        </div>
      {/if}
    </section>

    <!-- The inspector: one page of settings, or the test. -->
    <aside
      id="{id}-settings"
      class="border-border bg-card min-h-[24rem] min-w-0 flex-col border-t @min-[52rem]:min-h-0 @min-[52rem]:w-[clamp(20rem,30%,26rem)] @min-[52rem]:border-t-0 @min-[52rem]:border-l {settingsOpen
        ? 'flex'
        : 'hidden'}"
      aria-label="Ustawienia obszaru"
      bind:this={panel}
    >
      {#if readOpen && frame}
        <!-- What the active screenshot reads: a page of the inspector. -->
        <section class="flex min-h-0 flex-1 flex-col" aria-label="Odczyt zrzutu">
          {#if verdict && verdict.tone !== "neutral"}
            {@const fix = verdict.repair}
            <div
              class="border-border grid shrink-0 gap-2 border-b px-4 py-2.5"
              role="status"
              data-testid="read-verdict"
            >
              <!-- A lamp and a word, never a tinted card. -->
              <p class="flex items-center gap-2 text-[0.8125rem] font-semibold">
                <span
                  class="size-2 shrink-0 rounded-full {verdict.tone === 'ok'
                    ? 'bg-success'
                    : 'bg-destructive'}"
                  aria-hidden="true"
                ></span>
                {verdict.text}
              </p>
              {#if fix}
                <Button
                  size="xs"
                  class="justify-self-start"
                  onclick={() => void repair(fix.section)}
                >
                  {fix.label}
                  <ArrowRight />
                </Button>
              {/if}
            </div>
          {/if}
          <div class="min-h-0 flex-1 overflow-y-auto pt-1">
            <EditorOcrReview
              {editor}
              {section}
              showRepair={!verdict?.repair}
              onSection={(target) => void repair(target)}
            />
          </div>
        </section>
      {/if}
      {#if testOpen}
        <!-- The test is a page of the inspector, like the settings. -->
        <div class="flex min-h-0 flex-1 flex-col">
          <header class="border-border shrink-0 border-b px-4 pt-3 pb-2.5">
            <h2 class="text-sm font-semibold">Test zrzutów</h2>
            <p class="text-foreground-muted text-xs">
              Czyta każdy zrzut i porównuje wynik z Twoją odpowiedzią.
            </p>
          </header>
          <div
            class="min-h-0 flex-1 overflow-y-auto px-4 pt-3 pb-6 text-[0.8125rem] [&_.text-sm]:text-[0.8125rem]"
          >
            <EditorTestPanel
              {editor}
              onSection={(target, control) => void repair(target, control)}
              onAddShots={onImportFrames}
            />
            {#if saveHint}
              <p class="text-foreground-subtle mt-4 text-xs">{saveHint}</p>
            {/if}
          </div>
        </div>
      {/if}
      <div class="min-h-0 flex-1 {testOpen || (readOpen && frame) ? 'hidden' : ''}">
        <EditorInspector
          {editor}
          single
          showMask={look === "mask"}
          onShowMask={(show) => setLook(show ? "mask" : "area")}
          {section}
          onSection={pointAt}
          onImageEdit={() => (comparing = true)}
        />
      </div>
    </aside>
  </div>

  {#if frame}
    <div class="border-border bg-card flex shrink-0 border-t">
      <div class="min-w-0 flex-1 py-1 pr-3 pl-2">
        <FrameThumbnailStrip
          frames={editor.frames}
          activeFrameId={editor.activeFrameId}
          labels={editor.frameLabels}
          {outcomes}
          addDisabled={busy || editor.frames.length >= MAX_FRAMES}
          onSelectFrame={(frameId) => editor.setActiveFrame(frameId)}
          onAddFrames={onImportFrames}
        />
      </div>
    </div>
  {/if}
  <SectionPages
    {editor}
    {section}
    problem={verdict?.repair ?? null}
    {tally}
    testing={testOpen}
    reading={readOpen}
    {verdict}
    canRead={frame !== null}
    onSection={(next) => {
      settingsOpen = true;
      testOpen = false;
      readOpen = false;
      pointAt(next);
    }}
    onTest={() => {
      settingsOpen = true;
      readOpen = false;
      testOpen = true;
    }}
    onRead={() => {
      settingsOpen = true;
      testOpen = false;
      readOpen = true;
    }}
  />
</div>
