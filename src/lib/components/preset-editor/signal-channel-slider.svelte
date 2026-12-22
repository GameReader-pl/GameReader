<script lang="ts">
  import { Input } from "#lib/components/ui/input/index.ts";
  import { Slider } from "#lib/components/ui/slider/index.ts";

  type Props = {
    /** Short visible label, e.g. `R` or `Odcień ±°`. */
    label: string;
    /** Accessible name of the number field; the slider gets `Suwak — …`. */
    ariaLabel: string;
    value: number;
    max: number;
    /** Commits a value: slider release, keyboard step or typed number. */
    onChange: (value: number) => void;
    /** The value being dragged, live; `null` once the drag ends. */
    onDraft?: (value: number | null) => void;
  };

  let { label, ariaLabel, value, max, onChange, onDraft }: Props = $props();

  // The thumb and the number follow the drag; only the commit waits for the
  // release, so a drag does not queue a backend preview per step.
  let draft = $state<number | null>(null);
  const shown = $derived(draft ?? value);

  function clamp(next: number): number {
    return Math.max(0, Math.min(max, Math.round(next) || 0));
  }

  function setDraft(next: number) {
    draft = clamp(next);
    onDraft?.(draft);
  }

  function commit(next: number) {
    draft = null;
    onDraft?.(null);
    onChange(clamp(next));
  }
</script>

<div class="flex items-center gap-2">
  <span class="text-foreground-muted w-20 shrink-0 text-xs">{label}</span>
  <Slider
    class="min-w-0 flex-1"
    type="single"
    min={0}
    {max}
    step={1}
    value={shown}
    commitOnRelease
    ariaLabel="Suwak — {ariaLabel}"
    onValueInput={(v) => setDraft(v as number)}
    onValueChange={(v) => commit(v as number)}
  />
  <Input
    type="number"
    size="sm"
    class="w-16"
    min={0}
    {max}
    value={shown}
    aria-label={ariaLabel}
    oninput={(e) => commit(Number((e.target as HTMLInputElement).value))}
  />
</div>
