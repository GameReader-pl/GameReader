<script lang="ts">
  import { Label } from "#lib/components/ui/label/index.ts";
  import HelpHint from "./help-hint.svelte";
  import SignalModelControl from "./signal-model-control.svelte";
  import PxShareField from "./px-share-field.svelte";
  import type { SubtitleSignal } from "#lib/bindings.ts";

  type Props = {
    color: SubtitleSignal;
    /** 1-based position in its list. */
    number: number;
    /** Genitive name, e.g. `koloru 1`. */
    nameGenitive: string;
    /** The outline rule: only a mask colour has it. */
    showOutline?: boolean;
    /** The largest share: only a mask colour has it. */
    showMaximum?: boolean;
    /** The ROI's area on the active screenshot; the maximum is typed in its pixels. */
    areaPx?: number | null;
    onChange: (signal: SubtitleSignal) => void;
    onMatchPreview: (signal: SubtitleSignal | null) => void;
  };
  let {
    color,
    number,
    nameGenitive,
    showOutline = false,
    showMaximum = false,
    areaPx = null,
    onChange,
    onMatchPreview,
  }: Props = $props();

  const id = $props.id();

  function setMaximum(ratio: number | null) {
    const next: SubtitleSignal = { ...color };
    if (ratio === null) delete next.max_ratio;
    else next.max_ratio = ratio;
    onChange(next);
  }
</script>

<div class="grid min-w-0 gap-3">
  <SignalModelControl
    signal={color}
    name={nameGenitive}
    {number}
    {showOutline}
    showTolerance={false}
    {onChange}
    onPreview={onMatchPreview}
  />
  {#if showMaximum}
    <div class="flex items-center gap-2">
      <div class="flex items-center gap-1.5">
        <Label class="text-xs" for={id + "-max"}>Maksimum</Label>
        <HelpHint
          topic="Maksimum {nameGenitive}"
          text="Gdy ten kolor zajmuje więcej obszaru, to raczej niebo lub menu niż napis, więc obraz jest pomijany. Puste pole: bez limitu."
        />
      </div>
      <PxShareField
        id={id + "-max"}
        ratio={color.max_ratio}
        size={areaPx}
        kind="ceiling"
        of="obszaru"
        optional
        percentStep={0.1}
        onChange={setMaximum}
      />
    </div>
  {/if}
</div>
