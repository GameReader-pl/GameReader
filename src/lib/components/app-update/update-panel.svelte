<script lang="ts">
  import type { UpdateView } from "./describe-update";
  import UpdateAction from "./update-action.svelte";
  import UpdateError from "./update-error.svelte";
  import UpdateProgress from "./update-progress.svelte";

  let { view }: { view: UpdateView } = $props();

  const notes = $derived(view.update?.notes?.trim());
</script>

<div class="flex flex-col gap-3 p-4">
  <div class="flex flex-col gap-0.5">
    <h2 class="text-foreground text-sm font-semibold" aria-live="polite">{view.title}</h2>
    <p class="text-foreground-muted text-xs">Używasz wersji {view.currentVersion}</p>
  </div>

  {#if notes}
    <section aria-label="Co nowego" class="border-border border-t pt-3">
      <!-- Plain text on purpose: the notes come from outside the app. -->
      <p
        class="scrollbar-thin text-foreground-muted max-h-48 overflow-y-auto text-sm leading-relaxed whitespace-pre-line wrap-anywhere"
      >
        {notes}
      </p>
    </section>
  {/if}

  {#if view.progress}
    <UpdateProgress progress={view.progress} />
  {/if}
  {#if view.detail}
    <p class="text-foreground-muted text-xs leading-relaxed">{view.detail}</p>
  {/if}
  {#if view.error}
    <UpdateError message={view.error} offerStore={view.offerStore} />
  {/if}
  {#if view.action}
    <UpdateAction action={view.action} />
  {/if}
</div>
