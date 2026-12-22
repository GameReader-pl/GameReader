<script lang="ts">
  // A threshold shown and typed in pixels of the active screenshot's ROI crop,
  // stored as a share (`pixel-share.ts`). Without a known size it falls back to
  // the percent field older editors used, so nothing is guessed. A value is
  // committed on Enter or when the field loses focus.
  import { Input } from "#lib/components/ui/input/index.ts";
  import { parsePercent, percentValue } from "./signal-detection-model";
  import {
    ceilingPxFromShare,
    ceilingShareFromPx,
    floorPxFromShare,
    floorShareFromPx,
    heightMaxPxFromShare,
    heightMaxShareFromPx,
    heightMinPxFromShare,
    heightMinShareFromPx,
  } from "./pixel-share";

  const CODECS = {
    floor: { encode: floorShareFromPx, decode: floorPxFromShare },
    ceiling: { encode: ceilingShareFromPx, decode: ceilingPxFromShare },
    height_min: { encode: heightMinShareFromPx, decode: heightMinPxFromShare },
    height_max: { encode: heightMaxShareFromPx, decode: heightMaxPxFromShare },
  } as const;

  type Props = {
    /** Stored share; `null`/`undefined` means no limit when `optional`. */
    ratio: number | null | undefined;
    /** Pixels the share is of on the active screenshot; `null` when unknown. */
    size: number | null;
    /**
     * How the runtime reads the share: a mask floor rounds up, a mask ceiling
     * down; line heights use `line_appearance`'s inclusive comparison.
     */
    kind: "floor" | "ceiling" | "height_min" | "height_max";
    /** What the share is of, for the percent fallback: `obszaru`. */
    of: string;
    id?: string;
    ariaLabel?: string;
    /** Empty input clears the value (`onChange(null)`) instead of writing 0. */
    optional?: boolean;
    invalid?: boolean;
    /** Overrides the empty-field hint (`brak` for an optional field). */
    placeholder?: string;
    /** Percent step for the fallback field. */
    percentStep?: number;
    class?: string;
    onChange: (ratio: number | null) => void;
  };

  let {
    ratio,
    size,
    kind,
    of,
    id,
    ariaLabel,
    optional = false,
    invalid = false,
    percentStep = 0.01,
    placeholder,
    class: className = "w-20",
    onChange,
  }: Props = $props();

  const codec = $derived(CODECS[kind]);
  const pixels = $derived(size !== null && ratio != null ? codec.decode(ratio, size) : null);

  // What the author typed, kept until Enter or leaving the field commits it.
  let draft = $state("");
  let error = $state<string | null>(null);
  $effect(() => {
    draft = size !== null ? (pixels === null ? "" : String(pixels)) : percentValue(ratio);
    error = null;
  });

  const fieldId = $derived(id ?? `px-share-${kind}`);
  const describedBy = $derived(
    [`${fieldId}-unit`, error ? `${fieldId}-error` : null].filter(Boolean).join(" "),
  );

  function commitPixels() {
    if (size === null) return;
    const trimmed = draft.trim().replace(",", ".");
    if (trimmed === "") {
      error = null;
      onChange(optional ? null : 0);
      return;
    }
    const value = Number(trimmed);
    if (!Number.isFinite(value) || value < 0) {
      error = "Wpisz liczbę pikseli, 0 lub więcej.";
      return;
    }
    if (value > size) {
      error = `Obszar ma ${size} px — wpisz najwyżej ${size} px.`;
      return;
    }
    error = null;
    const next = codec.encode(Math.round(value), size);
    if (next !== ratio) onChange(next);
  }

  function commitPercent() {
    const share = parsePercent(draft);
    onChange(share ?? (optional ? null : 0));
  }
</script>

<span class="grid gap-1">
  <span class="inline-flex items-center gap-1.5">
    {#if size !== null}
      <Input
        id={fieldId}
        type="number"
        size="sm"
        class="{className} shrink-0 px-2"
        min={0}
        max={size}
        step={1}
        placeholder={placeholder ?? (optional ? "brak" : undefined)}
        aria-label={ariaLabel ? `${ariaLabel} (px)` : undefined}
        aria-describedby={describedBy}
        invalid={invalid || error !== null}
        value={draft}
        oninput={(e) => (draft = (e.target as HTMLInputElement).value)}
        onchange={commitPixels}
      />
      <span id="{fieldId}-unit" class="text-foreground-muted text-xs">px</span>
    {:else}
      <Input
        id={fieldId}
        type="number"
        size="sm"
        class="{className} shrink-0 px-2"
        min={0}
        max={100}
        step={percentStep}
        placeholder={placeholder ?? (optional ? "brak" : undefined)}
        aria-label={ariaLabel ? `${ariaLabel} (% ${of})` : undefined}
        aria-describedby={describedBy}
        {invalid}
        value={draft}
        oninput={(e) => (draft = (e.target as HTMLInputElement).value)}
        onchange={commitPercent}
      />
      <span id="{fieldId}-unit" class="text-foreground-muted text-xs">% {of}</span>
    {/if}
  </span>
  {#if error}
    <span id="{fieldId}-error" class="text-destructive text-xs" aria-live="polite">{error}</span>
  {/if}
</span>
