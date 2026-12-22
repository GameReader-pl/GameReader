<script lang="ts">
  import ChevronDown from "@lucide/svelte/icons/chevron-down";
  import ChevronRight from "@lucide/svelte/icons/chevron-right";
  import ChevronUp from "@lucide/svelte/icons/chevron-up";
  import Copy from "@lucide/svelte/icons/copy";
  import Trash2 from "@lucide/svelte/icons/trash-2";
  import Eye from "@lucide/svelte/icons/eye";
  import { Switch } from "#lib/components/ui/switch/index.ts";
  import { Button } from "#lib/components/ui/button/index.ts";
  import type { PreprocessingStep } from "#lib/bindings.ts";
  import type { PipelineStep } from "./pipeline-model";
  import { catalogEntry } from "./preprocessing-catalog";
  import StepParamControl from "./step-param-control.svelte";

  type Props = {
    item: PipelineStep;
    index: number;
    count: number;
    previewing: boolean;
    onToggleEnabled: () => void;
    onUpdateStep: (step: PreprocessingStep) => void;
    onDelete: () => void;
    onDuplicate: () => void;
    onMove: (to: number) => void;
    onPreviewUpTo: () => void;
    onDragStart: () => void;
    onDragEnd: () => void;
    onDrop: () => void;
  };

  let {
    item,
    index,
    count,
    previewing,
    onToggleEnabled,
    onUpdateStep,
    onDelete,
    onDuplicate,
    onMove,
    onPreviewUpTo,
    onDragStart,
    onDragEnd,
    onDrop,
  }: Props = $props();

  let expanded = $state(false);
  const id = $props.id();
  let dragOver = $state(false);

  const entry = $derived(catalogEntry(item.step.kind));
  const fields = $derived(entry.fields(item.step));
  const Icon = $derived(entry.icon);
</script>

<div
  class="flex min-w-0 flex-col rounded-md border transition-colors {previewing
    ? 'border-border-strong bg-surface/50'
    : dragOver
      ? 'border-primary/60'
      : 'border-border'}"
  draggable="true"
  role="listitem"
  ondragstart={onDragStart}
  ondragend={() => {
    dragOver = false;
    onDragEnd();
  }}
  ondragover={(e) => {
    e.preventDefault();
    dragOver = true;
  }}
  ondragleave={() => (dragOver = false)}
  ondrop={(e) => {
    e.preventDefault();
    dragOver = false;
    onDrop();
  }}
>
  <div class="flex min-w-0 items-center gap-2 p-1.5">
    <button
      type="button"
      class="focus-visible:ring-ring hover:bg-surface flex min-h-9 min-w-0 flex-1 items-center gap-2 rounded px-1.5 text-left focus-visible:ring-2"
      onclick={() => (expanded = !expanded)}
      aria-expanded={expanded}
      aria-controls={id + "-step"}
    >
      <span class="text-foreground-muted w-4 shrink-0 text-xs tabular-nums">{index + 1}</span>
      <Icon class="text-foreground-muted size-4 shrink-0" />
      <span class="flex min-w-0 flex-1 flex-col">
        <span class="truncate text-sm font-medium">{entry.label}</span>
        {#if !item.enabled}
          <span class="text-foreground-muted text-xs">Pomijana</span>
        {:else if previewing}
          <span class="text-foreground-muted text-xs">Podgląd kończy się tutaj</span>
        {/if}
      </span>
      {#if expanded}<ChevronDown class="size-4 shrink-0" />{:else}<ChevronRight
          class="size-4 shrink-0"
        />{/if}
    </button>
    <Switch
      checked={item.enabled}
      onCheckedChange={onToggleEnabled}
      aria-label="Włącz operację {index + 1} — {entry.label}"
      title="Włącz lub pomiń"
    />
  </div>

  <div id={id + "-step"} hidden={!expanded}>
    {#if expanded}
      <div class="border-border flex flex-col gap-3 border-t px-3 py-2.5">
        <p class="text-foreground-muted text-sm leading-snug">{entry.blurb}</p>
        {#if fields.length > 0}
          <div class="grid gap-2">
            {#each fields as field (field.key)}
              <StepParamControl
                {field}
                value={entry.get(item.step, field.key)}
                onChange={(v) => onUpdateStep(entry.set(item.step, field.key, v))}
              />
            {/each}
          </div>
        {/if}
        <Button
          variant="outline"
          size="sm"
          class="self-start"
          aria-pressed={previewing}
          onclick={onPreviewUpTo}
        >
          <Eye class="size-4" />
          {previewing ? "Pokaż wynik całej obróbki" : "Pokaż obraz po tej operacji"}
        </Button>
        <div
          class="border-border flex flex-wrap items-center gap-1 border-t pt-2"
          role="group"
          aria-label="Kolejność i akcje operacji {index + 1}"
        >
          <Button
            variant="ghost"
            size="icon-sm"
            title="W górę"
            aria-label="Przenieś operację w górę"
            disabled={index === 0}
            onclick={() => onMove(index - 1)}
          >
            <ChevronUp class="size-4" />
          </Button>
          <Button
            variant="ghost"
            size="icon-sm"
            title="W dół"
            aria-label="Przenieś operację w dół"
            disabled={index === count - 1}
            onclick={() => onMove(index + 1)}
          >
            <ChevronDown class="size-4" />
          </Button>
          <Button variant="ghost" size="sm" title="Duplikuj" onclick={onDuplicate}>
            <Copy class="size-4" /> Duplikuj
          </Button>
          <Button
            variant="ghost"
            size="sm"
            class="hover:text-destructive"
            title="Usuń"
            onclick={onDelete}
          >
            <Trash2 class="size-4" /> Usuń
          </Button>
        </div>
      </div>
    {/if}
  </div>
</div>
