<script lang="ts">
  // One "od … do …" range, in pixels or (without a screenshot) percent. Every
  // range in the editor uses it, so they look and behave the same: a value is
  // committed on Enter or when the field loses focus, never per keystroke, and
  // a range that does not make sense is explained instead of being swapped or
  // clamped behind the author's back.
  import { Input } from "#lib/components/ui/input/index.ts";

  type Props = {
    id: string;
    /** Accessible names of the two fields, e.g. `Minimum: warunek 1`. */
    fromAria: string;
    toAria: string;
    from: number | null;
    to: number | null;
    unit: "px" | "%";
    /** Largest value that makes sense: the area's pixels, or 100%. */
    max: number;
    step?: number;
    /** An empty field means "no limit" instead of an error. */
    fromOptional?: boolean;
    toOptional?: boolean;
    toPlaceholder?: string;
    /** Shown under the fields, e.g. the matching share of the area height. */
    hint?: string | null;
    /** A problem with the stored values, shown when the typed ones are fine. */
    storedError?: string | null;
    inputClass?: string;
    onCommit: (from: number | null, to: number | null) => void;
  };

  let {
    id,
    fromAria,
    toAria,
    from,
    to,
    unit,
    max,
    step = 1,
    fromOptional = false,
    toOptional = false,
    toPlaceholder,
    hint = null,
    storedError = null,
    inputClass = "w-[4.75rem]",
    onCommit,
  }: Props = $props();

  const format = (value: number | null) =>
    value === null ? "" : String(Math.round(value * 10_000) / 10_000);

  let fromDraft = $state("");
  let toDraft = $state("");
  let typedError = $state<string | null>(null);

  // The stored values win whenever they change, including after a commit.
  $effect(() => {
    fromDraft = format(from);
    toDraft = format(to);
    typedError = null;
  });

  const unitText = $derived(unit === "px" ? "px" : "%");
  const withUnit = (value: number) => (unit === "px" ? `${format(value)} px` : `${format(value)}%`);
  const error = $derived(typedError ?? storedError);

  type Parsed = { value: number | null } | { error: string };

  function parse(text: string, optional: boolean, name: string): Parsed {
    const trimmed = text.trim().replace(",", ".");
    if (trimmed === "") return optional ? { value: null } : { error: `Wpisz wartość „${name}”.` };
    const value = Number(trimmed);
    if (!Number.isFinite(value)) return { error: `Wpisz liczbę w polu „${name}”.` };
    if (value < 0 || value > max) {
      return {
        error:
          unit === "px"
            ? `Obszar ma ${max} px — wpisz wartość od 0 do ${max} px.`
            : `Wpisz wartość od 0 do ${format(max)}%.`,
      };
    }
    return { value: unit === "px" ? Math.round(value) : value };
  }

  function commit() {
    const a = parse(fromDraft, fromOptional, "od");
    const b = parse(toDraft, toOptional, "do");
    if ("error" in a) return void (typedError = a.error);
    if ("error" in b) return void (typedError = b.error);
    if (a.value !== null && b.value !== null && a.value > b.value) {
      typedError = `„Od” (${withUnit(a.value)}) nie może być większe od „do” (${withUnit(b.value)}).`;
      return;
    }
    typedError = null;
    if (a.value === from && b.value === to) return;
    onCommit(a.value, b.value);
  }

  const describedBy = $derived(
    [`${id}-unit`, hint ? `${id}-hint` : null, error ? `${id}-error` : null]
      .filter(Boolean)
      .join(" "),
  );
</script>

<div class="grid gap-1">
  <div class="text-foreground-muted flex items-center gap-1.5 text-xs">
    <label for="{id}-from">od</label>
    <Input
      id="{id}-from"
      type="number"
      size="sm"
      class="{inputClass} shrink-0 px-2"
      min={0}
      {max}
      {step}
      placeholder={fromOptional ? "brak" : undefined}
      aria-label={fromAria}
      aria-describedby={describedBy}
      invalid={error !== null}
      value={fromDraft}
      oninput={(e) => (fromDraft = (e.target as HTMLInputElement).value)}
      onchange={commit}
    />
    <label for="{id}-to">do</label>
    <Input
      id="{id}-to"
      type="number"
      size="sm"
      class="{inputClass} shrink-0 px-2"
      min={0}
      {max}
      {step}
      placeholder={toPlaceholder ?? (toOptional ? "brak" : undefined)}
      aria-label={toAria}
      aria-describedby={describedBy}
      invalid={error !== null}
      value={toDraft}
      oninput={(e) => (toDraft = (e.target as HTMLInputElement).value)}
      onchange={commit}
    />
    <span id="{id}-unit">{unitText}</span>
  </div>
  {#if error}
    <p id="{id}-error" class="text-destructive text-xs text-pretty" aria-live="polite">{error}</p>
  {/if}
  {#if hint}
    <p id="{id}-hint" class="text-foreground-subtle text-xs tabular-nums">{hint}</p>
  {/if}
</div>
