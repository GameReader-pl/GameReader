<script lang="ts">
  import HelpHint from "./help-hint.svelte";
  import { Input } from "#lib/components/ui/input/index.ts";
  import { Label } from "#lib/components/ui/label/index.ts";
  import AdvancedSettings from "./advanced-settings.svelte";
  import SectionIntro from "./section-intro.svelte";
  import { MULTI_LINE_HELP } from "./section-help";
  import type { MultiLineTracking, RoiPreset } from "#lib/bindings.ts";
  import {
    COALESCE_FRAMES_MAX,
    FORGET_FRAMES_MAX,
    FORGET_FRAMES_MIN,
    MULTI_LINE_DEFAULTS,
  } from "./editor-roi";

  type Props = {
    roi: RoiPreset;
    captureIntervalMs: number;
    onToggleMultiLine: () => void;
    onUpdateMultiLine: (patch: Partial<MultiLineTracking>) => void;
  };

  let { roi, captureIntervalMs, onToggleMultiLine, onUpdateMultiLine }: Props = $props();

  const multiLine = $derived(roi.multi_line ?? null);

  const timingInUse = $derived(
    multiLine &&
      (multiLine.coalesce_frames !== MULTI_LINE_DEFAULTS.coalesce_frames ||
        multiLine.forget_frames !== MULTI_LINE_DEFAULTS.forget_frames)
      ? ["własne czasy"]
      : [],
  );

  /** Frames are the unit because they stay meaningful when the capture
   *  interval or adaptive backoff changes the tick rate — but an author
   *  thinks in seconds, so show both. */
  function asMs(frames: number | null | undefined): string {
    return `≈ ${(((frames ?? 0) * captureIntervalMs) / 1000).toFixed(2).replace(".", ",")} s`;
  }

  function fieldError(m: MultiLineTracking): string | null {
    const coalesce = m.coalesce_frames ?? 0;
    const forget = m.forget_frames ?? 0;
    if (!Number.isInteger(coalesce) || coalesce < 0 || coalesce > COALESCE_FRAMES_MAX) {
      return `Czekanie na resztę kwestii: podaj liczbę całkowitą od 0 do ${COALESCE_FRAMES_MAX}`;
    }
    if (!Number.isInteger(forget) || forget < FORGET_FRAMES_MIN || forget > FORGET_FRAMES_MAX) {
      return `Przerwa przed powtórką: podaj liczbę całkowitą od ${FORGET_FRAMES_MIN} do ${FORGET_FRAMES_MAX}`;
    }
    return null;
  }
</script>

<section class="grid gap-3">
  <SectionIntro help={MULTI_LINE_HELP} checked={multiLine !== null} onToggle={onToggleMultiLine} />
  {#if multiLine}
    {@const err = fieldError(multiLine)}
    <p class="text-foreground-muted text-sm">
      W ustawieniach dopasowania paczki zostaw „Cały tekst”. Przy „Zaczyna się od” aplikacja może
      przez 30 sekund uznać nową kwestię za ciąg dalszy poprzedniej.
    </p>
    <AdvancedSettings section="multi-line" label="Czas łączenia kwestii" inUse={timingInUse}>
      <div class="grid gap-4">
        <div class="grid grid-cols-[minmax(0,1fr)_5rem] items-center gap-x-2 gap-y-1">
          <div class="flex items-center gap-1">
            <Label for="multi-line-coalesce">Poczekaj na resztę kwestii</Label>
            <HelpHint
              topic="Scalanie"
              text="Jeśli gra pokazuje połówki jednej kwestii z opóźnieniem, krótka zwłoka pozwala odczytać je razem. 0 odtwarza bez dodatkowej zwłoki."
            />
          </div>
          <Input
            id="multi-line-coalesce"
            type="number"
            class="w-20"
            min={0}
            max={COALESCE_FRAMES_MAX}
            step={1}
            value={multiLine.coalesce_frames}
            oninput={(e) =>
              onUpdateMultiLine({
                coalesce_frames: Number((e.target as HTMLInputElement).value) || 0,
              })}
          />
          <span class="text-foreground-muted col-span-2 text-xs tabular-nums"
            >Liczba odczytów ekranu · {asMs(multiLine.coalesce_frames)}</span
          >
        </div>
        <div class="grid gap-1">
          <div class="flex items-center gap-1">
            <Label for="multi-line-forget">Rozpoznaj powtórkę po przerwie</Label>
            <HelpHint
              topic="Powtórki"
              text="Napis musi zniknąć na co najmniej tyle odczytów ekranu, aby po ponownym pojawieniu się ta sama treść mogła być odtworzona jako nowa kwestia."
            />
          </div>
          <Input
            id="multi-line-forget"
            type="number"
            class="w-20"
            min={FORGET_FRAMES_MIN}
            max={FORGET_FRAMES_MAX}
            step={1}
            value={multiLine.forget_frames}
            oninput={(e) =>
              onUpdateMultiLine({
                forget_frames: Number((e.target as HTMLInputElement).value) || 0,
              })}
          />
          <span class="text-foreground-muted col-span-2 text-xs tabular-nums"
            >Liczba odczytów ekranu · {asMs(multiLine.forget_frames)}</span
          >
        </div>
      </div>
    </AdvancedSettings>
    {#if err}
      <p class="text-destructive text-sm">{err}</p>
    {/if}
  {/if}
</section>
