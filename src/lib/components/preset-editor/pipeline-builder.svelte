<script lang="ts">
  import Trash2 from "@lucide/svelte/icons/trash-2";
  import { Button } from "#lib/components/ui/button/index.ts";
  import type { PreprocessingStep } from "#lib/bindings.ts";
  import { catalogEntry, type StepKind } from "./preprocessing-catalog";
  import { toSteps, type PipelineStep } from "./pipeline-model";
  import { matchingTemplate, TEMPLATES } from "./pipeline-templates";
  import AdvancedSettings from "./advanced-settings.svelte";
  import PipelineStepCard from "./pipeline-step-card.svelte";
  import AddStepMenu from "./add-step-menu.svelte";

  type Props = {
    pipeline: PipelineStep[];
    previewUpToIndex: number | null;
    onAdd: (kind: StepKind) => void;
    onApplyTemplate: (steps: PreprocessingStep[]) => void;
    onToggleEnabled: (index: number) => void;
    onUpdateStep: (index: number, step: PreprocessingStep) => void;
    onDelete: (index: number) => void;
    onDuplicate: (index: number) => void;
    onMove: (from: number, to: number) => void;
    onPreviewUpTo: (index: number | null) => void;
    onClear: () => void;
  };

  let {
    pipeline,
    previewUpToIndex,
    onAdd,
    onApplyTemplate,
    onToggleEnabled,
    onUpdateStep,
    onDelete,
    onDuplicate,
    onMove,
    onPreviewUpTo,
    onClear,
  }: Props = $props();

  const id = $props.id();
  const steps = $derived(toSteps(pipeline));
  const current = $derived(matchingTemplate(steps));

  // Trying a ready-made set replaces the author's own one, so keep it at hand
  // until they close this section.
  let ownSteps = $state.raw<PreprocessingStep[] | null>(null);
  const showOwn = $derived(current === null || ownSteps !== null);

  function applyTemplate(next: PreprocessingStep[]) {
    if (current === null) ownSteps = steps;
    onApplyTemplate(next);
  }

  let dragFrom = $state<number | null>(null);

  function handleDrop(to: number) {
    if (dragFrom !== null && dragFrom !== to) onMove(dragFrom, to);
    dragFrom = null;
  }
</script>

{#snippet option(value: string, label: string, blurb: string, checked: boolean, pick: () => void)}
  <label
    class="has-focus-visible:ring-ring flex cursor-pointer items-start gap-3 rounded-md border px-3 py-2.5 transition-colors has-focus-visible:ring-2 {checked
      ? 'border-accent bg-accent-soft'
      : 'border-border hover:bg-surface'}"
  >
    <input
      type="radio"
      name="{id}-template"
      class="accent-accent mt-0.5 size-4 shrink-0 outline-none"
      {value}
      {checked}
      onchange={pick}
    />
    <span class="grid min-w-0 gap-0.5">
      <span class="text-sm font-medium">{label}</span>
      <span class="text-foreground-muted text-xs">{blurb}</span>
    </span>
  </label>
{/snippet}

<section class="grid min-w-0 gap-4">
  <fieldset class="grid min-w-0 gap-1.5">
    <legend class="mb-2 text-sm font-semibold">Co przeszkadza w odczycie?</legend>
    {#each TEMPLATES as template (template.id)}
      {@render option(
        template.id,
        template.label,
        template.blurb,
        current?.id === template.id,
        () => applyTemplate(template.steps()),
      )}
    {/each}
    {#if showOwn}
      {@render option(
        "own",
        "Własny zestaw",
        "Operacje wybrane w dokładnych ustawieniach.",
        current === null,
        () => ownSteps && onApplyTemplate(ownSteps),
      )}
    {/if}
  </fieldset>

  <AdvancedSettings
    section="pipeline"
    inUse={pipeline
      .filter((item) => item.enabled)
      .map((item) => catalogEntry(item.step.kind).label.toLowerCase())}
  >
    <div class="grid gap-3">
      <p class="text-foreground-muted text-sm">
        Operacje działają od góry do dołu. Otwórz operację, aby zmienić jej siłę, kolejność lub
        zobaczyć obraz po niej.
      </p>
      {#if pipeline.length > 0}
        <div role="list" aria-label="Operacje na obrazie" class="grid gap-1.5">
          {#each pipeline as item, i (item.id)}
            <PipelineStepCard
              {item}
              index={i}
              count={pipeline.length}
              previewing={previewUpToIndex === i}
              onToggleEnabled={() => onToggleEnabled(i)}
              onUpdateStep={(step) => onUpdateStep(i, step)}
              onDelete={() => onDelete(i)}
              onDuplicate={() => onDuplicate(i)}
              onMove={(to) => onMove(i, to)}
              onPreviewUpTo={() => onPreviewUpTo(previewUpToIndex === i ? null : i)}
              onDragStart={() => (dragFrom = i)}
              onDragEnd={() => (dragFrom = null)}
              onDrop={() => handleDrop(i)}
            />
          {/each}
        </div>
      {/if}
      <AddStepMenu {onAdd} />
      {#if pipeline.length > 0}
        <Button
          variant="ghost"
          size="sm"
          class="hover:text-destructive justify-self-end"
          onclick={onClear}
        >
          <Trash2 /> Usuń wszystkie
        </Button>
      {/if}
    </div>
  </AdvancedSettings>
</section>
