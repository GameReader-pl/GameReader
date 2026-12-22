<script lang="ts">
  // One line beside pixel thresholds: which screenshot the pixels are counted
  // on and what happens to them at another resolution, which depends on how
  // the area follows the screen. Switching to a screenshot of another size
  // changes every pixel value shown, so that is announced for a moment.
  import { formatFrame, type RoiPixelSize } from "./pixel-share";

  type Props = { size: RoiPixelSize | null };
  let { size }: Props = $props();

  const SCALING_TEXT: Record<RoiPixelSize["scaling"], string> = {
    with_resolution: "Przy innej rozdzielczości progi skalują się razem z obszarem.",
    fixed:
      "Napisy mają zawsze tyle samo pikseli, więc progi są takie same w każdej rozdzielczości.",
    stretch:
      "Obszar rozciąga się z ekranem: przy innych proporcjach jego szerokość i wysokość zmieniają się osobno, a progi razem z nimi.",
  };

  const frameKey = $derived(size ? formatFrame(size.frame) : null);
  let shownKey: string | null = null;
  let recalculated = $state<string | null>(null);

  $effect(() => {
    const key = frameKey;
    if (key !== null && shownKey !== null && key !== shownKey) {
      recalculated = key;
      const timer = setTimeout(() => (recalculated = null), 4000);
      shownKey = key;
      return () => clearTimeout(timer);
    }
    shownKey = key;
  });
</script>

<div class="grid gap-0.5" data-testid="px-reference-note">
  <p class="text-foreground-muted text-xs text-pretty">
    {#if size}
      Piksele na zrzucie {formatFrame(size.frame)} (obszar {size.width}×{size.height} px).
      {SCALING_TEXT[size.scaling]}
    {:else}
      Wczytaj zrzut, aby ustawić progi w pikselach.
    {/if}
  </p>
  <p class="text-accent-ink text-xs empty:hidden" aria-live="polite">
    {#if recalculated}Przeliczono piksele na zrzut {recalculated}.{/if}
  </p>
</div>
