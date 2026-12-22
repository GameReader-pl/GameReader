<script lang="ts">
  import { settingsStore } from "#lib/stores/settings.svelte.ts";
  import { platformStore } from "#lib/stores/platform.svelte.ts";
  import { Switch } from "#lib/components/ui/switch/index.ts";
  import { Button } from "#lib/components/ui/button/index.ts";
  import PlatformCapabilityNotice from "#lib/components/platform-capability-notice.svelte";
  import { translateOverlayReason } from "#lib/utils/shortcut-status.ts";
  import Layers from "@lucide/svelte/icons/layers";
  import Tag from "@lucide/svelte/icons/tag";
  import Sparkles from "@lucide/svelte/icons/sparkles";
  import Volume2 from "@lucide/svelte/icons/volume-2";
  import Power from "@lucide/svelte/icons/power";
  import AlignCenterHorizontal from "@lucide/svelte/icons/align-center-horizontal";

  $effect(() => {
    if (!settingsStore.loaded && !settingsStore.loading) {
      settingsStore.load();
    }
    void platformStore.load();
  });

  const capabilitiesLoaded = $derived(platformStore.loaded);
  const overlayAvailable = $derived(platformStore.overlay);
  const overlayReason = $derived(
    translateOverlayReason(platformStore.overlayReason) ??
      "Backend nie przekazał dokładnej przyczyny niedostępności nakładki.",
  );

  function saveOverlay(patch: Parameters<typeof settingsStore.updateOverlay>[0]): void {
    if (!overlayAvailable) return;
    void settingsStore.updateOverlay(patch);
  }
</script>

<div class="flex flex-col gap-6 p-6 lg:p-8">
  <header class="flex flex-col gap-2">
    <h1 class="text-display-xl text-foreground">Nakładka</h1>
    <p class="text-foreground-muted max-w-2xl text-body">
      Przezroczysta warstwa wyświetlana nad grą: branding, ramki ROI i wskaźnik głośności.
    </p>
  </header>

  {#if settingsStore.state}
    {@const o = settingsStore.state.overlay}
    <div class="flex flex-col gap-3">
      <PlatformCapabilityNotice />
      {#if capabilitiesLoaded && !overlayAvailable}
        <div
          role="status"
          class="border-warning/40 border-l-2 text-warning flex flex-col gap-2 rounded-xl border px-4 py-3 text-xs"
          aria-live="polite"
        >
          <div class="flex flex-col gap-1.5">
            <p class="font-semibold">Nakładka nie jest dostępna w tej sesji</p>
            <p class="text-warning/85 leading-relaxed">{overlayReason}</p>
            <p class="text-warning/85 leading-relaxed">
              Zapisane ustawienia pozostają bez zmian. Sesja OCR i lektor działają normalnie.
            </p>
          </div>
          <Button
            variant="outline"
            size="xs"
            class="border-warning/40 text-warning hover:bg-warning/10 w-fit"
            disabled={platformStore.loading}
            onclick={() => void platformStore.reload()}
          >
            {platformStore.loading ? "Sprawdzam…" : "Sprawdź ponownie"}
          </Button>
        </div>
      {:else if capabilitiesLoaded && overlayAvailable && platformStore.portal}
        <div
          role="note"
          class="border-info/40 border-l-2 text-info flex flex-col gap-1.5 rounded-xl border px-4 py-3 text-xs"
        >
          <p class="font-semibold">Nakładka wymaga źródła typu monitor</p>
          <p class="text-info/85 leading-relaxed">
            Gdy w sesji wybierzesz okno lub źródło wirtualne, backend zwróci błąd umieszczenia
            nakładki. Wybierz monitor, jeśli chcesz widzieć nakładkę nad grą.
          </p>
        </div>
      {/if}
      <!-- Włączona -->
      <section class="setting-row">
        <div class="flex items-center gap-3">
          <span class="setting-icon"><Power class="size-5" /></span>
          <div class="flex-1">
            <div class="flex items-center justify-between gap-4">
              <div>
                <span class="text-foreground font-medium">Włączona</span>
                <p class="text-foreground-muted text-xs">Główny przełącznik warstwy.</p>
              </div>
              <Switch
                checked={o?.enabled ?? true}
                disabled={!overlayAvailable}
                onCheckedChange={(v) => saveOverlay({ enabled: v })}
              />
            </div>
          </div>
        </div>
      </section>

      <!-- Tryb overlay -->
      <section class="setting-row">
        <div class="flex items-center gap-3">
          <span class="setting-icon"><Layers class="size-5" /></span>
          <div class="flex-1">
            <div class="flex items-center justify-between gap-4">
              <div>
                <span class="text-foreground font-medium">Tryb overlay</span>
                <p class="text-foreground-muted text-xs">Osobne okno wyświetlane nad grą.</p>
              </div>
            </div>
            <div class="mt-3 grid grid-cols-2 gap-2">
              <button
                type="button"
                disabled={!overlayAvailable}
                onclick={() => saveOverlay({ mode: "External" })}
                class="border-accent bg-accent-soft shadow-glow flex flex-col items-start gap-1 rounded-xl border p-3 text-left transition-base disabled:cursor-not-allowed disabled:opacity-50"
              >
                <span class="text-foreground text-sm font-medium">Zewnętrzna</span>
                <span class="text-foreground-muted font-mono text-ui-meta">Okno nad grą</span>
              </button>
              <button
                type="button"
                disabled
                class="border-border bg-surface flex flex-col items-start gap-1 rounded-xl border p-3 text-left opacity-50"
              >
                <span class="text-foreground text-sm font-medium">Wewnętrzna</span>
                <span class="text-foreground-muted font-mono text-ui-meta">Wkrótce</span>
              </button>
            </div>
          </div>
        </div>
      </section>

      <!-- Branding -->
      <section class="setting-row">
        <div class="flex items-center gap-3">
          <span class="setting-icon"><Sparkles class="size-5" /></span>
          <div class="flex-1">
            <div class="flex items-center justify-between gap-4">
              <div>
                <span class="text-foreground font-medium">Branding</span>
                <p class="text-foreground-muted text-xs">
                  Znacznik GameReader 2.0 w lewym górnym rogu.
                </p>
              </div>
              <Switch
                checked={o?.show_branding ?? true}
                disabled={!overlayAvailable}
                onCheckedChange={(v) => saveOverlay({ show_branding: v })}
              />
            </div>
          </div>
        </div>
      </section>

      <!-- Ramki ROI -->
      <section class="setting-row">
        <div class="flex items-center gap-3">
          <span class="setting-icon"><Tag class="size-5" /></span>
          <div class="flex-1">
            <div class="flex items-center justify-between gap-4">
              <div>
                <span class="text-foreground font-medium">Ramki ROI</span>
                <p class="text-foreground-muted text-xs">
                  Prostokąty z etykietami dla obszarów OCR.
                </p>
              </div>
              <Switch
                checked={o?.show_rois ?? true}
                disabled={!overlayAvailable}
                onCheckedChange={(v) => saveOverlay({ show_rois: v })}
              />
            </div>
          </div>
        </div>
      </section>

      <!-- Linie środkowe -->
      <section class="setting-row">
        <div class="flex items-center gap-3">
          <span class="setting-icon"><AlignCenterHorizontal class="size-5" /></span>
          <div class="flex-1">
            <div class="flex items-center justify-between gap-4">
              <div>
                <span class="text-foreground font-medium">Linie środkowe</span>
                <p class="text-foreground-muted text-xs">
                  Pasy filtra pozycji tekstu rysowane wewnątrz ramek ROI. Wymaga włączonych ramek
                  ROI.
                </p>
              </div>
              <Switch
                checked={o?.show_center_lines ?? true}
                disabled={!overlayAvailable || !(o?.show_rois ?? true)}
                onCheckedChange={(v) => saveOverlay({ show_center_lines: v })}
              />
            </div>
          </div>
        </div>
      </section>

      <!-- Wskaźnik głośności -->
      <section class="setting-row">
        <div class="flex items-center gap-3">
          <span class="setting-icon"><Volume2 class="size-5" /></span>
          <div class="flex-1">
            <div class="flex items-center justify-between gap-4">
              <div>
                <span class="text-foreground font-medium">Wskaźnik głośności</span>
                <p class="text-foreground-muted text-xs">OSD po zmianie głośności.</p>
              </div>
              <Switch
                checked={o?.show_volume ?? true}
                disabled={!overlayAvailable}
                onCheckedChange={(v) => saveOverlay({ show_volume: v })}
              />
            </div>
          </div>
        </div>
      </section>
    </div>
  {:else}
    <p class="text-foreground-muted text-sm">Ładowanie…</p>
  {/if}
</div>
