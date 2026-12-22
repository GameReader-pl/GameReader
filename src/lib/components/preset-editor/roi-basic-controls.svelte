<script lang="ts">
  import AdvancedSettings from "./advanced-settings.svelte";
  import { Button } from "#lib/components/ui/button/index.ts";
  import { Input } from "#lib/components/ui/input/index.ts";
  import { Label } from "#lib/components/ui/label/index.ts";
  import type { ReferenceFrame, RoiAnchor, RoiPreset, RoiRect, UiScale } from "#lib/bindings.ts";
  import {
    ANCHOR_GRID,
    ANCHOR_LABEL,
    UI_SCALE,
    inferAnchor,
    isAnchored,
    stretchGeometry,
    uiScaleOf,
  } from "./roi-geometry";

  type Props = {
    roi: RoiPreset;
    frameWidth: number;
    frameHeight: number;
    onRectChange: (rect: RoiRect) => void;
    /** A ready-made position, placed on the active screenshot like a drawn one. */
    onPlace: (rect: RoiRect) => void;
    onNameChange: (name: string) => void;
    onAnchorChange: (anchor: RoiAnchor | null) => void;
    /** How the game's interface follows resolution (anchored areas only). */
    onUiScaleChange?: (uiScale: UiScale) => void;
    /** Undoes the last area edit; offered after anchoring. */
    onUndo?: () => void;
  };

  let {
    roi,
    frameWidth,
    frameHeight,
    onNameChange,
    onAnchorChange,
    onRectChange,
    onPlace,
    onUiScaleChange,
    onUndo,
  }: Props = $props();

  // Set by "Zakotwicz na tym zrzucie" until the area changes again, so the
  // author sees what the click did and how to take it back.
  let anchoredFrom = $state<string | null>(null);
  let anchoredKey: string | null = null;
  const areaKey = $derived(JSON.stringify([roi.rect, roi.geometry]));
  $effect(() => {
    const key = areaKey;
    if (anchoredFrom === null) return;
    if (anchoredKey === null) anchoredKey = key;
    else if (key !== anchoredKey) anchoredFrom = null;
  });

  function anchorHere() {
    anchoredFrom = `${frameWidth}×${frameHeight}`;
    anchoredKey = null;
    onAnchorChange(null);
  }

  const UI_SCALE_OPTIONS = [
    {
      value: UI_SCALE.WithResolution,
      label: "Rosną z rozdzielczością",
      title: "W wyższej rozdzielczości napisy są większe (większość gier).",
    },
    {
      value: UI_SCALE.Fixed,
      label: "Zawsze tyle samo pikseli",
      title: "Napisy mają tyle samo pikseli w każdej rozdzielczości (częste w starszych grach).",
    },
  ] as const;

  const PLACES: { label: string; rect: RoiRect }[] = [
    { label: "Dół ekranu", rect: { x: 0.1, y: 0.7, width: 0.8, height: 0.28 } },
    { label: "Góra ekranu", rect: { x: 0.1, y: 0.02, width: 0.8, height: 0.28 } },
    { label: "Cały ekran", rect: { x: 0, y: 0, width: 1, height: 1 } },
  ];

  const geometry = $derived(roi.geometry ?? stretchGeometry());
  const reference = $derived.by<ReferenceFrame | null>(() => {
    if (isAnchored(geometry)) return geometry.reference;
    if (frameWidth > 0 && frameHeight > 0) return { width: frameWidth, height: frameHeight };
    return null;
  });
  const inferredAnchor = $derived(inferAnchor(roi.rect));
  const selectedAnchor = $derived(
    isAnchored(geometry) ? (geometry.anchor ?? inferredAnchor) : inferredAnchor,
  );
  const autoAnchor = $derived(isAnchored(geometry) && geometry.anchor == null);
  const uiScale = $derived(uiScaleOf(geometry));
  // A stretched area changes shape at other aspect ratios, so pixel
  // thresholds measured against it stop meaning the same pixels.
  const stretchedOnFrame = $derived(!isAnchored(geometry) && frameWidth > 0 && frameHeight > 0);
  const advancedInUse = $derived([
    ...(isAnchored(geometry) && geometry.anchor != null
      ? [`przypięcie: ${ANCHOR_LABEL[geometry.anchor].toLowerCase()}`]
      : []),
  ]);

  const id = $props.id();
  let rectError = $state<string | null>(null);
  const fields = [
    { key: "x", label: "Od lewej" },
    { key: "y", label: "Od góry" },
    { key: "width", label: "Szerokość" },
    { key: "height", label: "Wysokość" },
  ] as const;

  function percent(value: number | null | undefined): number {
    return Number(((value ?? 0) * 100).toFixed(4));
  }

  function editRect(key: (typeof fields)[number]["key"], input: HTMLInputElement) {
    const value = input.valueAsNumber / 100;
    const rect = {
      x: roi.rect.x ?? 0,
      y: roi.rect.y ?? 0,
      width: roi.rect.width ?? 0,
      height: roi.rect.height ?? 0,
      [key]: value,
    };
    if (
      !Number.isFinite(value) ||
      value < 0 ||
      rect.width <= 0 ||
      rect.height <= 0 ||
      rect.x + rect.width > 1 + Number.EPSILON ||
      rect.y + rect.height > 1 + Number.EPSILON
    ) {
      rectError = "Podaj wymiar większy od zera i ustaw ramkę w granicach obrazu.";
      input.value = String(percent(roi.rect[key]));
      return;
    }
    rectError = null;
    onRectChange(rect);
  }

  function pixelValue(value: number | null, dimension: number): number {
    return Math.round((value ?? 0) * dimension);
  }
</script>

<section class="grid min-w-0 gap-5">
  <div class="grid gap-2">
    <h3 class="text-sm font-semibold">Zacznij od gotowej ramki</h3>
    <div class="flex flex-wrap gap-1.5">
      {#each PLACES as place (place.label)}
        <Button variant="outline" size="sm" onclick={() => onPlace(place.rect)}>
          {place.label}
        </Button>
      {/each}
    </div>
  </div>

  <div class="grid min-w-0 gap-1.5">
    <Label for={id + "-name"}>Nazwa</Label>
    <Input
      id={id + "-name"}
      value={roi.name}
      oninput={(event) => onNameChange((event.target as HTMLInputElement).value)}
      maxlength={128}
      placeholder="Np. napisy-dolne"
      class="min-w-0"
      aria-describedby={id + "-name-hint"}
    />
    <p id={id + "-name-hint"} class="text-foreground-muted text-xs">
      Dowolna. Pomaga odróżnić obszary, gdy masz ich kilka.
    </p>
  </div>

  {#if stretchedOnFrame}
    <div class="border-warning/40 grid gap-2 rounded-md border p-3" data-testid="stretch-notice">
      <p class="text-sm text-pretty">
        Obszar rozciąga się z ekranem. Przy innych proporcjach ekranu (np. 21:9) zmieni kształt, a
        progi w pikselach przestaną pasować.
      </p>
      <Button
        variant="outline"
        size="sm"
        class="justify-self-start"
        data-repair-target="anchor"
        onclick={anchorHere}
      >
        Zakotwicz na tym zrzucie
      </Button>
    </div>
  {:else if anchoredFrom && isAnchored(geometry)}
    <div
      class="text-foreground-muted flex flex-wrap items-center gap-x-2 gap-y-1 text-sm"
      role="status"
      data-testid="anchored-status"
    >
      <span class="text-pretty">
        Zakotwiczono na zrzucie {anchoredFrom}, przypięcie: {ANCHOR_LABEL[
          selectedAnchor
        ].toLowerCase()}. Ramka na tym zrzucie się nie przesunęła.
      </span>
      {#if onUndo}
        <Button variant="link" size="sm" class="h-auto p-0" onclick={() => onUndo?.()}>
          Cofnij
        </Button>
      {/if}
    </div>
  {/if}

  <div class="grid gap-2" data-repair-target="ui-scale">
    <h4 id="{id}-ui-scale" class="text-sm font-semibold">
      Wielkość napisów przy innej rozdzielczości
    </h4>
    {#if isAnchored(geometry)}
      <div
        class="border-border flex flex-wrap gap-0.5 rounded-md border p-0.5"
        role="group"
        aria-labelledby="{id}-ui-scale"
      >
        {#each UI_SCALE_OPTIONS as option (option.value)}
          <button
            type="button"
            class="focus-visible:ring-ring min-h-8 flex-auto rounded px-2 text-xs font-medium whitespace-nowrap outline-none focus-visible:ring-2 {uiScale ===
            option.value
              ? 'bg-accent-soft text-foreground'
              : 'text-foreground-muted hover:text-foreground'}"
            aria-pressed={uiScale === option.value}
            title={option.title}
            onclick={() => onUiScaleChange?.(option.value)}>{option.label}</button
          >
        {/each}
      </div>
      <p class="text-foreground-muted text-xs text-pretty">
        {uiScale === UI_SCALE.Fixed
          ? `Napisy mają w każdej rozdzielczości tyle samo pikseli, więc ramka zachowa ${pixelValue(roi.rect.width, geometry.reference.width)} × ${pixelValue(roi.rect.height, geometry.reference.height)} px, przypięta do wybranego miejsca.`
          : "Napisy, ramka i progi w pikselach rosną razem z rozdzielczością. Wybierz „Zawsze tyle samo pikseli”, gdy napisy mają tę samą wielkość na każdym ekranie."}
      </p>
    {:else}
      <p class="text-foreground-muted text-xs text-pretty">
        {stretchedOnFrame
          ? "Najpierw zakotwicz obszar na zrzucie (przycisk powyżej)."
          : "Wczytaj zrzut i zakotwicz na nim obszar, aby to ustawić."}
      </p>
    {/if}
  </div>

  <AdvancedSettings section="area" inUse={advancedInUse}>
    <div class="grid gap-2">
      <h4 class="text-sm font-semibold">Dokładne wymiary ramki</h4>
      <p class="text-foreground-muted text-xs tabular-nums">
        {#if reference}
          {pixelValue(roi.rect.width, reference.width)} × {pixelValue(
            roi.rect.height,
            reference.height,
          )} px na ekranie {reference.width} × {reference.height}
        {:else}
          Wymiary w procentach całego ekranu.
        {/if}
      </p>
      <div class="grid grid-cols-2 gap-3">
        {#each fields as field (field.key)}
          <div class="grid min-w-0 gap-1">
            <Label for={id + "-" + field.key}>{field.label} (%)</Label>
            <Input
              id={id + "-" + field.key}
              type="number"
              min={0}
              max={100}
              step="any"
              value={percent(roi.rect[field.key])}
              onchange={(e) => editRect(field.key, e.currentTarget)}
            />
          </div>
        {/each}
      </div>
      {#if rectError}
        <p class="text-destructive mt-2 text-sm" role="alert">{rectError}</p>
      {/if}
    </div>

    <div class="border-border grid gap-2 border-t pt-4">
      <div class="flex items-center justify-between gap-2">
        <h4 class="text-sm font-semibold">Inna rozdzielczość gry</h4>
        <Button
          variant={autoAnchor ? "secondary" : "outline"}
          size="sm"
          aria-pressed={autoAnchor}
          disabled={!reference}
          onclick={() => onAnchorChange(null)}
        >
          Dobierz automatycznie
        </Button>
      </div>
      <p class="text-foreground-muted text-sm">
        Wybierz część ekranu, której ramka ma się trzymać, gdy gracz ma inną rozdzielczość lub
        proporcje. Zwykle wystarczy dobór automatyczny.
      </p>
      <div class="grid w-32 grid-cols-3 gap-1" role="group" aria-label="Miejsce przypięcia ramki">
        {#each ANCHOR_GRID as row (row[0])}
          {#each row as anchor (anchor)}
            <button
              type="button"
              class="focus-visible:ring-ring relative h-8 rounded border outline-none transition-colors focus-visible:ring-2 {selectedAnchor ===
              anchor
                ? 'border-accent bg-accent-soft'
                : 'hover:bg-muted border-border'}"
              aria-label={ANCHOR_LABEL[anchor]}
              title={ANCHOR_LABEL[anchor]}
              aria-pressed={isAnchored(geometry) && geometry.anchor === anchor}
              disabled={!reference}
              onclick={() => onAnchorChange(anchor)}
            >
              <span
                class="absolute left-1/2 top-1/2 h-1.5 w-1.5 -translate-x-1/2 -translate-y-1/2 rounded-full {selectedAnchor ===
                anchor
                  ? 'bg-accent'
                  : 'bg-muted-foreground/50'}"
              ></span>
            </button>
          {/each}
        {/each}
      </div>
      <p class="text-foreground-muted text-xs">
        {reference
          ? (autoAnchor ? "Automatycznie: " : "") + ANCHOR_LABEL[selectedAnchor]
          : "Wczytaj zrzut, aby wybrać miejsce."}
      </p>
    </div>
  </AdvancedSettings>
</section>
