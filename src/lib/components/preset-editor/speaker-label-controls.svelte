<script lang="ts">
  import { Pipette, Plus, Trash2, X } from "@lucide/svelte";
  import { Button } from "#lib/components/ui/button/index.ts";
  import { Input } from "#lib/components/ui/input/index.ts";
  import { Label } from "#lib/components/ui/label/index.ts";
  import { Switch } from "#lib/components/ui/switch/index.ts";
  import SignalColorPicker from "./signal-color-picker.svelte";
  import SignalModelControl from "./signal-model-control.svelte";
  import AdvancedSettings from "./advanced-settings.svelte";
  import HelpHint from "./help-hint.svelte";
  import { withLegacyTolerance } from "./signal-fit";
  import RecentSampleNote from "./recent-sample-note.svelte";
  import type { Rgb } from "./signal-color";
  import type {
    RoiPreset,
    SpeakerLabelPattern,
    SpeakerLineColor,
    SubtitleSignal,
  } from "#lib/bindings.ts";
  import {
    customPatternError,
    DEFAULT_LINE_COLOR_MIN_RATIO,
    legacySpeakerLabel,
    MAX_CUSTOM_PATTERN_LEN,
    MAX_CUSTOM_PATTERNS,
    MAX_LINE_COLORS,
    NAME_PLACEHOLDER,
    SPEAKER_PATTERNS,
  } from "./speaker-label";
  import type { RecentSample, SpeakerColorList } from "./preset-editor-state.svelte";

  type Props = {
    roi: RoiPreset;
    /** Index of the colour being sampled, per list; null when none is. */
    samplingKeepIdx: number | null;
    samplingDropIdx: number | null;
    /** The colour a sample was just written to, for a short confirmation. */
    recentSample?: RecentSample | null;
    canSample: boolean;
    /** Live highlight of what a tolerance would match on the frame. */
    onMatchPreview?: (preview: SubtitleSignal | null) => void;
    onTogglePattern: (pattern: SpeakerLabelPattern, on: boolean) => void;
    onAddCustomPattern: () => void;
    onUpdateCustomPattern: (idx: number, value: string) => void;
    onRemoveCustomPattern: (idx: number) => void;
    onToggleLineColor: () => void;
    onUpdateLineColor: (updater: (color: SpeakerLineColor) => SpeakerLineColor) => void;
    onAddColor: (list: SpeakerColorList) => void;
    onRemoveColor: (list: SpeakerColorList, idx: number) => void;
    onStartSampling: (list: SpeakerColorList, idx: number) => void;
    onCancelSampling: () => void;
  };

  let {
    roi,
    samplingKeepIdx,
    samplingDropIdx,
    recentSample = null,
    canSample,
    onMatchPreview,
    onTogglePattern,
    onAddCustomPattern,
    onUpdateCustomPattern,
    onRemoveCustomPattern,
    onToggleLineColor,
    onUpdateLineColor,
    onAddColor,
    onRemoveColor,
    onStartSampling,
    onCancelSampling,
  }: Props = $props();

  // A preset from before `speaker_label` existed is shown as the explicit
  // equivalent of its boolean; the first edit stores exactly that.
  const legacy = $derived(roi.speaker_label == null);
  const label = $derived(
    roi.speaker_label ?? legacySpeakerLabel(roi.strip_speaker_prefix ?? false),
  );
  const patterns = $derived(label.patterns ?? []);
  const customPatterns = $derived(label.custom_patterns ?? []);
  const lineColor = $derived(label.line_color ?? null);
  const colorCount = $derived((lineColor?.keep ?? []).length + (lineColor?.drop ?? []).length);
  const rotates = $derived((roi.preprocessing ?? []).some((step) => step.kind === "rotate"));

  const LISTS: {
    list: SpeakerColorList;
    title: string;
    hint: string;
    itemLabel: string;
    addLabel: string;
  }[] = [
    {
      list: "keep",
      title: "Kolor kwestii",
      hint: "Linie bez tego koloru są traktowane jak imię i pomijane.",
      itemLabel: "Kolor kwestii",
      addLabel: "Dodaj kolor kwestii",
    },
    {
      list: "drop",
      title: "Kolor imienia",
      hint: "Linie zapisane głównie tym kolorem są pomijane.",
      itemLabel: "Kolor imienia",
      addLabel: "Dodaj kolor imienia",
    },
  ];

  function samplingIdx(list: SpeakerColorList): number | null {
    return list === "keep" ? samplingKeepIdx : samplingDropIdx;
  }

  function updateColor(
    list: SpeakerColorList,
    idx: number,
    update: (signal: SubtitleSignal) => SubtitleSignal,
  ) {
    onUpdateLineColor((color) => ({
      ...color,
      [list]: (color[list] ?? []).map((s, i) => (i === idx ? update(s) : s)),
    }));
  }

  function setColor(list: SpeakerColorList, idx: number, rgb: Rgb) {
    // The HSV-derived legacy tolerance depends on the colour itself.
    updateColor(list, idx, (s) => withLegacyTolerance({ ...s, color: [...rgb] }));
  }

  function toggleSampling(list: SpeakerColorList, idx: number) {
    if (samplingIdx(list) === idx) onCancelSampling();
    else onStartSampling(list, idx);
  }

  /** The ratio is edited as a percentage of the line's box. */
  function setRatioPercent(raw: string) {
    const percent = Number(raw.replace(",", "."));
    onUpdateLineColor((color) => ({
      ...color,
      min_ratio: Number.isFinite(percent) ? percent / 100 : Number.NaN,
    }));
  }

  const ratioPercent = $derived(
    Math.round((lineColor?.min_ratio ?? DEFAULT_LINE_COLOR_MIN_RATIO) * 1000) / 10,
  );
  const ratioError = $derived.by(() => {
    const ratio = lineColor?.min_ratio ?? DEFAULT_LINE_COLOR_MIN_RATIO;
    return Number.isFinite(ratio) && ratio > 0 && ratio <= 1
      ? null
      : "Podaj wartość większą od 0 i najwyżej 100%.";
  });
</script>

<section class="grid min-w-0 gap-4">
  <div class="flex flex-col gap-1">
    <div class="flex items-center gap-1.5">
      <h3 class="text-[0.8125rem] font-semibold">Jak gra zapisuje imię mówcy?</h3>
      <HelpHint
        topic="Imię mówcy"
        text="Usuwa imię mówcy przed dopasowaniem do paczki. Jeśli reguła pomyli się na zwykłej kwestii, sesja sprawdzi obie wersje w paczce i wybierze lepiej pasującą."
      />
    </div>
    {#if legacy}
      <p class="text-foreground-muted text-xs leading-snug" role="note">
        Załadowano regułę ze starego ustawienia „Imię: tekst”.
      </p>
    {/if}
  </div>

  <ul class="divide-border divide-y" aria-label="Sposoby zapisu imienia">
    {#each SPEAKER_PATTERNS as p (p.value)}
      {@const id = `speaker-pattern-${p.value}`}
      <li class="flex min-h-11 items-center justify-between gap-3 py-1.5">
        <div class="flex min-w-0 flex-col">
          <label for={id} class="text-[0.8125rem] font-medium">{p.label}</label>
          <div class="mt-1 flex flex-wrap items-center gap-x-1.5 gap-y-0.5 text-[0.6875rem]">
            <span
              class="bg-background border-border text-foreground-muted rounded-sm border px-1.5 py-px font-mono"
              >{p.example}</span
            >
            {#if patterns.includes(p.value)}
              <span class="text-foreground font-medium" aria-label="Przykład wyniku: Tekst"
                >→ Tekst</span
              >
            {/if}
          </div>
        </div>
        <Switch
          {id}
          aria-label={p.label}
          checked={patterns.includes(p.value)}
          onCheckedChange={(on) => onTogglePattern(p.value, on)}
        />
      </li>
    {/each}
  </ul>

  <AdvancedSettings
    section="speaker"
    label="Inny zapis lub kolor imienia"
    inUse={[
      ...(customPatterns.length > 0 ? ["własny zapis"] : []),
      ...(lineColor ? ["kolor imienia"] : []),
    ]}
    onClose={onCancelSampling}
  >
    <div class="flex flex-col gap-2">
      <div class="flex items-center justify-between gap-2">
        <h4 class="text-sm font-semibold">Własny zapis imienia</h4>
        <span class="text-foreground-muted text-xs tabular-nums"
          >{customPatterns.length}/{MAX_CUSTOM_PATTERNS}</span
        >
      </div>
      <p class="text-foreground-muted text-sm">
        Gdy gra używa innych znaków, wpisz je i wstaw <code>{NAME_PLACEHOLDER}</code> zamiast
        imienia, np. <code>{NAME_PLACEHOLDER} &gt;</code> usunie „Anna &gt;”.
      </p>
      {#each customPatterns as pattern, pIdx (pIdx)}
        {@const error = customPatternError(pattern)}
        {@const inputId = `speaker-custom-${pIdx}`}
        <div class="grid gap-1">
          <div class="flex items-center gap-1.5">
            <Input
              id={inputId}
              value={pattern}
              maxlength={MAX_CUSTOM_PATTERN_LEN}
              aria-label="Własny zapis {pIdx + 1}"
              aria-invalid={error !== null}
              aria-describedby={error ? `${inputId}-error` : undefined}
              class="min-w-0 flex-1 font-mono"
              oninput={(e) => onUpdateCustomPattern(pIdx, (e.target as HTMLInputElement).value)}
            />
            <button
              type="button"
              class="text-foreground-muted hover:text-destructive focus-visible:ring-ring/60 inline-flex h-7 w-7 shrink-0 items-center justify-center rounded-md outline-none transition-colors focus-visible:ring-2"
              aria-label="Usuń zapis {pIdx + 1}"
              onclick={() => onRemoveCustomPattern(pIdx)}
            >
              <Trash2 class="h-3.5 w-3.5" />
            </button>
          </div>
          {#if error}
            <p id="{inputId}-error" class="text-destructive text-xs">{error}</p>
          {/if}
        </div>
      {/each}
      <Button
        variant="outline"
        size="sm"
        class="self-start"
        disabled={customPatterns.length >= MAX_CUSTOM_PATTERNS}
        onclick={() => onAddCustomPattern()}
      >
        <Plus />
        Dodaj zapis
      </Button>
    </div>

    <div class="flex flex-col gap-2 border-t border-border pt-3">
      <div class="flex items-center justify-between gap-2">
        <div class="flex flex-col">
          <label for="speaker-line-color" class="text-sm font-semibold"
            >Rozróżniaj imię i kwestię po kolorze</label
          >
          <span class="text-foreground-muted text-xs">
            Przydatne, gdy gra wyróżnia imiona osobnym kolorem.
          </span>
        </div>
        <Switch
          id="speaker-line-color"
          aria-label="Filtr koloru imion"
          checked={lineColor !== null}
          onCheckedChange={() => onToggleLineColor()}
        />
      </div>

      {#if lineColor}
        {#if rotates}
          <p class="text-destructive text-xs" role="alert">
            Filtr koloru imion nie działa z obrotem obrazu. Usuń obrót w sekcji „Obraz” albo wyłącz
            ten filtr.
          </p>
        {/if}
        {#each LISTS as group (group.list)}
          {@const colors = lineColor[group.list] ?? []}
          <div class="flex flex-col gap-1.5">
            <div class="flex items-center gap-1.5">
              <h4 class="text-sm font-medium">
                {group.list === "keep" ? "Zachowaj kolor kwestii" : "Pomiń kolor imienia"}
              </h4>
              <HelpHint topic={group.title} text={group.hint} />
            </div>
            <ul class="flex flex-col gap-1.5">
              {#each colors as sig, cIdx (cIdx)}
                {@const sampling = samplingIdx(group.list) === cIdx}
                {@const name = `${group.itemLabel} ${cIdx + 1}`}
                {@const justSampled =
                  recentSample?.list === `speaker_${group.list}` && recentSample.signalIdx === cIdx
                    ? recentSample
                    : null}
                <li
                  class="flex flex-col gap-2 border-b px-1 py-2 {sampling || justSampled
                    ? 'border-accent bg-accent-soft/40'
                    : 'border-border'}"
                >
                  <div class="flex flex-wrap items-center gap-1.5">
                    <SignalColorPicker
                      value={sig.color}
                      signalNumber={cIdx + 1}
                      colorLabel={name}
                      onChange={(rgb) => setColor(group.list, cIdx, rgb)}
                    />
                    <button
                      type="button"
                      class="focus-visible:ring-ring/60 inline-flex h-7 w-7 shrink-0 items-center justify-center rounded-md border border-transparent outline-none transition-colors focus-visible:ring-2 disabled:pointer-events-none disabled:opacity-40 {sampling
                        ? 'bg-surface text-foreground'
                        : 'text-foreground-muted hover:bg-accent-soft hover:text-accent'}"
                      aria-label={sampling
                        ? `Anuluj pobieranie: ${name}`
                        : `Pobierz ze zrzutu: ${name}`}
                      aria-pressed={sampling}
                      title={canSample
                        ? "Pobierz kolor ze zrzutu"
                        : "Wczytaj zrzut, aby pobrać z niego kolor"}
                      disabled={!canSample}
                      onclick={() => toggleSampling(group.list, cIdx)}
                    >
                      {#if sampling}
                        <X class="h-3.5 w-3.5" />
                      {:else}
                        <Pipette class="h-3.5 w-3.5" />
                      {/if}
                    </button>
                    <button
                      type="button"
                      class="text-foreground-muted hover:text-destructive focus-visible:ring-ring/60 ml-auto inline-flex h-6 w-6 shrink-0 items-center justify-center rounded-md outline-none transition-colors focus-visible:ring-2"
                      aria-label="Usuń: {name}"
                      onclick={() => onRemoveColor(group.list, cIdx)}
                    >
                      <Trash2 class="h-3.5 w-3.5" />
                    </button>
                  </div>
                  <!-- Line colours are tested without an outline and never in HSV:
                     a name and its line share a font, so hue adds nothing. -->
                  <details class="group">
                    <summary
                      class="text-foreground-muted hover:bg-surface cursor-pointer rounded px-1.5 py-1 text-xs"
                    >
                      Dopasowanie koloru ({name})
                    </summary>
                    <div class="border-border mt-1 border-t px-1 pt-2">
                      <SignalModelControl
                        signal={sig}
                        name="({name})"
                        toleranceLabel="Tolerancja: {name}"
                        number={cIdx + 1}
                        models={["cube", "rgb"]}
                        onChange={(next) => updateColor(group.list, cIdx, () => next)}
                        onPreview={onMatchPreview}
                      />
                    </div>
                  </details>
                  {#if justSampled}
                    <RecentSampleNote sample={justSampled} />
                  {/if}
                </li>
              {/each}
            </ul>
            <Button
              variant="outline"
              size="sm"
              class="self-start"
              disabled={colorCount >= MAX_LINE_COLORS}
              onclick={() => onAddColor(group.list)}
            >
              <Plus />
              {group.addLabel}
            </Button>
          </div>
        {/each}

        <div class="grid gap-1">
          <div class="flex items-center gap-1.5">
            <Label class="text-xs" for="speaker-min-ratio">Minimalny udział koloru (%)</Label>
            <HelpHint
              topic="Minimalny udział koloru"
              text="Jaka część ramki linii musi mieć dany kolor. Tekst zajmuje zwykle 10–25% ramki."
            />
          </div>
          <Input
            id="speaker-min-ratio"
            type="number"
            class="w-24"
            min={0.1}
            max={100}
            step={0.5}
            value={ratioPercent}
            aria-invalid={ratioError !== null}
            oninput={(e) => setRatioPercent((e.target as HTMLInputElement).value)}
          />
          {#if ratioError}
            <p class="text-destructive text-xs">{ratioError}</p>
          {/if}
        </div>

        <div class="flex items-center justify-between gap-2">
          <div class="flex flex-col">
            <label for="speaker-trim-inline" class="text-xs font-medium"
              >Przycinaj imię na początku linii</label
            >
            <span class="text-foreground-muted text-xs">
              Np. kolorowe <code>[Gorman]</code> przed białą kwestią w tej samej linii.
            </span>
          </div>
          <Switch
            id="speaker-trim-inline"
            aria-label="Przycinaj imię na początku linii"
            checked={lineColor.trim_inline_labels ?? false}
            onCheckedChange={(on) => onUpdateLineColor((c) => ({ ...c, trim_inline_labels: on }))}
          />
        </div>

        {#if !canSample}
          <p class="text-foreground-muted text-xs leading-snug">
            Wczytaj zrzut, aby pobrać z niego kolor.
          </p>
        {/if}
      {/if}
    </div>
  </AdvancedSettings>
</section>
