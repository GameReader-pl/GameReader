<script lang="ts">
  import { settingsStore } from "#lib/stores/settings.svelte.ts";
  import { onboardingStore } from "#lib/stores/onboarding.svelte.ts";
  import { Switch } from "#lib/components/ui/switch/index.ts";
  import { Button } from "#lib/components/ui/button/index.ts";
  import Wrench from "@lucide/svelte/icons/wrench";
  import Info from "@lucide/svelte/icons/info";
  import Rocket from "@lucide/svelte/icons/rocket";

  $effect(() => {
    if (!settingsStore.loaded && !settingsStore.loading) {
      settingsStore.load();
    }
  });
</script>

<div class="flex flex-col gap-6 p-6 lg:p-8">
  <header class="flex flex-col gap-2">
    <h1 class="text-display-xl text-foreground">Programista</h1>
    <p class="text-foreground-muted max-w-2xl text-body">
      Tryb deweloperski odblokowuje pasek narzędzi w bocznym rail.
    </p>
  </header>

  {#if settingsStore.state}
    <div class="flex flex-col gap-3">
      <!-- Tryb deweloperski -->
      <section class="setting-row">
        <div class="flex items-center gap-3">
          <span class="setting-icon">
            <Wrench class="size-5" />
          </span>
          <div class="flex-1">
            <div class="flex items-center justify-between gap-4">
              <div>
                <span class="text-foreground font-medium">Tryb deweloperski</span>
                <p class="text-foreground-muted text-xs">
                  Dodatkowe logi diagnostyczne i narzędzia dla deweloperów.
                </p>
              </div>
              <Switch
                checked={settingsStore.state.developer.developer_mode}
                onCheckedChange={(v) => settingsStore.updateDeveloper({ developer_mode: v })}
              />
            </div>
          </div>
        </div>
      </section>

      <!-- Uruchom konfigurator -->
      <section class="setting-row">
        <div class="flex items-center gap-3">
          <span class="setting-icon">
            <Rocket class="size-5" />
          </span>
          <div class="flex-1">
            <div class="flex items-center justify-between gap-4">
              <div>
                <span class="text-foreground font-medium">Przewodnik powitalny</span>
                <p class="text-foreground-muted text-xs">
                  Uruchom ponownie szybki start: Biblioteka, sesja, gra.
                </p>
              </div>
              <Button variant="outline" size="sm" onclick={() => onboardingStore.show()}>
                Uruchom
              </Button>
            </div>
          </div>
        </div>
      </section>

      <!-- Pomoc -->
      <section class="setting-row">
        <div class="flex items-center gap-3">
          <span class="setting-icon">
            <Info class="size-5" />
          </span>
          <div class="flex-1">
            <div class="flex items-center justify-between gap-4">
              <div>
                <span class="text-foreground font-medium">Pomoc</span>
                <p class="text-foreground-muted text-xs">
                  Po włączeniu trybu w bocznym railu pojawi się ikona Code2 z narzędziami
                  deweloperskimi.
                </p>
              </div>
            </div>
          </div>
        </div>
      </section>
    </div>
  {:else}
    <p class="text-foreground-muted text-sm">Ładowanie…</p>
  {/if}
</div>
