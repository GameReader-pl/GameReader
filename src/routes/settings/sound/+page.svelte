<script lang="ts">
  import { onMount } from "svelte";

  // `SoundSettings.max_queued_clips`: 1–3 waiting clips, or `null` for no limit.
  const QUEUE_LIMITS: { value: number | null; label: string }[] = [
    { value: 1, label: "1" },
    { value: 2, label: "2" },
    { value: 3, label: "3" },
    { value: null, label: "Bez limitu" },
  ];
  import { commands, type AudioOutputDevice } from "#lib/bindings.ts";
  import { settingsStore } from "#lib/stores/settings.svelte.ts";
  import { platformStore } from "#lib/stores/platform.svelte.ts";
  import { Switch } from "#lib/components/ui/switch/index.ts";
  import { Slider } from "#lib/components/ui/slider/index.ts";
  import * as Select from "#lib/components/ui/select/index.ts";
  import { Button } from "#lib/components/ui/button/index.ts";
  import PlatformCapabilityNotice from "#lib/components/platform-capability-notice.svelte";
  import Volume2 from "@lucide/svelte/icons/volume-2";
  import Mic from "@lucide/svelte/icons/mic";
  import Bell from "@lucide/svelte/icons/bell";
  import Headphones from "@lucide/svelte/icons/headphones";

  let devices = $state<AudioOutputDevice[]>([]);
  let deviceError = $state<string | null>(null);
  let devicesLoading = $state(false);
  let mounted = false;
  const unavailable = $derived.by(() => {
    const id = settingsStore.state?.sound.output_device_id;
    return !!id && !devices.some((device) => device.id === id);
  });
  const capabilitiesLoaded = $derived(platformStore.loaded);
  const duckingAvailable = $derived(platformStore.ducking);

  $effect(() => {
    void platformStore.load();
  });

  async function refreshDevices() {
    if (devicesLoading) return;
    devicesLoading = true;
    try {
      const result = await commands.listAudioOutputDevices();
      if (!mounted) return;
      devices = result;
      deviceError = null;
    } catch (error) {
      if (mounted) deviceError = String(error);
    } finally {
      devicesLoading = false;
    }
  }

  onMount(() => {
    mounted = true;
    void refreshDevices();
    const timer = setInterval(() => void refreshDevices(), 5000);
    return () => {
      mounted = false;
      clearInterval(timer);
    };
  });

  $effect(() => {
    if (!settingsStore.loaded && !settingsStore.loading) {
      settingsStore.load();
    }
  });
</script>

<div class="flex flex-col gap-6 p-6 lg:p-8">
  <header class="flex flex-col gap-2">
    <h1 class="text-display-xl text-foreground">Dźwięk</h1>
    <p class="text-foreground-muted max-w-2xl text-body">
      Głośność i wyciszenie pod lektor. Tempo mowy ustawisz osobno dla każdego voicepacka w jej
      ustawieniach.
    </p>
  </header>

  {#if settingsStore.state}
    {@const s = settingsStore.state.sound}
    <div class="flex flex-col gap-3">
      <PlatformCapabilityNotice />
      <section class="setting-row">
        <div class="flex items-start gap-3">
          <span class="setting-icon"><Headphones class="size-5" /></span>
          <div class="min-w-0 flex-1">
            <span class="text-foreground font-medium">Urządzenie wyjściowe</span>
            <p class="text-foreground-muted text-xs">
              Lektor i dźwięki interfejsu. Zmiana działa także podczas sesji.
            </p>
            <div class="mt-3">
              <Select.Root
                type="single"
                value={s.output_device_id ?? ""}
                onValueChange={(value) =>
                  settingsStore.updateSound({ output_device_id: (value as string) || null })}
              >
                <Select.Trigger class="w-full" aria-label="Urządzenie wyjściowe">
                  {#if !s.output_device_id}
                    Domyślne systemowe (automatycznie)
                  {:else if unavailable}
                    Zapisane urządzenie (niedostępne)
                  {:else}
                    {devices.find((device) => device.id === s.output_device_id)?.name}
                  {/if}
                </Select.Trigger>
                <Select.Content class="max-h-[14rem]" scrollHint>
                  <Select.Item value="" label="Domyślne systemowe (automatycznie)" />
                  {#if unavailable}
                    <Select.Item
                      value={s.output_device_id ?? ""}
                      label="Zapisane urządzenie (niedostępne)"
                    />
                  {/if}
                  {#each devices as device (device.id)}
                    <Select.Item value={device.id} label={device.name} />
                  {/each}
                </Select.Content>
              </Select.Root>
            </div>
            <p class="mt-2 text-xs text-foreground-muted">
              Automatycznie podąża za zmianą głośników lub słuchawek w systemie. Niedostępne
              urządzenie zastępuje domyślne; zapisany wybór pozostaje bez zmian.
            </p>
            <Button
              variant="ghost"
              size="xs"
              class="mt-2"
              disabled={devicesLoading}
              onclick={() => void refreshDevices()}
            >
              {devicesLoading ? "Odświeżanie..." : "Odśwież urządzenia"}
            </Button>
            {#if deviceError}
              <p role="alert" class="mt-2 text-xs text-destructive">{deviceError}</p>
            {/if}
          </div>
        </div>
      </section>
      <!-- Głośność -->
      <section class="setting-row">
        <div class="flex items-center gap-3">
          <span class="setting-icon"><Volume2 class="size-5" /></span>
          <div class="flex-1">
            <div class="flex items-center justify-between gap-4">
              <div>
                <span id="voice-volume-label" class="text-foreground font-medium">Głośność</span>
                <p id="voice-volume-description" class="text-foreground-muted text-xs">
                  100% = poziom nominalny.
                </p>
              </div>
              <span class="text-foreground-muted text-xs tabular-nums">{s.volume}%</span>
            </div>
            <div class="mt-3">
              <Slider
                aria-labelledby="voice-volume-label"
                aria-describedby="voice-volume-description"
                commitOnRelease
                type="single"
                value={s.volume}
                min={0}
                max={200}
                step={1}
                onValueInput={(v) => settingsStore.previewSound({ volume: v as number })}
                onValueChange={(v) => settingsStore.queueSound({ volume: v as number })}
              />
            </div>
          </div>
        </div>
      </section>

      <!-- Kolejka kwestii -->
      <section class="setting-row">
        <div class="flex items-center justify-between gap-4">
          <div>
            <span id="queue-limit-label" class="text-foreground font-medium">Kolejka kwestii</span>
            <p class="text-foreground-muted text-xs">
              Ile kwestii może czekać, gdy napisy zmieniają się szybciej, niż lektor czyta. Przy
              pełnej kolejce najstarsza czekająca kwestia jest pomijana. Działa od następnej sesji.
            </p>
          </div>
          <div
            class="bg-surface border-border-strong flex shrink-0 gap-0.5 rounded border p-0.5"
            role="radiogroup"
            aria-labelledby="queue-limit-label"
          >
            {#each QUEUE_LIMITS as option (option.label)}
              {@const selected = (s.max_queued_clips ?? null) === option.value}
              <button
                type="button"
                role="radio"
                aria-checked={selected}
                class="rounded-sm px-3 py-1 text-sm font-semibold transition-colors {selected
                  ? 'bg-accent-active text-white'
                  : 'text-foreground-muted hover:bg-surface-hover hover:text-foreground'}"
                onclick={() => settingsStore.updateSound({ max_queued_clips: option.value })}
              >
                {option.label}
              </button>
            {/each}
          </div>
        </div>
      </section>

      <!-- Wyciszenie pod lektor -->
      <section class="setting-row">
        <div class="flex items-center gap-3">
          <span class="setting-icon"><Mic class="size-5" /></span>
          <div class="flex-1">
            <div class="flex items-center justify-between gap-4">
              <div>
                <span class="text-foreground font-medium">Wyciszenie pod lektor</span>
                <p id="audio-ducking-note" class="text-foreground-muted text-xs">
                  {#if platformStore.error}
                    Nie udało się odczytać możliwości platformy — wyciszenie pozostaje wyłączone.
                  {:else if !capabilitiesLoaded}
                    Sprawdzanie możliwości tej platformy…
                  {:else if duckingAvailable}
                    Ścisz inne źródła dźwięku podczas mówienia.
                  {:else}
                    Niedostępne na tej platformie — system nie udostępnia sterowania głośnością
                    innych aplikacji.
                  {/if}
                </p>
              </div>
              <Switch
                checked={s.audio_ducking}
                disabled={!duckingAvailable}
                aria-label="Wyciszenie pod lektor"
                aria-describedby={duckingAvailable ? undefined : "audio-ducking-note"}
                onCheckedChange={(v) => settingsStore.updateSound({ audio_ducking: v })}
              />
            </div>

            {#if duckingAvailable}
              <div class="mt-3">
                <div class="flex items-center justify-between gap-4">
                  <span id="ducking-level-label" class="text-foreground-subtle text-sm">
                    Poziom wyciszenia
                  </span>
                  <span class="text-foreground-muted text-xs tabular-nums">{s.mute_level}%</span>
                </div>
                <div class="mt-2">
                  <Slider
                    aria-labelledby="ducking-level-label"
                    commitOnRelease
                    type="single"
                    value={s.mute_level}
                    min={0}
                    max={100}
                    step={1}
                    onValueInput={(v) => settingsStore.previewSound({ mute_level: v as number })}
                    onValueChange={(v) => settingsStore.queueSound({ mute_level: v as number })}
                  />
                </div>
              </div>
            {:else if capabilitiesLoaded}
              <p class="text-foreground-subtle mt-3 text-xs">
                Zapisany poziom {s.mute_level}% pozostaje w konfiguracji, ale nie działa na tej
                platformie.
              </p>
            {/if}
          </div>
        </div>
      </section>

      <!-- Dźwięki interfejsu -->
      <section class="setting-row">
        <div class="flex items-center gap-3">
          <span class="setting-icon"><Bell class="size-5" /></span>
          <div class="flex-1">
            <div class="flex items-center justify-between gap-4">
              <div>
                <span class="text-foreground font-medium">Dźwięki interfejsu</span>
                <p class="text-foreground-muted text-xs">
                  Kliknięcia, okna, błędy oraz sygnały głośności i tempa.
                </p>
              </div>
              <Switch
                checked={s.sfx_enabled}
                aria-label="Dźwięki interfejsu"
                onCheckedChange={(v) => settingsStore.updateSound({ sfx_enabled: v })}
              />
            </div>

            <div class="mt-3">
              <div class="flex items-center justify-between gap-4">
                <span id="sfx-volume-label" class="text-foreground-subtle text-sm">
                  Głośność dźwięków
                </span>
                <span class="text-foreground-muted text-xs tabular-nums">{s.sfx_volume}%</span>
              </div>
              <div class="mt-2">
                <Slider
                  aria-labelledby="sfx-volume-label"
                  commitOnRelease
                  type="single"
                  value={s.sfx_volume}
                  min={0}
                  max={100}
                  step={1}
                  onValueInput={(v) => settingsStore.previewSound({ sfx_volume: v as number })}
                  onValueChange={(v) => settingsStore.queueSound({ sfx_volume: v as number })}
                />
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
