<script lang="ts">
  import CatalogGrid from "#lib/components/library/catalog-grid.svelte";
  import EmptyState from "#lib/components/shell/empty-state.svelte";
  import PackageOpen from "@lucide/svelte/icons/package-open";
  import Search from "@lucide/svelte/icons/search";
  import CircleAlert from "@lucide/svelte/icons/circle-alert";
  import { discoverStore } from "#lib/stores/library.svelte.ts";
  import { goto } from "$app/navigation";
  import { ROUTES } from "#lib/routes.ts";

  const items = $derived(discoverStore.items);
  const search = $derived(discoverStore.search.trim());
  const hasSourceFilter = $derived(discoverStore.repositoryIds.size > 0);
</script>

<div class="flex flex-col gap-6 p-6 lg:p-8">
  {#if items.length === 0}
    {#if discoverStore.loading}
      <div class="text-foreground-muted flex flex-1 items-center justify-center py-20 text-sm">
        Ładowanie…
      </div>
    {:else}
      <div class="flex flex-1 items-center justify-center py-12">
        {#if discoverStore.error}
          <EmptyState
            icon={CircleAlert}
            title="Nie udało się wczytać voicepacków"
            ctaLabel="Spróbuj ponownie"
            onCta={() => void discoverStore.resetAndQuery()}
            messageRole="alert"
          />
        {:else if search || hasSourceFilter}
          <EmptyState
            icon={Search}
            title={search ? `Brak wyników dla „${search}”` : "Brak wyników w tym źródle"}
            ctaLabel={hasSourceFilter ? "Wyczyść filtry" : "Wyczyść wyszukiwanie"}
            onCta={() => discoverStore.resetFilters()}
            messageRole="status"
          />
        {:else}
          <EmptyState
            icon={PackageOpen}
            title="Biblioteka jest pusta"
            description="Dodaj repozytorium lub użyj opcji „Importuj paczkę ZIP” w zakładce Sesja."
            ctaLabel="Dodaj repozytorium"
            onCta={() => goto(ROUTES.repositoriesAdd)}
          />
        {/if}
      </div>
    {/if}
  {:else}
    <CatalogGrid />
  {/if}
</div>
