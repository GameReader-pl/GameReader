<script lang="ts">
  import RotateCcw from "@lucide/svelte/icons/rotate-ccw";
  import { Button } from "#lib/components/ui/button/index.ts";
  import { appUpdateStore } from "#lib/stores/app-update.svelte.ts";
  import type { UpdateActionKind, UpdateView } from "./describe-update";

  /** The button for the next update step, shared by every update surface. */
  let { action }: { action: NonNullable<UpdateView["action"]> } = $props();

  const uid = $props.id();

  const RUN: Record<UpdateActionKind, () => Promise<void>> = {
    check: appUpdateStore.check,
    download: appUpdateStore.download,
    install: appUpdateStore.install,
  };
</script>

<div class="flex flex-col items-end gap-1">
  <Button
    size="sm"
    variant={action.kind === "check" ? "ghost" : "default"}
    disabled={appUpdateStore.busy || action.disabledReason !== null}
    aria-describedby={action.disabledReason ? `${uid}-reason` : undefined}
    onclick={() => void RUN[action.kind]()}
  >
    {#if action.kind === "check"}
      <RotateCcw class="size-3.5" aria-hidden="true" />
    {/if}
    {action.label}
  </Button>
  {#if action.disabledReason}
    <p id="{uid}-reason" class="text-foreground-muted text-xs">{action.disabledReason}</p>
  {/if}
</div>
