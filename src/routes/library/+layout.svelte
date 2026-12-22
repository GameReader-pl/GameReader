<script lang="ts">
  import { onMount } from "svelte";
  import { page } from "$app/state";
  import RefreshCw from "@lucide/svelte/icons/refresh-cw";
  import Search from "@lucide/svelte/icons/search";
  import { Button } from "#lib/components/ui/button/index.ts";
  import { Input } from "#lib/components/ui/input/index.ts";
  import * as Menu from "#lib/components/ui/menu/index.ts";
  import { debounce } from "#lib/utils/debounce.ts";
  import { type RepositoryId } from "#lib/bindings.ts";
  import { discoverStore, libraryStoreFor, myLibraryStore } from "#lib/stores/library.svelte.ts";
  import { repositoriesStore } from "#lib/stores/repositories.svelte.ts";

  let { children } = $props();

  const ALL_SOURCES = "__all__";

  const pathname = $derived(page.url?.pathname ?? "");
  // An installed voicepack's settings/ROI pages live under /library but are
  // opened from the session screen: they get no catalog toolbar.
  const packRoute = $derived(/^\/library\/[^/]+\/(settings|roi)(\/|$)/.test(pathname));
  // Each tab has its own store; the toolbar edits the one on screen.
  const libraryStore = $derived(libraryStoreFor(pathname));

  const sourceOptions = $derived([
    { value: ALL_SOURCES, label: "Wszystkie źródła" },
    // Disabled repositories leave Discover, but their installs stay in the library.
    ...repositoryOptions(libraryStore === myLibraryStore),
  ]);

  function repositoryOptions(includeDisabled: boolean) {
    return repositoriesStore.items
      .filter((r) => r.enabled || includeDisabled)
      .map((r) => ({ value: r.id, label: r.name }));
  }

  const selectedSource = $derived(
    libraryStore.repositoryIds.size === 0
      ? ALL_SOURCES
      : (Array.from(libraryStore.repositoryIds)[0] ?? ALL_SOURCES),
  );

  function onSourceChange(value: string) {
    if (value === ALL_SOURCES) {
      libraryStore.repositoryIds.clear();
    } else {
      libraryStore.repositoryIds.clear();
      libraryStore.repositoryIds.add(value as RepositoryId);
    }
  }

  const debouncedSearch = debounce(() => void libraryStore.resetAndQuery(), 250);
  const canRefresh = $derived(repositoriesStore.canRefresh && repositoriesStore.items.length > 0);
  const refreshHint = $derived.by(() => {
    if (repositoriesStore.refreshCooldownSeconds > 0) {
      return `Odśwież za ${repositoriesStore.refreshCooldownSeconds} s`;
    }
    if (repositoriesStore.busy) return "Odświeżanie repozytoriów…";
    if (repositoriesStore.items.length === 0 && !repositoriesStore.loading) {
      return "Brak repozytoriów do odświeżenia";
    }
    return "Odśwież bibliotekę";
  });

  async function refreshCatalog() {
    if (!canRefresh) return;
    await repositoriesStore.refreshAll();
    await libraryStore.resetAndQuery();
  }

  // Re-runs when the tab (store) or its filters change; the store keeps its
  // previous items on screen until the fresh ones arrive.
  $effect(() => {
    void [
      libraryStore,
      [...libraryStore.repositoryIds].join(),
      libraryStore.search,
      libraryStore.sort,
    ];
    if (libraryStore.search.trim() === "") {
      void libraryStore.resetAndQuery();
    } else {
      debouncedSearch.call();
      return debouncedSearch.cancel;
    }
  });

  onMount(() => {
    void discoverStore.startProgressListener();
    void myLibraryStore.startProgressListener();
    void repositoriesStore.load();
  });

  // Progress listeners are deliberately left running after leaving the
  // library: a download keeps going and the status bar must keep showing it.
</script>

{#if !packRoute}
  <div class="sticky top-0 z-20">
    <div
      class="bg-background border-border mx-auto flex w-full flex-wrap items-center justify-between gap-3 border-b px-6 py-3"
    >
      <div class="mx-auto flex w-full max-w-350 flex-wrap items-center justify-between gap-3">
        <div class="flex min-w-0 flex-1 flex-wrap items-center gap-3">
          <div class="relative min-w-48 flex-1">
            <Search
              class="text-foreground-subtle pointer-events-none absolute top-1/2 right-3.5 size-3.5 -translate-y-1/2"
              aria-hidden="true"
            />
            <Input
              class="w-full pr-10 pl-4"
              placeholder="Szukaj voicepacków…"
              value={libraryStore.search ?? ""}
              oninput={(e) => (libraryStore.search = e.currentTarget.value)}
              data-tooltip="Wpisz nazwę voicepacka lub grę, aby wyszukać"
            />
          </div>
          <Menu.Root>
            <Menu.Trigger
              class="min-w-40 flex-1 border-input bg-surface/40 hover:border-border-strong hover:bg-surface sm:flex-none sm:w-44"
              data-tooltip="Filtruj voicepacki według repozytorium"
            >
              <span class="truncate">
                {sourceOptions.find((o) => o.value === selectedSource)?.label ?? "Wszystkie źródła"}
              </span>
            </Menu.Trigger>
            <Menu.Content class="min-w-48">
              {#each sourceOptions as opt (opt.value)}
                <Menu.Item
                  value={opt.value}
                  label={opt.label}
                  selected={selectedSource === opt.value}
                  onclick={() => onSourceChange(opt.value)}
                />
              {/each}
            </Menu.Content>
          </Menu.Root>
          <Menu.Root>
            <Menu.Trigger
              class="min-w-40 flex-1 border-input bg-surface/40 hover:border-border-strong hover:bg-surface sm:flex-none sm:w-44"
              aria-label="Sortowanie biblioteki"
            >
              {libraryStore.sort === "newest" ? "Od najnowszych" : "Alfabetycznie A-Z"}
            </Menu.Trigger>
            <Menu.Content class="min-w-48">
              <Menu.Item
                value="newest"
                label="Od najnowszych"
                selected={libraryStore.sort === "newest"}
                onclick={() => (libraryStore.sort = "newest")}
              />
              <Menu.Item
                value="alphabetical"
                label="Alfabetycznie A-Z"
                selected={libraryStore.sort === "alphabetical"}
                onclick={() => (libraryStore.sort = "alphabetical")}
              />
            </Menu.Content>
          </Menu.Root>
        </div>
        <div class="flex shrink-0" data-tooltip={refreshHint}>
          <Button
            variant="outline"
            size="icon-lg"
            class="border-input bg-surface/40 text-foreground-muted hover:border-border-strong"
            onclick={refreshCatalog}
            disabled={!canRefresh}
            aria-label="Odśwież bibliotekę"
            aria-describedby={canRefresh ? undefined : "library-refresh-status"}
          >
            <RefreshCw
              class={repositoriesStore.busy ? "size-4 motion-safe:animate-spin" : "size-4"}
              aria-hidden="true"
            />
          </Button>
          <span id="library-refresh-status" class="sr-only">{refreshHint}</span>
        </div>
      </div>
    </div>
  </div>

  {#if libraryStore.error && libraryStore.items.length > 0}
    <div
      class="border-destructive/40 border-l-2 text-destructive mx-auto mt-3 w-full max-w-350 rounded-md border px-3 py-2 text-xs"
      role="alert"
    >
      {libraryStore.error}
    </div>
  {/if}
{/if}

<!-- Pack settings own their scroll container (side nav stays put, like app
     settings), so the wrapper must not grow past <main>; the catalog keeps
     scrolling <main>, which its infinite paging observes. -->
<div
  class={packRoute
    ? "flex min-h-0 w-full flex-1 flex-col"
    : "mx-auto flex w-full max-w-350 flex-1 flex-col"}
>
  {@render children?.()}
</div>
