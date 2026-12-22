<script lang="ts">
  import Check from "@lucide/svelte/icons/check";
  import { STEPS, type StepId } from "./wizard-state.svelte";
  import { stageSignal } from "./stage-status";
  import type { PackWizardState } from "./wizard-state.svelte";

  let {
    stepIndex,
    furthestStep,
    goTo,
    busy = false,
    wizard,
  }: {
    stepIndex: number;
    furthestStep: number;
    goTo: (step: StepId) => void;
    busy?: boolean;
    wizard: PackWizardState;
  } = $props();
</script>

<nav aria-label="Etapy tworzenia voicepacka" class="studio-steps">
  <ol class="studio-steps-track scrollbar-thin">
    {#each STEPS as step, i (step.id)}
      {@const signal = stageSignal(wizard, step.id, i, stepIndex)}
      <li class="studio-steps-node" data-state={signal.state}>
        <button
          type="button"
          onclick={() => goTo(step.id)}
          disabled={i > furthestStep || busy}
          aria-current={stepIndex === i ? "step" : undefined}
          aria-label={signal.detail ? `${step.label} — ${signal.detail}` : step.label}
          title={signal.detail ? `${step.label} — ${signal.detail}` : step.label}
          class="studio-steps-btn"
        >
          <span class="studio-steps-circle">
            {#if signal.state === "done"}
              <Check class="size-4" />
            {/if}
          </span>
          <span class="studio-steps-label">{step.label}</span>
        </button>
      </li>
    {/each}
  </ol>
</nav>
