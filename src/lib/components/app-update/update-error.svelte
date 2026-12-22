<script lang="ts">
  import { commands } from "#lib/bindings.ts";
  import { Button } from "#lib/components/ui/button/index.ts";
  import { destructive } from "#lib/stores/toast.svelte.ts";

  let { message, offerStore }: { message: string; offerStore: boolean } = $props();

  async function openStore() {
    try {
      await commands.openStoreUpdates();
    } catch {
      destructive("Nie udało się otworzyć Microsoft Store");
    }
  }
</script>

<div class="flex flex-wrap items-center gap-x-2 gap-y-1">
  <p role="alert" class="text-destructive text-xs">{message}</p>
  {#if offerStore}
    <Button variant="link" size="xs" onclick={openStore}>Otwórz Microsoft Store</Button>
  {/if}
</div>
