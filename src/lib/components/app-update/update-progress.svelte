<script lang="ts">
  import { Progress } from "#lib/components/ui/progress/index.ts";
  import { formatBytes } from "#lib/stores/install-actions.svelte.ts";
  import type { UpdateView } from "./describe-update";

  let { progress }: { progress: NonNullable<UpdateView["progress"]> } = $props();

  const amount = $derived(
    progress.total
      ? `${formatBytes(progress.downloaded)} / ${formatBytes(progress.total)}`
      : formatBytes(progress.downloaded),
  );
</script>

<div class="flex flex-col gap-1.5">
  <Progress
    aria-label="Pobieranie aktualizacji"
    value={progress.total ? progress.downloaded : null}
    max={progress.total ?? 100}
    indeterminate={!progress.total}
  />
  <p class="text-foreground-muted font-mono text-xs tabular-nums">{amount}</p>
</div>
