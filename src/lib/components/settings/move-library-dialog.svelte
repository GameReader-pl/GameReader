<script lang="ts">
  import CircleAlert from "@lucide/svelte/icons/circle-alert";
  import FolderInput from "@lucide/svelte/icons/folder-input";
  import LoaderCircle from "@lucide/svelte/icons/loader-circle";
  import TriangleAlert from "@lucide/svelte/icons/triangle-alert";
  import * as Dialog from "#lib/components/ui/dialog/index.ts";
  import { Button } from "#lib/components/ui/button/index.ts";
  import { formatBytes } from "#lib/stores/install-actions.svelte.ts";
  import type { LibraryMovePreview } from "#lib/bindings.ts";

  interface Props {
    open: boolean;
    preview: LibraryMovePreview;
    busy?: boolean;
    progress?: { copiedBytes: number | null; totalBytes: number | null } | null;
    onConfirm: () => void;
    onClose: () => void;
  }

  let {
    open = $bindable(false),
    preview,
    busy = false,
    progress = null,
    onConfirm,
    onClose,
  }: Props = $props();

  const hasData = $derived((preview.data_size_bytes ?? 0) > 0);
  const progressPct = $derived(
    progress?.totalBytes && progress.totalBytes > 0 && progress.copiedBytes != null
      ? Math.min(100, Math.round((progress.copiedBytes / progress.totalBytes) * 100))
      : null,
  );

  // Any one of these makes `set_library_path` fail outright, so the confirm
  // button is disabled and the reason shown up front instead of letting the
  // user hit an error only after clicking confirm.
  const blockedReason = $derived.by(() => {
    if (preview.session_active) {
      return "Trwa aktywna sesja — zatrzymaj ją, aby zmienić lokalizację biblioteki.";
    }
    if (preview.is_nested) {
      return "Nowa lokalizacja nie może znajdować się wewnątrz bieżącej (ani odwrotnie).";
    }
    if (!preview.has_enough_space) {
      return `Za mało wolnego miejsca w nowej lokalizacji (dostępne: ${formatBytes(
        preview.available_space_bytes,
      )}).`;
    }
    return null;
  });

  function handleOpenChange(next: boolean): void {
    if (next || busy) return;
    onClose();
  }
</script>

<Dialog.Root bind:open onOpenChange={handleOpenChange}>
  <Dialog.Content class="max-w-md">
    <Dialog.Header>
      <Dialog.Title>Zmienić lokalizację biblioteki?</Dialog.Title>
      <Dialog.Description>
        <span class="block truncate" title={preview.current_path}>Z: {preview.current_path}</span>
        <span class="block truncate" title={preview.new_path}>Do: {preview.new_path}</span>
      </Dialog.Description>
    </Dialog.Header>

    <div class="flex flex-col gap-3">
      {#if hasData}
        <div class="bg-muted flex items-center gap-2 rounded-md px-3 py-2 text-sm">
          <FolderInput class="h-4 w-4 shrink-0" aria-hidden="true" />
          <span>
            Zostanie przeniesione <strong>{formatBytes(preview.data_size_bytes)}</strong>
            {#if preview.file_count}({preview.file_count} plików){/if}.
          </span>
        </div>
      {/if}

      {#if preview.destination_has_data}
        <div
          class="text-warning bg-warning/10 flex items-start gap-2 rounded-md px-3 py-2 text-sm"
          role="alert"
        >
          <TriangleAlert class="mt-0.5 h-4 w-4 shrink-0" aria-hidden="true" />
          <span>
            Wybrana lokalizacja zawiera już pliki biblioteki — zostaną scalone z przenoszonymi
            danymi (pliki o tych samych nazwach zostaną nadpisane).
          </span>
        </div>
      {/if}

      {#if blockedReason}
        <div
          class="text-destructive bg-destructive/10 flex items-start gap-2 rounded-md px-3 py-2 text-sm"
          role="alert"
        >
          <CircleAlert class="mt-0.5 h-4 w-4 shrink-0" aria-hidden="true" />
          <span>{blockedReason}</span>
        </div>
      {:else if hasData}
        <p class="text-foreground-muted text-xs">
          Wolne miejsce w nowej lokalizacji: {formatBytes(preview.available_space_bytes)}.
        </p>
      {/if}

      {#if busy}
        <div class="flex flex-col gap-1.5">
          <div
            class="bg-foreground/15 relative h-2 w-full overflow-hidden rounded-full"
            role="progressbar"
            aria-valuemin={0}
            aria-valuemax={100}
            aria-valuenow={progressPct ?? undefined}
          >
            <div
              class="absolute inset-y-0 left-0 rounded-full transition-[width] duration-200 ease-out"
              style={`width: ${progressPct ?? 0}%; background: linear-gradient(90deg, var(--accent), var(--accent-hover));`}
            ></div>
          </div>
          <div class="text-foreground-muted flex items-center gap-1.5 text-xs">
            <LoaderCircle class="h-3.5 w-3.5 animate-spin" />
            {#if progressPct != null}
              Przenoszenie… {progressPct}%
            {:else}
              Przenoszenie…
            {/if}
          </div>
        </div>
      {/if}
    </div>

    <Dialog.Footer class="gap-2">
      <Button variant="outline" onclick={onClose} disabled={busy}>Anuluj</Button>
      <Button onclick={onConfirm} disabled={busy || blockedReason !== null}>
        {busy ? "Przenoszenie…" : "Zmień i przenieś"}
      </Button>
    </Dialog.Footer>
  </Dialog.Content>
</Dialog.Root>
