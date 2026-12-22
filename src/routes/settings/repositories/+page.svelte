<script lang="ts">
  import { onMount, onDestroy } from "svelte";
  import Plus from "@lucide/svelte/icons/plus";
  import Trash2 from "@lucide/svelte/icons/trash-2";
  import RefreshCw from "@lucide/svelte/icons/refresh-cw";
  import FolderGit2 from "@lucide/svelte/icons/folder-git-2";
  import Link2 from "@lucide/svelte/icons/link-2";
  import Activity from "@lucide/svelte/icons/activity";
  import LockKeyhole from "@lucide/svelte/icons/lock-keyhole";
  import { Button } from "#lib/components/ui/button/index.ts";
  import { Input } from "#lib/components/ui/input/index.ts";
  import { Label } from "#lib/components/ui/label/index.ts";
  import { Switch } from "#lib/components/ui/switch/index.ts";
  import { Badge } from "#lib/components/ui/badge/index.ts";
  import * as Sheet from "#lib/components/ui/sheet/index.ts";
  import { repositoriesStore } from "#lib/stores/repositories.svelte.ts";

  let addOpen = $state(false);
  let newName = $state("");
  let newUrl = $state("");

  const urlValid = $derived(/^https:\/\/.+/.test(newUrl.trim()));
  const canSave = $derived(newName.trim().length > 0 && urlValid && !repositoriesStore.busy);

  onMount(() => {
    void repositoriesStore.load();
    void repositoriesStore.startListener();
  });
  onDestroy(() => repositoriesStore.stopListener());

  function openAdd() {
    newName = "";
    newUrl = "";
    repositoriesStore.error = null;
    addOpen = true;
  }

  async function save() {
    if (!canSave) return;
    const ok = await repositoriesStore.add(newName.trim(), newUrl.trim());
    if (ok) addOpen = false;
  }

  function formatDate(ts: string | null): string {
    if (!ts) return "nigdy";
    const d = new Date(ts);
    if (Number.isNaN(d.getTime())) return ts;
    const diff = Date.now() - d.getTime();
    const m = Math.floor(diff / 60000);
    if (m < 1) return "przed chwilą";
    if (m < 60) return `${m} min temu`;
    const h = Math.floor(m / 60);
    if (h < 24) return `${h} godz. temu`;
    const dd = Math.floor(h / 24);
    return `${dd} dni temu`;
  }
</script>

<div class="flex flex-col gap-6 p-6 lg:p-8">
  <header class="flex flex-col gap-3">
    <div class="flex flex-col gap-4">
      <div class="flex flex-col gap-2">
        <h1 class="text-display-xl text-foreground">Repozytoria</h1>
        <p class="text-foreground-muted max-w-2xl text-body">
          Zdalne katalogi HTTPS. Po dodaniu są dostępne w Bibliotece.
        </p>
      </div>
      <div class="flex items-center gap-2">
        <Button
          variant="outline"
          onclick={() => repositoriesStore.refreshAll()}
          disabled={!repositoriesStore.canRefresh || repositoriesStore.items.length === 0}
          data-tooltip="Odśwież wszystkie repozytoria, aby pobrać najnowsze voicepacki"
        >
          <RefreshCw class="size-4" />
          {repositoriesStore.refreshCooldownSeconds > 0
            ? `Odśwież za ${repositoriesStore.refreshCooldownSeconds} s`
            : "Odśwież wszystkie"}
        </Button>
        <Button onclick={openAdd} data-tooltip="Dodaj nowe repozytorium voicepacków">
          <Plus class="size-4" />
          Dodaj repozytorium
        </Button>
      </div>
    </div>
  </header>

  {#if repositoriesStore.error}
    <div
      class="border-destructive/40 border-l-2 text-destructive rounded-md border px-4 py-3 text-sm"
      role="alert"
    >
      {repositoriesStore.error}
    </div>
  {/if}

  {#if repositoriesStore.loading && repositoriesStore.items.length === 0}
    <p class="text-foreground-muted text-sm">Ładowanie…</p>
  {:else if repositoriesStore.items.length === 0}
    <div
      class="border-border flex flex-col items-center gap-3 rounded-lg border px-6 py-16 text-center"
    >
      <span
        class="bg-surface text-foreground-muted flex h-12 w-12 items-center justify-center rounded-xl"
      >
        <FolderGit2 class="size-6" />
      </span>
      <div class="flex flex-col gap-1">
        <h3 class="text-heading-md text-foreground">Brak repozytoriów</h3>
        <p class="text-foreground-muted text-sm">
          Dodaj adres HTTPS, aby pobrać katalog i móc instalować voicepacki.
        </p>
      </div>
      <Button onclick={openAdd} data-tooltip="Dodaj pierwsze repozytorium voicepacków">
        <Plus class="size-4" />
        Dodaj pierwsze repozytorium
      </Button>
    </div>
  {:else}
    <!-- One list of sources, a row per repository: identity, status, actions. -->
    <ul class="border-border bg-card flex flex-col rounded-lg border">
      {#each repositoriesStore.items as repo (repo.id)}
        {@const builtIn = repo.built_in}
        <li
          class="border-border group flex items-center gap-4 border-t px-4 py-3.5 first:border-t-0"
          class:opacity-60={!builtIn && !repo.enabled}
          data-built-in={builtIn}
        >
          <FolderGit2 class="text-foreground-subtle size-5 shrink-0" aria-hidden="true" />
          <div class="flex min-w-0 flex-1 flex-col gap-0.5">
            <h2 class="text-foreground flex flex-wrap items-center gap-2 text-sm font-semibold">
              {repo.name}
              {#if builtIn}
                <Badge size="sm" class="gap-1">
                  <LockKeyhole class="size-3" aria-hidden="true" />
                  Wbudowane
                </Badge>
              {:else if !repo.enabled}
                <Badge size="sm">Wyłączone</Badge>
              {/if}
            </h2>
            <div
              class="text-foreground-muted flex min-w-0 flex-wrap items-center gap-x-3 gap-y-0.5 text-xs"
            >
              <span class="inline-flex min-w-0 items-center gap-1">
                <Link2 class="size-3 shrink-0" />
                <span class="truncate font-mono">{repo.url}</span>
              </span>
              <span class="inline-flex items-center gap-1">
                <Activity class="text-foreground-subtle size-3" />
                <span>Odświeżono:</span>
                <span class="text-foreground font-mono">{formatDate(repo.last_refreshed_at)}</span>
              </span>
            </div>
            {#if builtIn}
              <p class="text-foreground-subtle text-xs">
                Oficjalne źródło GameReader. Zawsze aktywne — nie można go wyłączyć ani usunąć.
              </p>
            {/if}
          </div>

          <div class="flex shrink-0 items-center gap-1">
            <Button
              variant="ghost"
              size="sm"
              aria-label="Odśwież"
              disabled={!repositoriesStore.canRefresh || (!builtIn && !repo.enabled)}
              onclick={() => repositoriesStore.refresh(repo.id)}
              data-tooltip="Odśwież to repozytorium"
            >
              <RefreshCw class="size-3.5" />
              {repositoriesStore.refreshCooldownSeconds > 0
                ? `Odśwież za ${repositoriesStore.refreshCooldownSeconds} s`
                : "Odśwież"}
            </Button>
            {#if !builtIn}
              <Button
                variant="ghost"
                size="sm"
                aria-label="Usuń"
                onclick={() => repositoriesStore.remove(repo.id)}
                class="text-destructive hover:bg-destructive/15"
                data-tooltip="Usuń to repozytorium z listy"
              >
                <Trash2 class="size-3.5" />
                Usuń
              </Button>
            {/if}
          </div>

          {#if builtIn}
            <span
              class="text-foreground-subtle inline-flex w-36 shrink-0 items-center justify-end gap-1 text-xs"
              data-tooltip="Repozytorium wbudowane jest zawsze włączone"
            >
              <LockKeyhole class="size-3.5" aria-hidden="true" />
              <span class="hidden sm:inline">Zawsze włączone</span>
            </span>
          {:else}
            <div class="flex w-36 shrink-0 justify-end">
              <Switch
                checked={repo.enabled}
                aria-label="Włącz repozytorium {repo.name}"
                data-tooltip={repo.enabled
                  ? "Wyłącz repozytorium"
                  : "Włącz repozytorium. Wyłączone jest ukryte w Odkrywaj i nie jest odświeżane; zainstalowane voicepacki działają dalej."}
                onCheckedChange={(enabled) => repositoriesStore.setEnabled(repo.id, enabled)}
              />
            </div>
          {/if}
        </li>
      {/each}
    </ul>
  {/if}
</div>

<Sheet.Root
  open={addOpen}
  onOpenChange={(o) => {
    if (!o) addOpen = false;
  }}
>
  <Sheet.Content side="right" class="w-sm">
    <Sheet.Header>
      <Sheet.Title>Dodaj repozytorium</Sheet.Title>
      <Sheet.Description>
        Podaj nazwę i adres HTTPS. Katalog zostanie pobrany od razu po dodaniu.
      </Sheet.Description>
    </Sheet.Header>

    <div class="flex flex-col gap-6 p-6">
      <div class="grid gap-2">
        <Label for="repo-name">Nazwa</Label>
        <Input
          id="repo-name"
          value={newName ?? ""}
          oninput={(e) => (newName = e.currentTarget.value)}
          placeholder="Np. Oficjalne repozytorium"
          maxlength={256}
          data-tooltip="Nazwa repozytorium widoczna w bibliotece"
        />
      </div>
      <div class="grid gap-2">
        <Label for="repo-url">Adres URL</Label>
        <Input
          id="repo-url"
          value={newUrl ?? ""}
          oninput={(e) => (newUrl = e.currentTarget.value)}
          placeholder="https://example.com/repo"
          data-tooltip="Adres HTTPS repozytorium (musi zaczynać się od https://)"
        />
        {#if newUrl.trim() && !urlValid}
          <p class="text-destructive text-xs">Adres musi zaczynać się od https://</p>
        {/if}
      </div>
    </div>

    <Sheet.Footer class="px-6 pb-6">
      <Button onclick={save} disabled={!canSave} data-tooltip="Dodaj repozytorium do listy">
        <Plus class="size-4" />
        Dodaj
      </Button>
    </Sheet.Footer>
  </Sheet.Content>
</Sheet.Root>
