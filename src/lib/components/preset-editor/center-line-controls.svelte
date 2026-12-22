<script lang="ts">
  import Plus from "@lucide/svelte/icons/plus";
  import Trash2 from "@lucide/svelte/icons/trash-2";
  import { Button } from "#lib/components/ui/button/index.ts";
  import { Slider } from "#lib/components/ui/slider/index.ts";
  import { Switch } from "#lib/components/ui/switch/index.ts";
  import SectionIntro from "./section-intro.svelte";
  import { CENTER_HELP } from "./section-help";
  import type { CenterLineBand, RoiPreset } from "#lib/bindings.ts";

  type Props = {
    roi: RoiPreset;
    onToggleCenterLineFilter: () => void;
    onAddBand: () => void;
    onRemoveBand: (bandIdx: number) => void;
    onUpdateBand: (bandIdx: number, patch: Partial<CenterLineBand>) => void;
  };

  let { roi, onToggleCenterLineFilter, onAddBand, onRemoveBand, onUpdateBand }: Props = $props();

  const bands = $derived(roi.center_line_filter?.bands ?? []);
  const anyEnabled = $derived(bands.some((b) => b.enabled !== false));

  function pct(v: number | null | undefined): string {
    return `${Math.round((v ?? 0) * 100)}%`;
  }

  /** Same math the runtime gate and the canvas overlay use, shown as a hint so
   *  the author can read a band's extent without doing it in their head. */
  function extent(band: CenterLineBand): string {
    const start = band.start_ratio ?? 0;
    return `${pct(start)} – ${pct(start + (band.width_ratio ?? 0))}`;
  }

  /** Percent with float noise removed, so 0.45 + 0.1 reads as 55, not 55.00000000000001. */
  function percentOf(ratio: number): number {
    return Math.round(ratio * 1e6) / 1e4;
  }

  function toRange(band: CenterLineBand): [number, number] {
    const start = band.start_ratio ?? 0;
    return [percentOf(start), percentOf(start + (band.width_ratio ?? 0))];
  }

  function setRange(bandIdx: number, [from, to]: [number, number]) {
    onUpdateBand(bandIdx, { start_ratio: from / 100, width_ratio: (to - from) / 100 });
  }

  function bandError(band: CenterLineBand): string | null {
    const start = band.start_ratio ?? 0;
    const width = band.width_ratio ?? 0;
    if (width <= 0) return "Szerokość musi być większa niż 0";
    if (start < 0 || start > 1) return "Początek musi mieścić się w zakresie 0–100%.";
    if (width > 1) return "Szerokość musi mieścić się w zakresie 0–100%.";
    if (start + width > 1)
      return "Pas wychodzi poza obszar napisów. Początek i szerokość mogą sumować się do 100%.";
    return null;
  }
</script>

<section class="grid gap-3">
  <SectionIntro
    help={CENTER_HELP}
    checked={roi.center_line_filter != null}
    onToggle={onToggleCenterLineFilter}
  />
  {#if roi.center_line_filter}
    {#if bands.length === 0}
      <p class="text-foreground-muted text-sm">Dodaj pas w miejscu, gdzie pojawiają się napisy.</p>
    {/if}
    {#if !anyEnabled && bands.length > 0}
      <p class="text-warning text-sm">Filtr jest nieaktywny — włącz co najmniej jeden pas.</p>
    {/if}
    <ul class="flex flex-col gap-1.5">
      {#each bands as band, bIdx (bIdx)}
        {@const err = bandError(band)}
        <li class="border-border grid gap-2 border-b pb-3 pt-1.5">
          <div class="flex items-center gap-2">
            <Switch
              checked={band.enabled !== false}
              aria-label="Włącz pas {bIdx + 1}"
              onCheckedChange={(v) => onUpdateBand(bIdx, { enabled: v })}
            />
            <span class="text-sm font-medium">Pas {bIdx + 1}</span>
            <span class="text-foreground-muted ml-auto text-xs tabular-nums">{extent(band)}</span>
            <Button
              variant="ghost"
              size="icon-sm"
              class="hover:text-destructive"
              aria-label="Usuń pas {bIdx + 1}"
              onclick={() => onRemoveBand(bIdx)}
            >
              <Trash2 class="size-4" />
            </Button>
          </div>
          <Slider
            type="range"
            value={toRange(band)}
            thumbLabels={[`Lewa krawędź pasa ${bIdx + 1}`, `Prawa krawędź pasa ${bIdx + 1}`]}
            class={band.enabled === false ? "opacity-50" : ""}
            onValueChange={(v) => setRange(bIdx, v as [number, number])}
          />
          <div class="text-foreground-muted flex justify-between text-xs" aria-hidden="true">
            <span>lewa strona ramki</span>
            <span>prawa strona ramki</span>
          </div>
          {#if err}
            <p class="text-destructive text-sm">{err}</p>
          {/if}
        </li>
      {/each}
    </ul>
    <Button variant="outline" size="sm" class="justify-self-start" onclick={() => onAddBand()}>
      <Plus />
      Dodaj pas
    </Button>
  {/if}
</section>
