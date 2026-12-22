<script lang="ts">
  import CircleAlert from "@lucide/svelte/icons/circle-alert";
  import CircleCheck from "@lucide/svelte/icons/circle-check";
  import ImagePlus from "@lucide/svelte/icons/image-plus";
  import type { FrameOutcome } from "./frame-outcome";
  import type { Frame, FrameLabel } from "./preset-editor-state.svelte";

  type Props = {
    frames: Frame[];
    activeFrameId: string | null;
    onSelectFrame: (id: string) => void;
    onAddFrames: () => void;
    addDisabled?: boolean;
    /** The author's answers, so a screenshot without a subtitle is easy to find. */
    labels?: Record<string, FrameLabel>;
    /** What a current test says about each screenshot; empty without one. */
    outcomes?: Record<string, FrameOutcome>;
  };

  let {
    frames,
    activeFrameId,
    onSelectFrame,
    onAddFrames,
    addDisabled = false,
    labels = {},
    outcomes = {},
  }: Props = $props();

  const LABEL_BADGE: Record<FrameLabel, string> = { text: "Napis", no_text: "Bez napisu" };
</script>

{#if frames.length > 0}
  <div
    class="flex shrink-0 items-center gap-2 overflow-x-auto p-1"
    role="group"
    aria-label="Zrzuty z gry"
  >
    {#each frames as frame, i (frame.id)}
      {@const active = activeFrameId === frame.id}
      {@const outcome = outcomes[frame.id]}
      <div class="grid shrink-0 justify-items-center gap-0.5">
        <button
          type="button"
          class="focus-visible:ring-ring relative shrink-0 overflow-hidden rounded-md border-2 outline-none transition-colors focus-visible:ring-2 {active
            ? 'border-accent'
            : 'border-border hover:border-border-strong'}"
          aria-pressed={active}
          aria-label="Zrzut {i + 1}: {frame.originLabel}{outcome ? `, ${outcome.text}` : ''}"
          title="{frame.originLabel} · {frame.width}×{frame.height}"
          onclick={() => onSelectFrame(frame.id)}
        >
          <img
            src={frame.thumbBlobUrl}
            alt=""
            class="h-10 w-18 object-cover [@media(min-height:50rem)]:h-14 [@media(min-height:50rem)]:w-24"
            draggable="false"
          />
          {#if labels[frame.id]}
            <span
              class="absolute bottom-0.5 left-0.5 rounded-sm bg-black/75 px-1 text-xs text-white"
              data-testid="frame-label-badge">{LABEL_BADGE[labels[frame.id]]}</span
            >
          {/if}
          {#if outcome && outcome.tone !== "neutral"}
            <span class="bg-background absolute top-0.5 right-0.5 rounded-full p-0.5">
              {#if outcome.tone === "ok"}
                <CircleCheck class="text-success size-3.5" aria-hidden="true" />
              {:else}
                <CircleAlert class="text-warning size-3.5" aria-hidden="true" />
              {/if}
            </span>
          {/if}
        </button>
        <!-- The test's verdict in words, so the strip reads without hovering. -->
        <span
          class="max-w-24 truncate text-[0.6875rem] leading-tight {outcome?.tone === 'problem'
            ? 'text-warning'
            : outcome?.tone === 'ok'
              ? 'text-success'
              : 'text-foreground-muted'}"
          aria-hidden="true"
          data-testid="frame-outcome-text">{outcome?.text ?? frame.originLabel}</span
        >
      </div>
    {/each}
    <button
      type="button"
      class="border-border text-foreground-muted hover:border-border-strong hover:text-foreground focus-visible:ring-ring flex size-11 shrink-0 items-center justify-center rounded-md border border-dashed outline-none focus-visible:ring-2 disabled:opacity-50"
      aria-label="Dodaj zrzuty"
      data-tooltip="Dodaj zrzuty"
      disabled={addDisabled}
      onclick={onAddFrames}
    >
      <ImagePlus class="size-5" />
    </button>
  </div>
{/if}
