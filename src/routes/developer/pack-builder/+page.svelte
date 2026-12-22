<script lang="ts">
  import "#lib/components/pack-builder/pack-studio.css";
  import { onDestroy } from "svelte";
  import ArrowLeft from "@lucide/svelte/icons/arrow-left";
  import ArrowRight from "@lucide/svelte/icons/arrow-right";
  import CircleAlert from "@lucide/svelte/icons/circle-alert";
  import CircleCheck from "@lucide/svelte/icons/circle-check";
  import Info from "@lucide/svelte/icons/info";
  import { Button } from "#lib/components/ui/button/index.ts";
  import StepHeader from "#lib/components/pack-builder/step-header.svelte";
  import StepFolder from "#lib/components/pack-builder/step-folder.svelte";
  import StepPreset from "#lib/components/pack-builder/step-preset.svelte";
  import StepSubtitles from "#lib/components/pack-builder/step-subtitles.svelte";
  import StepAudio from "#lib/components/pack-builder/step-audio.svelte";
  import StepManifest from "#lib/components/pack-builder/step-manifest.svelte";
  import StepCover from "#lib/components/pack-builder/step-cover.svelte";
  import StepSettings from "#lib/components/pack-builder/step-settings.svelte";
  import StepValidation from "#lib/components/pack-builder/step-validation.svelte";
  import StepBuild from "#lib/components/pack-builder/step-build.svelte";
  import DistributionSheet from "#lib/components/pack-builder/distribution-sheet.svelte";
  import { unsavedWork } from "#lib/stores/unsaved-work.svelte.ts";
  import { PackWizardState, STEPS } from "#lib/components/pack-builder/wizard-state.svelte.ts";
  import {
    stageBlockReason,
    stageCanAdvance,
    stageIsOptional,
    stageNeedsAttention,
    stageOutstanding,
    stageSettled,
  } from "#lib/components/pack-builder/stage-status.ts";

  const wizard = new PackWizardState();
  wizard.attachListeners();

  let distributionOpen = $state(false);

  const validationPasses = $derived(
    wizard.validationReport !== null && wizard.validationReport.errors.length === 0,
  );

  const canAdvance = $derived(stageCanAdvance(wizard, wizard.step.id));

  const outstanding = $derived(stageOutstanding(wizard, wizard.step.id));
  const optionalStage = $derived(stageIsOptional(wizard.step.id));
  const blockReason = $derived(stageBlockReason(wizard, wizard.step.id));
  /**
   * Why the build CTA is disabled. Without this the stage falls back to the
   * generic "do ukończenia etapu" line, which names the archive as the missing
   * piece while the real blocker is a stale or failed validation — the button
   * then looks broken rather than gated.
   */
  const buildBlocked = $derived.by(() => {
    if (wizard.step.id !== "build" || wizard.building) return null;
    if (!validationPasses) {
      return wizard.validationReport
        ? "Walidacja zgłasza błędy — popraw je w etapie Walidacja."
        : "Uruchom etap Walidacja, aby odblokować budowę voicepacka.";
    }
    if (!wizard.outPath) return "Wybierz lokalizację zapisu, aby zbudować voicepack.";
    return null;
  });
  function next() {
    if (!canAdvance) return;
    void wizard.next();
  }

  function back() {
    void wizard.back();
  }

  async function startBuild() {
    if (!wizard.outPath) return;
    if (!validationPasses) {
      wizard.buildError = "Walidacja musi przejść bez błędów przed budową.";
      return;
    }
    if (!wizard.folderPath) return;
    await wizard.build(wizard.outPath);
  }

  onDestroy(() => wizard.detachListeners());

  const unsaved = $derived(wizard.subtitlesDirty || wizard.pendingPreset !== null);
  $effect(() => (unsaved ? unsavedWork.hold() : undefined));

  // Each stage is a fresh screen but the pane keeps its scroll offset, so a
  // stepper jump could land mid-list with the stage intro scrolled away.
  // Written through `scrollTop` rather than `scrollTo`, which jsdom-based
  // component tests would otherwise have to stub.
  let body = $state<HTMLElement | null>(null);
  $effect(() => {
    void wizard.stepIndex;
    if (body) body.scrollTop = 0;
  });
</script>

<div class="pack-studio">
  <StepHeader
    stepIndex={wizard.stepIndex}
    furthestStep={wizard.furthestStep}
    busy={wizard.busy || wizard.building}
    goTo={(step) => void wizard.goTo(step)}
    {wizard}
  />

  <div class="studio-main">
    <!--
    The step's own scroll pane, and the only place scrolling should happen.
    It must have a *definite* height, not just grow with its content: stages
    size themselves with `flex-1` and put a bounded pane (a `VirtualList`, a
    readout, a report) inside, so the pane needs a frame to fill rather than a
    height derived from its own content. Steps that are merely long (Walidacja's
    issue lists, Manifest's form) scroll here instead of pushing the stepper and
    the action bar off screen.
  -->
    <div class="studio-body scrollbar-thin" bind:this={body}>
      {#if wizard.step.id === "workspace"}
        <StepFolder {wizard} />
      {:else if wizard.step.id === "preset"}
        <StepPreset {wizard} />
      {:else if wizard.step.id === "subtitles"}
        <StepSubtitles {wizard} />
      {:else if wizard.step.id === "audio"}
        <StepAudio {wizard} />
      {:else if wizard.step.id === "manifest"}
        <StepManifest {wizard} />
      {:else if wizard.step.id === "cover"}
        <StepCover {wizard} onSkip={() => void wizard.goTo("settings")} />
      {:else if wizard.step.id === "settings"}
        <StepSettings {wizard} />
      {:else if wizard.step.id === "validation"}
        <StepValidation {wizard} />
      {:else if wizard.step.id === "build"}
        <StepBuild {wizard} onOpenDistribution={() => (distributionOpen = true)} />
      {/if}
    </div>

    {#if blockReason}
      <div class="studio-readiness" data-tone="accent" role="status" aria-live="polite">
        <span
          class="border-current size-3.5 shrink-0 animate-spin rounded-full border-2 border-t-transparent"
        ></span>
        <span>{blockReason}</span>
      </div>
    {:else if buildBlocked}
      <div class="studio-readiness" data-tone="muted" role="status">
        <Info class="size-3.5 shrink-0" />
        <span>{buildBlocked}</span>
      </div>
    {:else if outstanding}
      <!-- A failure (failed validation, unreadable clips) is never framed as
           outstanding work: it keeps its own tone and line, because "do
           ukończenia etapu" tells the author to finish something they cannot
           finish. Unfinished work keeps the warning tone. -->
      {#if stageNeedsAttention(wizard, wizard.step.id)}
        <div class="studio-readiness" data-tone="destructive" role="alert">
          <CircleAlert class="size-3.5 shrink-0" />
          <span>{outstanding}</span>
        </div>
      {:else}
        <div class="studio-readiness" data-tone={optionalStage ? "muted" : "warning"} role="status">
          {#if optionalStage}
            <Info class="size-3.5 shrink-0" />
            <span>
              {#if wizard.step.id === "cover"}
                Okładka jest opcjonalna — możesz ją pominąć i wrócić później.
              {:else}
                Ustawienia voicepacka są opcjonalne — bez nich voicepack użyje ustawień aplikacji.
              {/if}
            </span>
          {:else}
            <CircleAlert class="size-3.5 shrink-0" />
            <span>{outstanding}</span>
          {/if}
        </div>
      {/if}
    {:else}
      <!-- Nothing outstanding still gets a line. The strip is part of the
           frame, so dropping it here would move the commit bar up under the
           author's cursor at the exact moment a stage completes. -->
      <div class="studio-readiness" data-tone="success" role="status">
        <CircleCheck class="size-3.5 shrink-0" />
        <span>{stageSettled(wizard, wizard.step.id)}</span>
      </div>
    {/if}

    <div class="studio-footer">
      <Button
        variant="outline"
        onclick={back}
        disabled={wizard.stepIndex === 0 || wizard.busy || wizard.building}
        data-tooltip="Wróć do poprzedniego kroku"
      >
        <ArrowLeft class="size-4" /> Wstecz
      </Button>
      <div class="flex items-center gap-3">
        {#if wizard.step.id === "validation" && wizard.validationReport && wizard.validationReport.warnings.length > 0 && !wizard.warningsAcknowledged}
          <span class="text-warning text-sm">Potwierdź ostrzeżenia, aby kontynuować</span>
        {/if}
        {#if wizard.step.id === "build"}
          <Button
            onclick={startBuild}
            disabled={wizard.building || !wizard.outPath || !wizard.folderPath || !validationPasses}
            size="lg"
            data-tooltip="Zbuduj voicepack ZIP z zawartością folderu"
          >
            {#if wizard.building}
              <span
                class="border-current size-4 animate-spin rounded-full border-2 border-t-transparent"
              ></span>
              Budowanie…
            {:else}
              <ArrowRight class="size-4" />
              {wizard.buildResult ? "Zbuduj ponownie" : "Zbuduj voicepack"}
            {/if}
          </Button>
        {:else}
          <div class="studio-next-context">
            <p>Następny etap</p>
            <p>{STEPS[wizard.stepIndex + 1]?.label}</p>
          </div>
          <Button
            onclick={next}
            disabled={!canAdvance}
            size="lg"
            data-tooltip={canAdvance
              ? "Przejdź do następnego etapu"
              : outstanding || "Ukończ bieżący etap, aby przejść dalej"}
          >
            Dalej <ArrowRight class="size-4" />
          </Button>
        {/if}
      </div>
    </div>
  </div>
</div>

<DistributionSheet {wizard} open={distributionOpen} onOpenChange={(v) => (distributionOpen = v)} />
