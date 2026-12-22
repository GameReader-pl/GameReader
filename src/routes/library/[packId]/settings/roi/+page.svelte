<script lang="ts">
  import { goto } from "$app/navigation";
  import { page } from "$app/state";
  import { Button } from "#lib/components/ui/button/index.ts";
  import { ROUTES } from "#lib/routes.ts";
  import { voicePackDetailsStore } from "#lib/stores/voice-pack-details.svelte.ts";
  import type { VoicePackId } from "#lib/bindings.ts";

  const packId = $derived(page.params.packId as VoicePackId);
</script>

<svelte:head>
  <title>Regiony ROI · Ustawienia voicepacka · GameReader</title>
</svelte:head>

{#if voicePackDetailsStore.loading}
  <p class="text-foreground-muted text-sm">Ładowanie…</p>
{:else if !voicePackDetailsStore.item?.has_preset}
  <p class="text-foreground-muted text-sm">Ten voicepack nie ma presetu OCR.</p>
{:else}
  <section class="setting-row flex flex-wrap items-center justify-between gap-3">
    <div class="min-w-0">
      <span class="text-foreground font-medium">Regiony ROI</span>
      <p class="text-foreground-muted text-xs">Obszary ekranu, z których OCR czyta napisy.</p>
    </div>
    <Button variant="outline" size="sm" onclick={() => goto(ROUTES.libraryPackRoi(packId))}>
      Edytuj regiony
    </Button>
  </section>
{/if}
