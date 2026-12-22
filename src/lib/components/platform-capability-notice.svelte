<script lang="ts">
  import { platformStore } from "#lib/stores/platform.svelte.ts";
  import { Button } from "#lib/components/ui/button/index.ts";
  import { cn } from "#lib/utils.ts";

  type Props = {
    class?: string;
    compact?: boolean;
  };

  let { class: className, compact = false }: Props = $props();
</script>

{#if platformStore.loading && !platformStore.loaded}
  <p role="status" class={cn("text-foreground-muted text-xs", className)} aria-live="polite">
    Sprawdzanie możliwości platformy…
  </p>
{:else if platformStore.error}
  <div
    role="alert"
    class={cn(
      "border-warning/40 border-l-2 text-warning flex flex-col gap-2 rounded-md border px-3 py-2 text-xs",
      className,
    )}
  >
    <p>
      Nie udało się odczytać możliwości tej platformy. Akcje wymagające informacji o systemie
      pozostają wyłączone.
    </p>
    {#if !compact}
      <p class="text-warning/80 break-words font-mono text-[11px]">{platformStore.error}</p>
    {/if}
    <Button
      variant="outline"
      size="xs"
      class="border-warning/40 text-warning hover:bg-warning/10 w-fit"
      onclick={() => void platformStore.reload()}
    >
      Spróbuj ponownie
    </Button>
  </div>
{/if}
