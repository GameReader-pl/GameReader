<script lang="ts">
  import TriangleAlert from "@lucide/svelte/icons/triangle-alert";

  interface Props {
    show: boolean;
  }

  let { show }: Props = $props();
</script>

{#if show}
  <div
    class="border-warning/40 text-warning flex items-start gap-2.5 rounded-md border px-3 py-2.5 text-sm"
    role="alert"
  >
    <TriangleAlert class="mt-0.5 size-4 shrink-0" aria-hidden="true" />
    <p class="text-pretty">OCR jest zajęty. Zatrzymaj sesję, aby użyć podglądu.</p>
  </div>
{/if}
