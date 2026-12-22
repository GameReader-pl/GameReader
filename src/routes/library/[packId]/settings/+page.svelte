<script lang="ts">
  import { goto } from "$app/navigation";
  import { page } from "$app/state";
  import { ROUTES } from "#lib/routes.ts";
  import type { VoicePackId } from "#lib/bindings.ts";

  const packId = $derived(page.params.packId as VoicePackId);

  $effect(() => {
    if (packId) goto(ROUTES.libraryPackSettingsSound(packId), { replaceState: true });
  });
</script>
