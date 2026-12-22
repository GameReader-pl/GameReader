<script lang="ts">
  import { currentUpdateView } from "#lib/components/app-update/current-update-view.ts";
  import UpdateAction from "#lib/components/app-update/update-action.svelte";
  import UpdateError from "#lib/components/app-update/update-error.svelte";
  import UpdateProgress from "#lib/components/app-update/update-progress.svelte";
  import { Switch } from "#lib/components/ui/switch/index.ts";
  import { settingsStore } from "#lib/stores/settings.svelte.ts";

  const uid = $props.id();

  const view = $derived(currentUpdateView());
</script>

<section class="setting-row flex flex-col gap-3">
  <div class="flex items-center justify-between gap-4">
    <div>
      <span id="{uid}-label" class="text-foreground font-medium">
        Sprawdzaj aktualizacje automatycznie
      </span>
      <p id="{uid}-description" class="text-foreground-muted text-xs">
        Przy starcie i co godzinę. Pobieranie zaczyna się dopiero na Twoje polecenie.
      </p>
    </div>
    <Switch
      aria-labelledby="{uid}-label"
      aria-describedby="{uid}-description"
      disabled={view?.supported === false}
      checked={settingsStore.state?.system.check_updates_automatically ?? false}
      onCheckedChange={(checked) =>
        settingsStore.updateSystem({ check_updates_automatically: checked })}
    />
  </div>

  {#if view}
    <div class="flex items-start justify-between gap-4">
      <div class="flex min-w-0 flex-1 flex-col gap-1">
        <p class="text-foreground text-sm" aria-live="polite">{view.title}</p>
        <p class="text-foreground-muted text-xs">Używasz wersji {view.currentVersion}</p>
        {#if view.detail}
          <p class="text-foreground-muted text-xs">{view.detail}</p>
        {/if}
        {#if view.progress}
          <div class="max-w-sm pt-1"><UpdateProgress progress={view.progress} /></div>
        {/if}
        {#if view.error}
          <UpdateError message={view.error} offerStore={view.offerStore} />
        {/if}
      </div>
      {#if view.action}
        <UpdateAction action={view.action} />
      {/if}
    </div>
  {/if}
</section>
