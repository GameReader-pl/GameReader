<script lang="ts">
  import { open as openFileDialog } from "@tauri-apps/plugin-dialog";
  import CircleAlert from "@lucide/svelte/icons/circle-alert";
  import LoaderCircle from "@lucide/svelte/icons/loader-circle";
  import Package from "@lucide/svelte/icons/package";
  import Upload from "@lucide/svelte/icons/upload";
  import X from "@lucide/svelte/icons/x";
  import * as Dialog from "#lib/components/ui/dialog/index.ts";
  import { Button } from "#lib/components/ui/button/index.ts";
  import { commands } from "#lib/bindings.ts";
  import { describeLibraryError } from "#lib/stores/library.svelte.ts";
  import { success } from "#lib/stores/toast.svelte.ts";

  type ImportKind = "voicePack";

  interface Props {
    open: boolean;
    onImported?: (kind: ImportKind) => void;
    onClose: () => void;
  }

  let { open = $bindable(false), onImported, onClose }: Props = $props();

  let vpPath = $state<string | null>(null);
  let busy = $state(false);
  let vpError = $state<string | null>(null);

  type Status = { kind: "idle" } | { kind: "error"; message: string };
  let status = $state<Status>({ kind: "idle" });

  function fileName(path: string | null): string {
    if (!path) return "";
    const idx = Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\"));
    return idx >= 0 ? path.slice(idx + 1) : path;
  }

  async function pick(): Promise<void> {
    try {
      const selected = (await openFileDialog({
        multiple: false,
        filters: [{ name: "Paczki ZIP", extensions: ["zip"] }],
      })) as string | null;
      if (!selected) return;
      vpPath = selected;
      vpError = null;
    } catch (e) {
      vpError = describeLibraryError(String(e));
    }
  }

  function clear(): void {
    vpPath = null;
    vpError = null;
  }

  $effect(() => {
    if (open) {
      vpPath = null;
      busy = false;
      vpError = null;
      status = { kind: "idle" };
    }
  });

  function handleOpenChange(next: boolean): void {
    if (next) return;
    onClose();
  }

  async function submit(): Promise<void> {
    if (busy || !vpPath) return;
    busy = true;
    status = { kind: "idle" };
    vpError = null;
    try {
      const pack = await commands.importVoicePack(vpPath);
      onImported?.("voicePack");
      // A successful import has nothing left to decide in the dialog: close it
      // and confirm through a toast. Only a failure keeps it open for a retry.
      success("Zaimportowano paczkę głosową", pack.name);
      onClose();
    } catch (e) {
      const msg = describeLibraryError(String(e));
      console.error("[import] voice pack import failed", e);
      vpError = msg;
      status = { kind: "error", message: "Nie udało się zaimportować paczki." };
    } finally {
      busy = false;
    }
  }

  const canSubmit = $derived(!busy && vpPath !== null);
</script>

<Dialog.Root bind:open onOpenChange={handleOpenChange}>
  <Dialog.Content class="max-w-md">
    <Dialog.Header>
      <Dialog.Title>Importuj paczkę ZIP</Dialog.Title>
      <Dialog.Description>Wybierz plik z paczką głosową.</Dialog.Description>
    </Dialog.Header>

    <div class="relative flex flex-col gap-3">
      <div class="flex flex-col gap-1">
        <div class="flex items-center gap-2">
          <div class="flex min-w-0 flex-1 items-center gap-2 text-sm">
            <Package class="text-muted-foreground h-4 w-4" aria-hidden="true" />
            <span class="shrink-0 font-medium">Plik ZIP</span>
            {#if vpPath}
              <span class="text-muted-foreground max-w-40 min-w-0 truncate text-xs" title={vpPath}>
                — {fileName(vpPath)}
              </span>
            {/if}
          </div>
          {#if vpPath}
            <Button
              variant="ghost"
              size="icon-sm"
              onclick={clear}
              aria-label="Wyczyść wybrany plik"
            >
              <X class="h-3.5 w-3.5" />
            </Button>
          {/if}
          <Button variant="outline" size="sm" disabled={busy} onclick={() => pick()}>
            <Upload class="h-3.5 w-3.5" />
            {vpPath ? "Zmień" : "Wybierz plik…"}
          </Button>
        </div>
        {#if vpError}
          <div class="text-destructive flex items-start gap-1 text-xs" role="alert">
            <CircleAlert class="mt-0.5 h-3.5 w-3.5 shrink-0" aria-hidden="true" />
            <span>{vpError}</span>
          </div>
        {/if}
      </div>

      {#if busy}
        <div
          class="bg-background/90 absolute inset-0 z-10 flex items-center justify-center rounded-md"
          role="status"
          aria-live="polite"
        >
          <div class="text-muted-foreground flex items-center gap-2 text-sm">
            <LoaderCircle class="h-4 w-4 animate-spin" />
            Importowanie…
          </div>
        </div>
      {/if}
    </div>

    {#if status.kind === "error"}
      <div
        class="text-destructive bg-destructive/10 flex items-center gap-2 rounded-md px-3 py-2 text-sm"
        role="alert"
      >
        <CircleAlert class="h-4 w-4 shrink-0" aria-hidden="true" />
        {status.message}
      </div>
    {/if}

    <Dialog.Footer class="gap-2">
      <Button variant="outline" onclick={onClose} disabled={busy}>Anuluj</Button>
      <Button onclick={() => void submit()} disabled={!canSubmit}>
        {#if busy}
          <LoaderCircle class="h-4 w-4 animate-spin" />
          Importowanie…
        {:else}
          Importuj
        {/if}
      </Button>
    </Dialog.Footer>
  </Dialog.Content>
</Dialog.Root>
