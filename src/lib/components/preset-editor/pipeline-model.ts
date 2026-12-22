// Pure helpers for the editor's pipeline representation. No Svelte / DOM deps —
// trivially unit-testable.
//
// The editor wraps each `PreprocessingStep` in a `PipelineStep` so the UI can
// carry a stable id (for drag reordering + keyed rendering) and an `enabled`
// flag (per-step bypass — a UI-only concern). Only enabled steps are sent to
// the backend / persisted.

import type { PreprocessingStep } from "#lib/bindings.ts";

export type PipelineStep = {
  id: string;
  enabled: boolean;
  step: PreprocessingStep;
};

function uid(): string {
  return crypto.randomUUID();
}

export function newPipelineStep(step: PreprocessingStep): PipelineStep {
  return { id: uid(), enabled: true, step };
}

/** Wrap raw steps (e.g. loaded from disk) as enabled pipeline steps. */
export function wrapSteps(steps: PreprocessingStep[]): PipelineStep[] {
  return steps.map(newPipelineStep);
}

/** Flatten to the backend representation — enabled steps only. */
export function toSteps(pipeline: PipelineStep[]): PreprocessingStep[] {
  return pipeline.filter((p) => p.enabled).map((p) => ({ ...p.step }));
}

/** Move an item within the pipeline, returning a new array. */
export function moveItem<T>(list: T[], from: number, to: number): T[] {
  if (from === to || from < 0 || to < 0 || from >= list.length || to >= list.length) {
    return list;
  }
  const next = [...list];
  const [item] = next.splice(from, 1);
  next.splice(to, 0, item);
  return next;
}
