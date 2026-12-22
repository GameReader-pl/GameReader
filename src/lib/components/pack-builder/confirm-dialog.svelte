<script lang="ts">
  import TriangleAlert from "@lucide/svelte/icons/triangle-alert";
  import { Button } from "#lib/components/ui/button/index.ts";
  import * as Dialog from "#lib/components/ui/dialog/index.ts";

  let {
    open = $bindable(false),
    onOpenChange,
    title,
    description,
    confirmLabel = "Potwierdź",
    cancelLabel = "Anuluj",
    onConfirm,
  }: {
    open?: boolean;
    /** Use when `open` is derived (e.g. `open={pendingId !== null}`) and the
     * caller needs to clear its own state on cancel. */
    onOpenChange?: (v: boolean) => void;
    title: string;
    description: string;
    confirmLabel?: string;
    cancelLabel?: string;
    onConfirm: () => void;
  } = $props();

  function setOpen(v: boolean) {
    open = v;
    onOpenChange?.(v);
  }
</script>

<Dialog.Root {open} onOpenChange={setOpen}>
  <Dialog.Content class="max-w-md">
    <Dialog.Header>
      <div class="flex items-start gap-3">
        <span
          class="bg-destructive/15 text-destructive inline-flex size-9 shrink-0 items-center justify-center rounded-md"
        >
          <TriangleAlert class="size-4" />
        </span>
        <div>
          <Dialog.Title>{title}</Dialog.Title>
          <Dialog.Description>{description}</Dialog.Description>
        </div>
      </div>
    </Dialog.Header>
    <Dialog.Footer>
      {#if cancelLabel}
        <Button variant="ghost" onclick={() => setOpen(false)}>{cancelLabel}</Button>
      {/if}
      <Button
        variant="destructive"
        onclick={() => {
          // Confirm first: `setOpen(false)` notifies the parent, and a caller
          // that derives `open` from a pending id clears that id in response.
          onConfirm();
          setOpen(false);
        }}>{confirmLabel}</Button
      >
    </Dialog.Footer>
  </Dialog.Content>
</Dialog.Root>
