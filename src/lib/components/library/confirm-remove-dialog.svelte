<script lang="ts">
  import * as Dialog from "$lib/components/ui/dialog/index.js";
  import { Button } from "$lib/components/ui/button/index.js";

  interface Props {
    open: boolean;
    name: string;
    busy?: boolean;
    onConfirm: () => void;
    onClose: () => void;
  }

  let { open = $bindable(false), name, busy = false, onConfirm, onClose }: Props = $props();

  function handleOpenChange(next: boolean): void {
    if (next) return;
    onClose();
  }
</script>

<Dialog.Root bind:open onOpenChange={handleOpenChange}>
  <Dialog.Content class="max-w-sm">
    <Dialog.Header>
      <Dialog.Title>Usunąć voicepack?</Dialog.Title>
      <Dialog.Description>
        Czy na pewno chcesz usunąć „{name}”? Pliku voicepacka nie będzie można odzyskać.
      </Dialog.Description>
    </Dialog.Header>

    <Dialog.Footer class="gap-2">
      <Button variant="outline" onclick={onClose} disabled={busy}>Anuluj</Button>
      <Button variant="destructive" onclick={onConfirm} disabled={busy}>
        {busy ? "Usuwanie…" : "Usuń"}
      </Button>
    </Dialog.Footer>
  </Dialog.Content>
</Dialog.Root>
