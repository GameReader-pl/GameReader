<script lang="ts">
  interface Props {
    capturedPng: string;
    preprocessedPng: string | null;
  }

  let { capturedPng, preprocessedPng }: Props = $props();
</script>

<section class="grid gap-3" aria-labelledby="lo-image-title">
  <h2 id="lo-image-title" class="text-sm font-semibold">Obraz</h2>
  <div class="grid grid-cols-1 gap-4 @min-[52rem]:grid-cols-2">
    <figure class="grid content-start gap-1.5">
      <figcaption class="text-foreground-muted text-xs">Przechwycony ROI</figcaption>
      <div
        class="border-border grid min-h-16 place-items-center overflow-hidden rounded-md border bg-(--chrome)"
      >
        <img
          class="h-auto max-h-80 w-full object-contain"
          src="data:image/png;base64,{capturedPng}"
          alt="Przechwycony ROI"
        />
      </div>
    </figure>

    <figure class="grid content-start gap-1.5">
      <figcaption class="text-foreground-muted text-xs">
        Po preprocessingu <span class="text-foreground-subtle">→ detekcja</span>
      </figcaption>
      <div
        class="border-border grid min-h-16 place-items-center overflow-hidden rounded-md border bg-(--chrome)"
      >
        {#if preprocessedPng}
          <img
            class="h-auto max-h-80 w-full object-contain"
            src="data:image/png;base64,{preprocessedPng}"
            alt="ROI po preprocessingu"
          />
        {:else}
          <p class="text-foreground-muted px-4 py-6 text-center text-xs text-balance">
            Klatka odrzucona przed preprocessingiem (maska koloru)
          </p>
        {/if}
      </div>
    </figure>
  </div>
</section>
