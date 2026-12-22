<script module lang="ts">
  export type SessionLogFilters = {
    playedOnly: boolean;
    problemsOnly: boolean;
    showVerbose: boolean;
  };
</script>

<script lang="ts">
  import { tick, untrack } from "svelte";
  import ArrowDown from "@lucide/svelte/icons/arrow-down";
  import Captions from "@lucide/svelte/icons/captions";
  import ListTree from "@lucide/svelte/icons/list-tree";
  import Search from "@lucide/svelte/icons/search";
  import TriangleAlert from "@lucide/svelte/icons/triangle-alert";
  import { Button } from "#lib/components/ui/button/index.ts";
  import { Input } from "#lib/components/ui/input/index.ts";
  import type { LogLine } from "#lib/bindings.ts";
  import { cn } from "#lib/utils.ts";
  import EventList from "./event-list.svelte";
  import LogFileActions from "./log-file-actions.svelte";
  import TranscriptList from "./transcript-list.svelte";
  import { fieldEntries, isProblem, isVerbose, stableKeys } from "./log-format";
  import { buildTranscript, matchesQuery } from "./transcript";

  type Props = {
    lines: LogLine[];
    sessionId: string | null;
    logPath: string | null;
    ended: boolean;
    loading?: boolean;
    readFailed?: boolean;
    filters?: SessionLogFilters;
    onRetry?: () => void;
  };

  let {
    lines,
    sessionId,
    logPath,
    ended,
    loading = false,
    readFailed = false,
    filters = { playedOnly: false, problemsOnly: false, showVerbose: false },
    onRetry,
  }: Props = $props();

  type Tab = "transcript" | "events";
  const instanceId = $props.id();
  const panelId = `${instanceId}-panel`;
  const FOLLOW_SLACK_PX = 32;

  let tab = $state<Tab>("transcript");
  let query = $state("");
  let tabList = $state<HTMLDivElement>();
  let body = $state<HTMLDivElement>();
  let following = $state(true);
  let unseen = $state(0);

  const keys = $derived(stableKeys(lines));
  const transcript = $derived(buildTranscript(lines, keys));
  const searchQuery = $derived(query.trim());
  const playedCount = $derived(transcript.filter((entry) => entry.played !== null).length);
  const visibleTranscript = $derived(
    transcript.filter(
      (entry) =>
        (!filters.playedOnly || entry.played !== null) &&
        (!searchQuery || matchesQuery([entry.detected, entry.played, entry.roi], searchQuery)),
    ),
  );
  const problemCount = $derived(lines.filter((line) => isProblem(line.level)).length);
  const visibleEvents = $derived(
    lines.flatMap((line, index) =>
      (filters.showVerbose || !isVerbose(line.level)) &&
      (!filters.problemsOnly || isProblem(line.level)) &&
      (!searchQuery ||
        matchesQuery(
          [line.message, line.target, ...fieldEntries(line.fields).map(([, value]) => value)],
          searchQuery,
        ))
        ? [{ key: keys[index], line }]
        : [],
    ),
  );
  const visibleRows = $derived(tab === "transcript" ? visibleTranscript : visibleEvents);

  let previousKeys = new Set<string>();
  let previousFilters = "";
  $effect(() => {
    const selection = JSON.stringify([
      tab,
      query,
      filters.playedOnly,
      filters.problemsOnly,
      filters.showVerbose,
    ]);
    // Depend on rows as well as keys: a typewriter reading can grow in place.
    const rows = visibleRows;
    untrack(() => {
      if (selection !== previousFilters) unseen = 0;
      else if (!following) unseen += rows.filter(({ key }) => !previousKeys.has(key)).length;
      previousFilters = selection;
      previousKeys = new Set(rows.map(({ key }) => key));
      if (following) void scrollToBottom();
    });
  });

  async function scrollToBottom() {
    await tick();
    if (body && following) body.scrollTop = body.scrollHeight;
  }

  function onScroll() {
    if (!body) return;
    following = body.scrollHeight - body.scrollTop - body.clientHeight <= FOLLOW_SLACK_PX;
    if (following) unseen = 0;
  }

  function jumpToLatest() {
    following = true;
    unseen = 0;
    void scrollToBottom();
  }

  function selectTab(next: Tab) {
    if (next === tab) return;
    tab = next;
    jumpToLatest();
  }

  function onTabKeydown(event: KeyboardEvent) {
    if (event.key !== "ArrowLeft" && event.key !== "ArrowRight") return;
    const next = tab === "transcript" ? "events" : "transcript";
    event.preventDefault();
    selectTab(next);
    tabList?.querySelector<HTMLButtonElement>(`[data-log-tab="${next}"]`)?.focus();
  }
</script>

{#snippet tabButton(id: Tab, label: string, Icon: typeof Captions, count: number, total: number)}
  <button
    type="button"
    role="tab"
    id={`${instanceId}-${id}`}
    data-log-tab={id}
    data-tooltip={id === "transcript" ? "Odtworzone / wszystkie napisy" : undefined}
    aria-selected={tab === id}
    aria-controls={panelId}
    tabindex={tab === id ? 0 : -1}
    class={cn(
      "focus-visible:ring-ring/50 relative inline-flex min-h-9 items-center gap-1.5 rounded-sm px-1 text-[0.8125rem] font-semibold whitespace-nowrap outline-none focus-visible:ring-2",
      tab === id ? "text-foreground" : "text-foreground-muted hover:text-foreground",
    )}
    onclick={() => selectTab(id)}
    onkeydown={onTabKeydown}
  >
    <Icon class="size-3.5" aria-hidden="true" />
    {label}
    <span class="text-foreground-muted text-xs font-medium tabular-nums">
      {#if id === "transcript"}
        <span aria-hidden="true">{count}/{total}</span>
        <span class="sr-only">Odtworzone: {count} z {total}</span>
      {:else}
        {count === total ? total : `${count}/${total}`}
      {/if}
    </span>
    {#if id === "events" && problemCount > 0}
      <span class="text-warning inline-flex items-center gap-1 text-xs tabular-nums">
        <TriangleAlert class="size-3.5" aria-hidden="true" />
        <span class="sr-only">Ostrzeżenia i błędy: {problemCount}</span>
        <span aria-hidden="true">{problemCount}</span>
      </span>
    {/if}
    <span
      class={cn("bg-accent absolute inset-x-0 bottom-0 h-0.5", tab !== id && "hidden")}
      aria-hidden="true"
    ></span>
  </button>
{/snippet}

<section class="bg-card border-border flex min-h-0 flex-1 flex-col rounded-lg border">
  <header
    class="border-border flex shrink-0 flex-wrap items-center gap-x-4 gap-y-1.5 border-b px-3 py-1"
  >
    <div
      bind:this={tabList}
      class="flex items-center gap-3"
      role="tablist"
      aria-label="Dziennik sesji"
    >
      {@render tabButton("transcript", "Napisy", Captions, playedCount, transcript.length)}
      {@render tabButton("events", "Zdarzenia", ListTree, visibleEvents.length, lines.length)}
    </div>

    {#if tab === "events" && (filters.problemsOnly || filters.showVerbose)}
      <span class="bg-secondary text-secondary-foreground rounded px-2 py-1 text-xs font-medium">
        {filters.problemsOnly ? "Tylko problemy" : "Szczegóły techniczne"}
      </span>
    {/if}

    <div class="ml-auto flex flex-wrap items-center justify-end gap-x-2 gap-y-1.5">
      <div class="relative w-48 max-w-full">
        <Search
          class="text-foreground-muted pointer-events-none absolute top-1/2 left-2.5 size-3.5 -translate-y-1/2"
        />
        <Input
          size="sm"
          type="search"
          class="pl-8"
          placeholder={tab === "transcript" ? "Szukaj w napisach" : "Szukaj w zdarzeniach"}
          aria-label="Szukaj w logu sesji"
          value={query}
          oninput={(event) => (query = event.currentTarget.value)}
        />
      </div>
      {#if sessionId}
        <LogFileActions {sessionId} {logPath} />
      {/if}
    </div>
  </header>

  {#if readFailed}
    <div
      class="border-border flex shrink-0 flex-wrap items-center justify-between gap-2 border-b px-3 py-1.5"
    >
      <p role="status" class="text-destructive flex items-center gap-2 text-sm">
        <TriangleAlert class="size-4 shrink-0" aria-hidden="true" />
        {lines.length ? "Nie udało się odświeżyć dziennika." : "Nie udało się odczytać dziennika."}
      </p>
      {#if onRetry}
        <Button size="sm" variant="outline" onclick={onRetry} disabled={loading}>
          {loading ? "Odczytywanie…" : "Spróbuj ponownie"}
        </Button>
      {/if}
    </div>
  {/if}

  <div
    bind:this={body}
    id={panelId}
    role="tabpanel"
    aria-labelledby={`${instanceId}-${tab}`}
    tabindex="0"
    class="focus-visible:ring-ring/50 min-h-0 flex-1 overflow-y-auto overscroll-contain outline-none focus-visible:ring-2 focus-visible:ring-inset"
    onscroll={onScroll}
  >
    {#if visibleRows.length}
      {#if tab === "transcript"}
        <TranscriptList entries={visibleTranscript} />
      {:else}
        <EventList rows={visibleEvents} />
      {/if}
    {:else if !readFailed}
      <div
        class="text-foreground-muted grid min-h-28 place-content-center gap-1.5 p-4 text-center text-sm"
      >
        {#if loading && lines.length === 0}
          <p>Odczytywanie dziennika…</p>
        {:else if searchQuery}
          <p>Brak wyników dla „{searchQuery}”.</p>
          <Button class="mx-auto" size="sm" variant="ghost" onclick={() => (query = "")}>
            Wyczyść wyszukiwanie
          </Button>
        {:else if tab === "transcript" && filters.playedOnly}
          <p>Brak odtworzonych klipów.</p>
        {:else if tab === "transcript"}
          <p class="text-foreground">
            {ended ? "W tej sesji nie wykryto napisów." : "Czekam na pierwszy napis…"}
          </p>
          {#if !ended}
            <p class="text-xs">Gdy pojawi się napis, zobaczysz, czy odtworzono dla niego klip.</p>
          {/if}
        {:else if lines.length === 0}
          <p>{ended ? "Brak zdarzeń w tej sesji." : "Oczekiwanie na logi…"}</p>
        {:else}
          <p>Brak wpisów dla wybranych filtrów.</p>
        {/if}
      </div>
    {/if}
  </div>

  <footer
    class="border-border text-foreground-muted flex min-h-8 shrink-0 flex-wrap items-center justify-between gap-x-4 border-t px-3 text-xs"
  >
    <span role="status" class="inline-flex items-center gap-1.5">
      {#if !ended && following}
        <span class="bg-success size-1.5 rounded-full" aria-hidden="true"></span>
      {/if}
      {ended ? "Zakończona" : following ? "Na żywo" : "Przewijanie wstrzymane"}
    </span>
    {#if !following}
      <div class="flex flex-wrap items-center gap-2">
        {#if unseen > 0 && !ended}
          <span class="tabular-nums">Nowe wpisy: {unseen}</span>
        {/if}
        <Button
          variant="ghost"
          size="sm"
          onclick={() => {
            jumpToLatest();
            body?.focus({ preventScroll: true });
          }}
        >
          <ArrowDown aria-hidden="true" />
          Przejdź do najnowszych
        </Button>
      </div>
    {/if}
  </footer>
</section>
