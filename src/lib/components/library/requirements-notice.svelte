<script lang="ts">
  import { openUrl } from "@tauri-apps/plugin-opener";
  import TriangleAlert from "@lucide/svelte/icons/triangle-alert";
  import ExternalLink from "@lucide/svelte/icons/external-link";
  import ChevronDown from "@lucide/svelte/icons/chevron-down";
  import { Button } from "#lib/components/ui/button/index.ts";
  import { cn } from "#lib/utils.ts";
  import { destructive as destructiveToast } from "#lib/stores/toast.svelte.ts";
  import type { ManifestRequirement } from "#lib/bindings.ts";

  type Props = { requirements: ManifestRequirement[] };
  let { requirements }: Props = $props();

  // Collapsed by default: the summary line says enough until the player cares.
  let expanded = $state(false);
  const listId = $props.id();

  async function open(url: string) {
    try {
      await openUrl(url);
    } catch (e) {
      destructiveToast("Nie udało się otworzyć linku", String(e));
    }
  }
</script>

<!--
  The pack author's extra requirements appear in Session before the player starts.
-->
<section class="bg-card border-warning/40 rounded border" aria-label="Wymagania dodatkowe">
  <button
    type="button"
    class="hover:bg-surface/50 flex w-full items-center gap-3 py-3 pr-4 pl-4 text-left transition-colors duration-150"
    aria-expanded={expanded}
    aria-controls={listId}
    onclick={() => (expanded = !expanded)}
  >
    <TriangleAlert class="text-warning size-5 shrink-0" aria-hidden="true" />
    <span class="flex min-w-0 flex-1 flex-col">
      <span class="text-foreground text-sm font-semibold">Przed uruchomieniem sesji</span>
      <span class="text-foreground-muted text-xs">
        Voicepack nie zadziała poprawnie bez tych ustawień lub zależności.
      </span>
    </span>
    <ChevronDown
      class={cn(
        "text-foreground-muted size-4 shrink-0 transition-transform duration-150",
        expanded && "rotate-180",
      )}
      aria-hidden="true"
    />
  </button>
  {#if expanded}
    <ul id={listId} class="flex flex-col gap-3 pr-5 pb-4 pl-12">
      {#each requirements as req, i (i)}
        <li class="flex items-start justify-between gap-4">
          <div class="flex min-w-0 flex-col gap-0.5">
            <h3 class="text-foreground text-sm font-bold">{req.name}</h3>
            <p class="text-foreground text-sm leading-relaxed">{req.description}</p>
          </div>
          {#if req.url}
            <Button
              variant="outline"
              size="sm"
              class="shrink-0"
              onclick={() => open(req.url!)}
              aria-label={`Otwórz ${req.name} w przeglądarce`}
              data-tooltip={`Pobierz ${req.name} z zewnętrznego źródła`}
            >
              <ExternalLink class="size-3.5" />
              Pobierz
            </Button>
          {/if}
        </li>
      {/each}
    </ul>
  {/if}
</section>
