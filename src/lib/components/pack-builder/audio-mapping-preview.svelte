<script lang="ts">
  import type { AudioScanSummary } from "#lib/bindings.ts";
  import ListChecks from "@lucide/svelte/icons/list-checks";
  import ArrowRight from "@lucide/svelte/icons/arrow-right";
  let { scan }: { scan: AudioScanSummary } = $props();
  const basename = (path: string) => path.split(/[\\/]/).pop() ?? path;
</script>

<div class="flex min-h-0 flex-1 flex-col">
  <div class="studio-toolbar">
    <ListChecks class="text-accent size-3.5 shrink-0" />
    <span class="text-sm font-semibold">Sprawdź powiązania przed importem</span>
    <span class="studio-tag" data-tone="accent">{scan.matched.toLocaleString("pl-PL")} par</span>
    <span class="studio-tail">
      {#if scan.matched > scan.preview.length}
        pokazano pierwszych {scan.preview.length}
      {:else}
        pełny podgląd
      {/if}
    </span>
  </div>
  <div class="min-h-0 flex-1 overflow-auto">
    <table
      aria-label="Podgląd powiązań nagrań z napisami"
      class="min-w-[520px] w-full table-fixed text-left text-sm"
    >
      <thead class="studio-table-heading sticky top-0">
        <tr>
          <th class="w-[38%] px-4 py-2 font-medium">Plik źródłowy</th>
          <th class="w-6 px-0 py-2"></th>
          <th class="w-[24%] px-3 py-2 font-medium">Docelowe ID</th>
          <th class="px-3 py-2 font-medium">Napis</th>
        </tr>
      </thead>
      <tbody>
        {#each scan.preview as pair (pair.id)}
          <tr class="studio-data-row border-border/60 border-t">
            <td class="truncate px-4 py-2 font-mono" title={pair.source}>{basename(pair.source)}</td
            >
            <td class="px-0 py-2"><ArrowRight class="studio-dim size-3" /></td>
            <td class="px-3 py-2" title={pair.id}
              ><span class="block truncate font-mono">{pair.id}</span
              >{#if pair.replaces_existing}<span class="mt-1 block text-sm text-warning"
                  >Zastąpi istniejący klip</span
                >{/if}</td
            >
            <td class="truncate px-3 py-2" title={pair.text}>{pair.text}</td>
          </tr>
        {/each}
      </tbody>
    </table>
  </div>
</div>
