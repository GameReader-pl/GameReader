<script lang="ts">
  import ArrowLeft from "@lucide/svelte/icons/arrow-left";
  import Code2 from "@lucide/svelte/icons/code-2";
  import ListFilter from "@lucide/svelte/icons/list-filter";
  import LoaderCircle from "@lucide/svelte/icons/loader-circle";
  import Send from "@lucide/svelte/icons/send";
  import Square from "@lucide/svelte/icons/square";
  import TriangleAlert from "@lucide/svelte/icons/triangle-alert";
  import { commands, type SessionStatus } from "#lib/bindings.ts";
  import LogViewer, { type SessionLogFilters } from "#lib/components/session-log/log-viewer.svelte";
  import { Button } from "#lib/components/ui/button/index.ts";
  import { Input } from "#lib/components/ui/input/index.ts";
  import { Popover } from "#lib/components/ui/popover/index.ts";
  import { Switch } from "#lib/components/ui/switch/index.ts";
  import { sessionStore } from "#lib/stores/session.svelte.ts";
  import { tick } from "svelte";
  import OverlayRuntimeNotice from "./overlay-runtime-notice.svelte";

  type Props = {
    status: SessionStatus;
    devMode?: boolean;
    onBack?: () => void;
    onSelectMonitorSource?: () => void | Promise<void>;
  };

  let { status, devMode = false, onBack, onSelectMonitorSource }: Props = $props();
  let heading = $state<HTMLHeadingElement>();
  let testText = $state("");
  let emitting = $state(false);
  let stopping = $state(false);
  let stopError = $state<string | null>(null);
  let testError = $state<string | null>(null);
  let filters = $state<SessionLogFilters>({
    playedOnly: false,
    problemsOnly: false,
    showVerbose: false,
  });
  type Popup = "developer" | "filters";
  let popup = $state<Popup | null>(null);
  let developerButton = $state<HTMLButtonElement | null>(null);
  let filterButton = $state<HTMLButtonElement | null>(null);
  let popupBody = $state<HTMLDivElement>();
  const isFiltering = $derived(filters.playedOnly || filters.problemsOnly || filters.showVerbose);

  const isActive = $derived(
    status === "LoadingVoicePack" || status === "InitializingAudio" || status === "Listening",
  );
  const statusLabel = $derived.by(() => {
    switch (status) {
      case "LoadingVoicePack":
        return "Ładowanie voicepacka…";
      case "InitializingAudio":
        return "Inicjalizacja audio…";
      case "Listening":
        return "Nasłuchiwanie";
      default:
        return typeof status === "string" ? "Zakończona" : `Błąd: ${status.Failed.reason}`;
    }
  });
  const sourceLabel = $derived(
    sessionStore.source === "Ocr" ? "OCR" : sessionStore.source === "Hook" ? "HOOK" : null,
  );

  $effect(() => {
    if (onBack) heading?.focus();
  });

  $effect(() => {
    if (popup === "developer" && (!devMode || onBack)) popup = null;
  });

  function closePopup() {
    const anchor = popup === "developer" ? developerButton : filterButton;
    if (popupBody?.contains(document.activeElement)) anchor?.focus({ preventScroll: true });
    popup = null;
  }

  async function togglePopup(next: Popup) {
    if (popup === next) {
      closePopup();
      return;
    }
    popup = next;
    await tick();
    popupBody?.querySelector<HTMLElement>("input, button")?.focus({ preventScroll: true });
  }

  async function stop() {
    if (stopping) return;
    stopping = true;
    stopError = null;
    try {
      await commands.stopSession();
    } catch (error) {
      stopError = String(error);
    } finally {
      stopping = false;
    }
  }

  async function emitTest(event: SubmitEvent) {
    event.preventDefault();
    const text = testText.trim();
    if (!text || emitting || !isActive) return;
    emitting = true;
    testError = null;
    try {
      await commands.devEmitSubtitle(text);
      if (testText.trim() === text) testText = "";
    } catch (error) {
      testError = String(error);
    } finally {
      emitting = false;
    }
  }
</script>

<div class="flex min-h-0 flex-1 flex-col gap-2.5 px-4 py-3 sm:px-6">
  <header class="flex shrink-0 items-center justify-between gap-3">
    <div class="min-w-0">
      <h1
        bind:this={heading}
        tabindex="-1"
        class="text-foreground truncate text-lg font-semibold tracking-tight"
        title={sessionStore.voicePackName ?? undefined}
      >
        {onBack ? "Ostatnia sesja" : (sessionStore.voicePackName ?? "Sesja aktywna")}
      </h1>
      <div class="text-foreground-muted flex flex-wrap items-baseline gap-x-2 gap-y-0.5 text-xs">
        {#if onBack && sessionStore.voicePackName}
          <span>{sessionStore.voicePackName}</span>
        {:else if !onBack}
          <span role="status" class="inline-flex items-center gap-1.5 font-medium">
            <span
              class="size-1.5 rounded-full"
              class:bg-success={isActive}
              class:bg-foreground-muted={!isActive}
              aria-hidden="true"
            ></span>
            {statusLabel}
          </span>
        {/if}
        {#if sourceLabel}
          <span><span class="sr-only">Tryb wykrywania napisów: </span>{sourceLabel}</span>
        {/if}
        {#if sessionStore.captureLabel}
          <span class="truncate" title={sessionStore.captureLabel}>{sessionStore.captureLabel}</span
          >
        {/if}
      </div>
    </div>

    <div class="flex shrink-0 items-center gap-1.5">
      {#if devMode && !onBack}
        <Button
          bind:ref={developerButton}
          variant="ghost"
          size="icon"
          aria-label="Tryb deweloperski"
          aria-haspopup="dialog"
          aria-expanded={popup === "developer"}
          data-tooltip="Tryb deweloperski"
          onclick={() => void togglePopup("developer")}
        >
          <Code2 aria-hidden="true" />
        </Button>
      {/if}
      <Button
        bind:ref={filterButton}
        variant={isFiltering ? "secondary" : "ghost"}
        size="icon"
        aria-label="Filtry dziennika"
        aria-haspopup="dialog"
        aria-expanded={popup === "filters"}
        data-tooltip="Filtry dziennika"
        onclick={() => void togglePopup("filters")}
      >
        <ListFilter aria-hidden="true" />
      </Button>
      {#if onBack}
        <Button variant="outline" onclick={onBack}>
          <ArrowLeft aria-hidden="true" />
          Wróć do ustawień sesji
        </Button>
      {:else}
        <Button variant="destructive" onclick={stop} disabled={stopping} aria-busy={stopping}>
          {#if stopping}
            <LoaderCircle class="animate-spin" aria-hidden="true" />
            Zatrzymywanie…
          {:else}
            <Square aria-hidden="true" />
            Zatrzymaj
          {/if}
        </Button>
      {/if}
    </div>
  </header>

  <Popover
    open={popup !== null}
    anchor={popup === "developer" ? developerButton : filterButton}
    placement="bottom-end"
    ariaLabel={popup === "developer" ? "Tryb deweloperski" : "Filtry dziennika"}
    onClose={closePopup}
    class="w-80 max-w-[calc(100vw-1rem)] p-3"
  >
    <div bind:this={popupBody}>
      {#if popup === "developer"}
        <form class="grid gap-2" onsubmit={emitTest}>
          <label for="session-test-subtitle" class="text-foreground text-sm font-medium">
            Napis testowy
          </label>
          <div class="flex items-center gap-2">
            <Input
              id="session-test-subtitle"
              size="sm"
              class="min-w-0 flex-1"
              value={testText}
              oninput={(event) => (testText = event.currentTarget.value)}
              disabled={!isActive}
            />
            <Button
              type="submit"
              variant="secondary"
              size="sm"
              disabled={!isActive || !testText.trim() || emitting}
            >
              <Send aria-hidden="true" />
              {emitting ? "Wysyłanie…" : "Wyślij napis"}
            </Button>
          </div>
          {#if testError}
            <p role="alert" class="text-destructive text-xs">
              Nie udało się wysłać napisu. {testError}
            </p>
          {/if}
        </form>
      {:else}
        <fieldset class="text-foreground grid gap-2 text-sm">
          <legend class="mb-1.5 font-semibold">Napisy</legend>
          <label class="flex items-center justify-between gap-3">
            Tylko odtworzone
            <Switch bind:checked={filters.playedOnly} aria-label="Tylko odtworzone" />
          </label>
        </fieldset>
        <fieldset class="text-foreground mt-3 grid gap-2 text-sm">
          <legend class="mb-1.5 font-semibold">Zdarzenia</legend>
          <label class="flex items-center justify-between gap-3">
            Tylko problemy
            <Switch bind:checked={filters.problemsOnly} aria-label="Tylko problemy" />
          </label>
          <label class="flex items-center justify-between gap-3">
            Szczegóły techniczne
            <Switch bind:checked={filters.showVerbose} aria-label="Szczegóły techniczne" />
          </label>
        </fieldset>
      {/if}
    </div>
  </Popover>

  {#if !onBack}
    {#if stopError}
      <p role="alert" class="text-destructive flex shrink-0 items-start gap-2 text-sm">
        <TriangleAlert class="mt-0.5 size-4 shrink-0" aria-hidden="true" />
        <span>Nie udało się zatrzymać sesji. {stopError}</span>
      </p>
    {/if}
    {#if sessionStore.providerError}
      <p role="alert" class="text-destructive flex shrink-0 items-start gap-2 text-sm">
        <TriangleAlert class="mt-0.5 size-4 shrink-0" aria-hidden="true" />
        <span>Błąd sesji. {sessionStore.providerError}</span>
      </p>
    {/if}
    <OverlayRuntimeNotice activeSession={true} {onSelectMonitorSource} />
  {/if}

  <LogViewer
    lines={sessionStore.lines}
    sessionId={sessionStore.sessionId}
    logPath={sessionStore.logPath}
    ended={sessionStore.ended}
    loading={sessionStore.logLoading}
    readFailed={sessionStore.logError}
    {filters}
    onRetry={() => void sessionStore.reloadLog()}
  />
</div>
