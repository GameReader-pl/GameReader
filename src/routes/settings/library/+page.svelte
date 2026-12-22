<script lang="ts">
  import { open as openFileDialog } from "@tauri-apps/plugin-dialog";
  import CircleAlert from "@lucide/svelte/icons/circle-alert";
  import FolderOpen from "@lucide/svelte/icons/folder-open";
  import HardDrive from "@lucide/svelte/icons/hard-drive";
  import LoaderCircle from "@lucide/svelte/icons/loader-circle";
  import RotateCcw from "@lucide/svelte/icons/rotate-ccw";
  import { Button } from "#lib/components/ui/button/index.ts";
  import { Input } from "#lib/components/ui/input/index.ts";
  import { settingsStore } from "#lib/stores/settings.svelte.ts";
  import { sessionStore } from "#lib/stores/session.svelte.ts";
  import { info, success, destructive as destructiveToast } from "#lib/stores/toast.svelte.ts";
  import { commands, events, type LibraryMovePreview } from "#lib/bindings.ts";
  import MoveLibraryDialog from "#lib/components/settings/move-library-dialog.svelte";

  $effect(() => {
    if (!settingsStore.loaded && !settingsStore.loading) {
      settingsStore.load();
    }
  });

  // The store only becomes reactive once hydrated. Other pages may have
  // already done this (it's idempotent), but this page must not assume that —
  // without it, a session started elsewhere in the app would silently fail
  // to disable the "Zmień…" button below.
  $effect(() => {
    void sessionStore.hydrate();
  });

  const sessionActive = $derived(sessionStore.status !== "Idle");

  // `settingsStore.state.library.library_path` is `null` for the (common)
  // default location, which would otherwise leave the field blank. Resolve
  // the real path once on load so it always shows something concrete.
  let resolvedDefaultPath = $state<string | null>(null);
  let resolvingPath = $state(true);
  $effect(() => {
    resolvingPath = true;
    commands
      .getLibraryPath()
      .then((path) => (resolvedDefaultPath = path))
      .catch(() => (resolvedDefaultPath = null))
      .finally(() => (resolvingPath = false));
  });

  const currentPath = $derived(
    settingsStore.state?.library.library_path ?? resolvedDefaultPath ?? "",
  );

  let previewLoading = $state(false);
  let previewError = $state<string | null>(null);
  let preview = $state<LibraryMovePreview | null>(null);
  let dialogOpen = $state(false);
  let moving = $state(false);
  let resetting = $state(false);
  let moveProgress = $state<{ copiedBytes: number | null; totalBytes: number | null } | null>(null);

  const isDefaultLocation = $derived(
    settingsStore.state?.library.library_path == null ||
      settingsStore.state?.library.library_path === "",
  );

  async function pickFolder(): Promise<void> {
    if (sessionActive || previewLoading) return;
    previewError = null;
    let selected: string | null;
    try {
      selected = (await openFileDialog({ directory: true, multiple: false })) as string | null;
    } catch (e) {
      previewError = String(e);
      return;
    }
    if (!selected) return;

    previewLoading = true;
    try {
      const result = await commands.previewLibraryMove(selected);
      if (result.is_same_path) {
        info("To już jest bieżąca lokalizacja", "Nie ma nic do przeniesienia.");
        return;
      }
      preview = result;
      dialogOpen = true;
    } catch (e) {
      previewError = String(e);
    } finally {
      previewLoading = false;
    }
  }

  function closeDialog(): void {
    if (moving) return;
    dialogOpen = false;
    preview = null;
  }

  async function resetToDefault(): Promise<void> {
    if (sessionActive || resetting || isDefaultLocation) return;
    resetting = true;
    previewError = null;
    try {
      const saved = await commands.resetLibraryPath();
      if (settingsStore.state) settingsStore.state.library = saved;
      resolvedDefaultPath =
        saved.library_path ?? (await commands.getLibraryPath().catch(() => null));
      success("Lokalizacja biblioteki przywrócona", "Dane wróciły do domyślnego folderu.");
    } catch (e) {
      previewError = String(e);
      destructiveToast("Nie udało się zresetować lokalizacji", String(e));
    } finally {
      resetting = false;
    }
  }

  async function confirmMove(): Promise<void> {
    if (!preview || moving) return;
    moving = true;
    moveProgress = null;
    previewError = null;
    const unlisten = await events.libraryMoveProgress.listen((e) => {
      moveProgress = { copiedBytes: e.payload.copied_bytes, totalBytes: e.payload.total_bytes };
    });
    try {
      const saved = await commands.setLibraryPath(preview.new_path);
      if (settingsStore.state) settingsStore.state.library = saved;
      resolvedDefaultPath = saved.library_path ?? resolvedDefaultPath;
      success("Lokalizacja biblioteki zmieniona", "Dane zostały przeniesione.");
      dialogOpen = false;
      preview = null;
    } catch (e) {
      previewError = String(e);
    } finally {
      unlisten();
      moving = false;
      moveProgress = null;
    }
  }
</script>

<div class="flex flex-col gap-6 p-6 lg:p-8">
  <header class="flex flex-col gap-2">
    <h1 class="text-display-xl text-foreground">Biblioteka</h1>
    <p class="text-foreground-muted max-w-2xl text-body">
      Miejsce przechowywania zaimportowanych voicepacków (voicepacki mogą ważyć wiele GB).
    </p>
  </header>

  <div class="flex flex-col gap-3">
    <section class="setting-row">
      <div class="flex items-center gap-3">
        <span class="setting-icon"><HardDrive class="size-5" /></span>
        <div class="flex-1">
          <div class="flex items-center justify-between gap-4">
            <div class="min-w-0 flex-1">
              <span class="text-foreground font-medium">Lokalizacja biblioteki</span>
              <div class="mt-1 flex items-center gap-2">
                <Input
                  readonly
                  size="sm"
                  value={resolvingPath ? "Wczytywanie…" : currentPath}
                  title={currentPath}
                  class="text-foreground-muted cursor-default"
                />
                <Button
                  variant="outline"
                  size="sm"
                  disabled={previewLoading || sessionActive}
                  onclick={() => pickFolder()}
                  class="shrink-0"
                >
                  {#if previewLoading}
                    <LoaderCircle class="size-3.5 animate-spin" />
                  {:else}
                    <FolderOpen class="size-3.5" />
                  {/if}
                  Zmień…
                </Button>
                <Button
                  variant="ghost"
                  size="sm"
                  disabled={sessionActive || resetting || isDefaultLocation}
                  onclick={() => void resetToDefault()}
                  class="shrink-0"
                  title="Przywróć domyślną lokalizację"
                >
                  {#if resetting}
                    <LoaderCircle class="size-3.5 animate-spin" />
                  {:else}
                    <RotateCcw class="size-3.5" />
                  {/if}
                  Reset
                </Button>
              </div>
              {#if sessionActive}
                <p class="text-foreground-muted mt-1 text-xs">
                  Zmiana lokalizacji jest niedostępna podczas aktywnej sesji — najpierw ją
                  zatrzymaj.
                </p>
              {/if}
            </div>
          </div>
        </div>
      </div>
      {#if previewError}
        <div class="text-destructive mt-2 flex items-start gap-1 text-xs" role="alert">
          <CircleAlert class="mt-0.5 h-3.5 w-3.5 shrink-0" aria-hidden="true" />
          <span>{previewError}</span>
        </div>
      {/if}
    </section>
  </div>
</div>

{#if preview}
  <MoveLibraryDialog
    bind:open={dialogOpen}
    {preview}
    busy={moving}
    progress={moveProgress}
    onConfirm={() => void confirmMove()}
    onClose={closeDialog}
  />
{/if}
