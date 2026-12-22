<script lang="ts">
  import { mode, setMode } from "mode-watcher";
  import { settingsStore } from "#lib/stores/settings.svelte.ts";
  import { Switch } from "#lib/components/ui/switch/index.ts";
  import { Slider } from "#lib/components/ui/slider/index.ts";
  import Minimize2 from "@lucide/svelte/icons/minimize-2";
  import Monitor from "@lucide/svelte/icons/monitor";
  import ZoomIn from "@lucide/svelte/icons/zoom-in";
  import AppUpdateRow from "#lib/components/settings/app-update-row.svelte";
  import LastSubtitleReplayToggle from "#lib/components/settings/last-subtitle-replay-toggle.svelte";

  $effect(() => {
    if (!settingsStore.loaded && !settingsStore.loading) {
      settingsStore.load();
    }
  });

  const THEMES = [
    { value: "dark", label: "Ciemny" },
    { value: "light", label: "Jasny" },
  ] as const;
</script>

<div class="flex flex-col gap-6 p-6 lg:p-8">
  <header class="flex flex-col gap-2">
    <h1 class="text-display-xl text-foreground">System</h1>
    <p class="text-foreground-muted max-w-2xl text-body">
      Zachowanie aplikacji, aktualizacje, wygląd.
    </p>
  </header>

  <div class="flex flex-col gap-3">
    <AppUpdateRow />

    <!-- Zasobnik -->
    <section class="setting-row">
      <div class="flex items-center gap-3">
        <span class="setting-icon"><Minimize2 class="size-5" /></span>
        <div class="flex-1">
          <div class="flex items-center justify-between gap-4">
            <div>
              <span id="minimize-to-tray-label" class="text-foreground font-medium">
                Minimalizuj do zasobnika
              </span>
              <p id="minimize-to-tray-description" class="text-foreground-muted text-xs">
                Podczas aktywnej sesji zamknięcie okna chowa je do zasobnika. Gdy sesja nie działa,
                aplikacja się wyłącza.
              </p>
            </div>
            <Switch
              aria-labelledby="minimize-to-tray-label"
              aria-describedby="minimize-to-tray-description"
              checked={settingsStore.state?.system.minimize_to_tray ?? false}
              onCheckedChange={(v) => settingsStore.updateSystem({ minimize_to_tray: v })}
            />
          </div>
        </div>
      </div>
    </section>

    <!-- Ukrywanie przy starcie -->
    <section class="setting-row">
      <div class="flex items-center gap-3">
        <span class="setting-icon"><Monitor class="size-5" /></span>
        <div class="flex-1">
          <div class="flex items-center justify-between gap-4">
            <div>
              <span id="close-window-on-start-label" class="text-foreground font-medium">
                Zamknij okno po uruchomieniu sesji
              </span>
              <p id="close-window-on-start-description" class="text-foreground-muted text-xs">
                Zamknij główne okno po uruchomieniu sesji — menu w zasobniku pozostaje dostępne.
              </p>
            </div>
            <Switch
              aria-labelledby="close-window-on-start-label"
              aria-describedby="close-window-on-start-description"
              checked={settingsStore.state?.system.destroy_window_on_session_start ?? true}
              onCheckedChange={(v) =>
                settingsStore.updateSystem({ destroy_window_on_session_start: v })}
            />
          </div>
        </div>
      </div>
    </section>

    <LastSubtitleReplayToggle />

    <!-- Skalowanie UI -->
    <section class="setting-row">
      <div class="flex flex-col gap-3">
        <div class="flex items-center gap-3">
          <span class="setting-icon"><ZoomIn class="size-5" /></span>
          <div class="flex-1">
            <div class="flex items-center justify-between gap-4">
              <div>
                <span id="ui-scale-label" class="text-foreground font-medium">
                  Skalowanie interfejsu
                </span>
                <p id="ui-scale-description" class="text-foreground-muted text-xs">
                  Zmień rozmiar elementów UI (75–150%).
                </p>
              </div>
              <span class="text-display-lg tabular-nums">
                {settingsStore.state?.system.ui_scale_percent ?? 100}%
              </span>
            </div>
          </div>
        </div>
        <Slider
          aria-labelledby="ui-scale-label"
          aria-describedby="ui-scale-description"
          commitOnRelease
          type="single"
          value={settingsStore.state?.system.ui_scale_percent ?? 100}
          onValueInput={(v) => {
            const percent = Array.isArray(v) ? v[0] : v;
            settingsStore.previewSystem({ ui_scale_percent: percent });
          }}
          onValueChange={(v) => {
            const percent = Array.isArray(v) ? v[0] : v;
            settingsStore.updateSystem({ ui_scale_percent: percent });
          }}
          min={75}
          max={150}
          step={5}
          class="w-full"
        />
      </div>
    </section>

    <!-- Wygląd -->
    <section class="setting-row">
      <div class="flex items-center justify-between gap-4">
        <div>
          <span id="theme-label" class="text-foreground font-medium">Motyw</span>
          <p class="text-foreground-muted text-xs">
            Wygląd aplikacji. To samo przełącza przycisk w górnym pasku.
          </p>
        </div>
        <div
          class="bg-surface border-border-strong flex shrink-0 gap-0.5 rounded border p-0.5"
          role="radiogroup"
          aria-labelledby="theme-label"
        >
          {#each THEMES as theme (theme.value)}
            {@const selected = (mode.current ?? "dark") === theme.value}
            <button
              type="button"
              role="radio"
              aria-checked={selected}
              class="rounded-sm px-3 py-1 text-sm font-semibold transition-colors {selected
                ? 'bg-accent-active text-white'
                : 'text-foreground-muted hover:bg-surface-hover hover:text-foreground'}"
              onclick={() => setMode(theme.value)}
            >
              {theme.label}
            </button>
          {/each}
        </div>
      </div>
    </section>
  </div>
</div>
