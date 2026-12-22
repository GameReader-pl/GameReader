<script lang="ts">
  import ScanText from "@lucide/svelte/icons/scan-text";

  interface Props {
    /** Whether a preset with a selected ROI is ready to run. */
    ready: boolean;
  }

  let { ready }: Props = $props();
</script>

<div class="grid flex-1 place-items-center p-6">
  <div class="grid max-w-[26rem] justify-items-center gap-3 text-center">
    <ScanText class="text-foreground-subtle size-10" aria-hidden="true" />
    <h2 class="text-base font-semibold">Brak podglądu</h2>
    <p class="text-foreground-muted text-sm text-balance">
      {#if ready}
        Kliknij „Uruchom raz”, aby odczytać jedną klatkę, albo „Czytaj w pętli”, aby śledzić napisy
        na bieżąco.
      {:else}
        Wczytaj preset i wybierz ROI w panelu obok. Tu zobaczysz przechwycony obraz, odczytany tekst
        i czas każdego etapu.
      {/if}
    </p>
  </div>
</div>
