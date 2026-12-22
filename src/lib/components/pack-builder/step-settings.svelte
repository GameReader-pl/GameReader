<script lang="ts">
  import StepIntro from "./step-intro.svelte";
  import Info from "@lucide/svelte/icons/info";
  import AudioLines from "@lucide/svelte/icons/audio-lines";
  import ScanText from "@lucide/svelte/icons/scan-text";
  import Webhook from "@lucide/svelte/icons/webhook";
  import RotateCcw from "@lucide/svelte/icons/rotate-ccw";
  import { Button } from "#lib/components/ui/button/index.ts";
  import { Slider } from "#lib/components/ui/slider/index.ts";
  import { Switch } from "#lib/components/ui/switch/index.ts";
  import { round2 } from "#lib/utils/format.ts";
  import type { PackWizardState } from "./wizard-state.svelte";

  type Props = { wizard: PackWizardState };
  let { wizard }: Props = $props();

  const HOOK_STRATEGIES = [
    { value: "exact", label: "Dokładne (domyślne)", desc: "Wymaga identycznego tekstu" },
    { value: "wholetext", label: "Cały tekst (fuzzy)", desc: "Dopasowanie przybliżone" },
    {
      value: "startswith",
      label: "Zaczyna się od",
      desc: "Dopasowuje po wspólnym początku (toleruje ucięty tekst)",
    },
  ] as const;
  const HOOK_DEFAULT_STRATEGY = HOOK_STRATEGIES[0].value;

  const OCR_STRATEGIES = [
    { value: "wholetext", label: "Cały tekst", desc: "Domyślne, dopasowanie przybliżone" },
    {
      value: "startswith",
      label: "Zaczyna się od",
      desc: "Dopasowuje po wspólnym początku (toleruje ucięty tekst)",
    },
    { value: "typewriter", label: "Maszynowo", desc: "Zachłanne, krótsze opóźnienie" },
  ] as const;
  const OCR_DEFAULT_STRATEGY = OCR_STRATEGIES[0].value;

  // Slider ranges + the value each field starts at when its section is first
  // enabled — named once so the range and the default can't drift apart.
  const SOUND_SPEED_RANGE = { min: 0.8, max: 1.8, step: 0.05 };
  const SOUND_SPEED_DEFAULT = 1;
  const SOUND_MAX_CATCH_UP_DEFAULT = 1.2;

  const OCR_CAPTURE_INTERVAL_RANGE = { min: 100, max: 1000, step: 10 };
  const OCR_CAPTURE_INTERVAL_DEFAULT = 250;
  const OCR_BACKOFF_TICKS_RANGE = { min: 1, max: 600, step: 1 };
  const OCR_BACKOFF_TICKS_DEFAULT = 12;
  const OCR_BACKOFF_INTERVAL_RANGE = { min: 100, max: 5000, step: 50 };
  const OCR_BACKOFF_INTERVAL_DEFAULT = 500;
  // Quality/performance defaults mirror `gr_core::OcrSettings::default()`. They
  // only seed the slider position: a field is written to settings.json solely
  // once the author moves it, so an untouched pack keeps following the app-wide
  // value.
  const OCR_CONFIDENCE_RANGE = { min: 0, max: 1, step: 0.01 };
  const OCR_CONFIDENCE_DEFAULT = 0.85;
  const OCR_MIN_TEXT_RANGE = { min: 1, max: 64, step: 1 };
  const OCR_MIN_TEXT_DEFAULT = 2;
  const OCR_EMISSION_RANGE = { min: 0, max: 1, step: 0.01 };
  const OCR_EMISSION_DEFAULT = 0.85;
  const OCR_STABLE_FRAMES_RANGE = { min: 0, max: 5, step: 1 };
  const OCR_STABLE_FRAMES_DEFAULT = 0;
  const OCR_HOLD_SKIP_DEFAULT = true;
  const OCR_HOLD_REDETECT_RANGE = { min: 1, max: 40, step: 1 };
  const OCR_HOLD_REDETECT_DEFAULT = 3;

  function updateSoundField<K extends keyof NonNullable<typeof wizard.settingsForm.sound>>(
    key: K,
    value: NonNullable<typeof wizard.settingsForm.sound>[K],
  ) {
    wizard.settingsForm.sound = { ...wizard.settingsForm.sound, [key]: value };
  }

  function updateOcrField<K extends keyof NonNullable<typeof wizard.settingsForm.ocr>>(
    key: K,
    value: NonNullable<typeof wizard.settingsForm.ocr>[K],
  ) {
    wizard.settingsForm.ocr = { ...wizard.settingsForm.ocr, [key]: value };
  }

  function setSoundEnabled(enabled: boolean) {
    wizard.settingsForm.soundEnabled = enabled;
    if (enabled && Object.values(wizard.settingsForm.sound).every((value) => value == null)) {
      wizard.settingsForm.sound = {
        playback_speed: SOUND_SPEED_DEFAULT,
        max_catch_up_speed: SOUND_MAX_CATCH_UP_DEFAULT,
      };
    }
  }

  function setOcrEnabled(enabled: boolean) {
    wizard.settingsForm.ocrEnabled = enabled;
    if (enabled && Object.values(wizard.settingsForm.ocr).every((value) => value == null)) {
      wizard.settingsForm.ocr = {
        capture_interval: OCR_CAPTURE_INTERVAL_DEFAULT,
        adaptive_capture: true,
        backoff_after_quiet_ticks: OCR_BACKOFF_TICKS_DEFAULT,
        backoff_max_interval_ms: OCR_BACKOFF_INTERVAL_DEFAULT,
        match_strategy: OCR_DEFAULT_STRATEGY,
      };
    }
  }

  function setHookEnabled(enabled: boolean) {
    wizard.settingsForm.hookEnabled = enabled;
    if (enabled && Object.values(wizard.settingsForm.hook).every((value) => value == null)) {
      wizard.settingsForm.hook = { match_strategy: HOOK_DEFAULT_STRATEGY };
    }
  }

  const enabledCount = $derived(
    Number(wizard.settingsForm.soundEnabled) +
      Number(wizard.settingsForm.ocrEnabled) +
      Number(wizard.settingsForm.hookEnabled),
  );

  const backoffTicks = $derived(
    wizard.settingsForm.ocr.backoff_after_quiet_ticks ?? OCR_BACKOFF_TICKS_DEFAULT,
  );
  const captureIntervalMs = $derived(
    wizard.settingsForm.ocr.capture_interval ?? OCR_CAPTURE_INTERVAL_DEFAULT,
  );
  // One quiet tick is one capture interval, so the tick budget has a wall-clock
  // meaning the author can compare against a subtitle's on-screen time.
  const backoffSeconds = $derived((backoffTicks * captureIntervalMs) / 1000);
</script>

<section class="studio-settings-stage">
  <StepIntro
    title="Ustawienia voicepacka"
    description="Włącz tylko sekcje, które voicepack ma nadpisywać — pozostałe użyją ustawień aplikacji."
  >
    {#snippet side()}
      <span class="studio-tag" data-tone={enabledCount > 0 ? "accent" : undefined}>
        {enabledCount} z 3 sekcji włączonych
      </span>
    {/snippet}
  </StepIntro>

  {#if wizard.settingsError}
    <div class="studio-alert" data-tone="destructive" role="alert">
      <span class="min-w-0 flex-1">{wizard.settingsError}</span>
      <Button
        variant="outline"
        size="sm"
        class="border-destructive/40 text-destructive hover:bg-destructive/15 hover:text-destructive shrink-0"
        onclick={() => void wizard.loadSettings()}
        disabled={wizard.settingsSaving}
      >
        <RotateCcw class="size-3.5" /> Spróbuj ponownie
      </Button>
    </div>
  {/if}

  <div class="studio-settings-grid">
    <!-- Dźwięk -->
    <section class="studio-panel" data-on={wizard.settingsForm.soundEnabled}>
      <div class="studio-panel-heading studio-settings-head">
        <div class="flex min-w-0 items-start gap-2.5">
          <span class="studio-panel-glyph" data-on={wizard.settingsForm.soundEnabled}
            ><AudioLines class="size-4" /></span
          >
          <div class="min-w-0">
            <h3>Dźwięk</h3>
            <p>
              Bazowa prędkość odtwarzania i tempo kolejnych kwestii. Działa dla sesji OCR i HOOK.
            </p>
          </div>
        </div>
        <Switch
          checked={wizard.settingsForm.soundEnabled}
          onCheckedChange={setSoundEnabled}
          aria-label="Włącz nadpisania dźwięku"
        />
      </div>
      <div class="studio-panel-body studio-settings-body">
        {#if wizard.settingsForm.soundEnabled}
          <div class="studio-setting-row">
            <div class="studio-setting-label">
              <strong>Prędkość bazowa</strong>
              <span>Tempo pierwszej kwestii</span>
            </div>
            <div class="flex items-center gap-2">
              <span class="studio-setting-value">
                {round2(wizard.settingsForm.sound.playback_speed ?? SOUND_SPEED_DEFAULT).toFixed(
                  2,
                )}×
              </span>
              <Slider
                type="single"
                value={wizard.settingsForm.sound.playback_speed ?? SOUND_SPEED_DEFAULT}
                min={SOUND_SPEED_RANGE.min}
                max={SOUND_SPEED_RANGE.max}
                step={SOUND_SPEED_RANGE.step}
                onValueChange={(v) => updateSoundField("playback_speed", round2(v as number))}
                class="studio-setting-slider"
              />
            </div>
          </div>
          <div class="studio-setting-row">
            <div class="studio-setting-label">
              <strong>Każda następna kwestia</strong>
              <span>Maksymalne przyspieszenie doganiania</span>
            </div>
            <div class="flex items-center gap-2">
              <span class="studio-setting-value">
                {round2(
                  wizard.settingsForm.sound.max_catch_up_speed ?? SOUND_MAX_CATCH_UP_DEFAULT,
                ).toFixed(2)}×
              </span>
              <Slider
                type="single"
                value={wizard.settingsForm.sound.max_catch_up_speed ?? SOUND_MAX_CATCH_UP_DEFAULT}
                min={SOUND_SPEED_RANGE.min}
                max={SOUND_SPEED_RANGE.max}
                step={SOUND_SPEED_RANGE.step}
                onValueChange={(v) => updateSoundField("max_catch_up_speed", round2(v as number))}
                class="studio-setting-slider"
              />
            </div>
          </div>
        {:else}
          <p class="text-foreground-muted flex items-center gap-2 text-sm">
            <Info class="size-3.5" />
            Wyłączone — użyte zostaną globalne ustawienia dźwięku.
          </p>
        {/if}
      </div>
    </section>

    <!-- OCR -->
    <section class="studio-panel" data-on={wizard.settingsForm.ocrEnabled}>
      <div class="studio-panel-heading studio-settings-head">
        <div class="flex min-w-0 items-start gap-2.5">
          <span class="studio-panel-glyph" data-on={wizard.settingsForm.ocrEnabled}
            ><ScanText class="size-4" /></span
          >
          <div class="min-w-0">
            <h3>OCR</h3>
            <p>
              Interwał przechwytywania, tryb adaptacyjny, progi jakości i strategia dopasowania.
              Wymaga
              <code>preset.json</code>.
            </p>
          </div>
        </div>
        <Switch
          checked={wizard.settingsForm.ocrEnabled}
          onCheckedChange={setOcrEnabled}
          aria-label="Włącz nadpisania OCR"
        />
      </div>

      <div class="studio-panel-body studio-settings-body">
        {#if !wizard.folderSummary?.has_preset}
          <p class="text-foreground-muted flex items-center gap-2 text-sm">
            <Info class="size-3.5" />
            Folder nie zawiera <code>preset.json</code> — nadpisania OCR nie będą miały efektu.
          </p>
        {/if}

        {#if wizard.settingsForm.ocrEnabled}
          <div class="studio-setting-row">
            <div class="studio-setting-label">
              <strong>Interwał przechwytywania</strong>
              <span>Jak często robimy zrzut ROI</span>
            </div>
            <div class="flex items-center gap-2">
              <span class="studio-setting-value">
                {wizard.settingsForm.ocr.capture_interval ?? OCR_CAPTURE_INTERVAL_DEFAULT} ms
              </span>
              <Slider
                type="single"
                value={wizard.settingsForm.ocr.capture_interval ?? OCR_CAPTURE_INTERVAL_DEFAULT}
                min={OCR_CAPTURE_INTERVAL_RANGE.min}
                max={OCR_CAPTURE_INTERVAL_RANGE.max}
                step={OCR_CAPTURE_INTERVAL_RANGE.step}
                onValueChange={(v) => updateOcrField("capture_interval", v as number)}
                class="studio-setting-slider"
              />
            </div>
          </div>
          <div class="studio-setting-row">
            <div class="studio-setting-label">
              <strong>Adaptacyjne przechwytywanie</strong>
              <span>Zwalnia tempo, gdy ekran się nie zmienia</span>
            </div>
            <Switch
              checked={wizard.settingsForm.ocr.adaptive_capture ?? true}
              onCheckedChange={(v) => updateOcrField("adaptive_capture", v)}
            />
          </div>
          {#if wizard.settingsForm.ocr.adaptive_capture !== false}
            <div class="studio-setting-row">
              <div class="studio-setting-label">
                <strong>Cisza przed backoffem</strong>
                <span>Każdy pusty tick to jeden interwał przechwytywania</span>
              </div>
              <div class="flex items-center gap-2">
                <span
                  class="studio-setting-value"
                  data-derived
                  title="{backoffTicks} × {captureIntervalMs} ms = {backoffSeconds} s ciszy"
                >
                  {backoffTicks}
                  <span class="studio-dim">({backoffSeconds.toFixed(1)} s)</span>
                </span>
                <Slider
                  type="single"
                  value={wizard.settingsForm.ocr.backoff_after_quiet_ticks ??
                    OCR_BACKOFF_TICKS_DEFAULT}
                  min={OCR_BACKOFF_TICKS_RANGE.min}
                  max={OCR_BACKOFF_TICKS_RANGE.max}
                  step={OCR_BACKOFF_TICKS_RANGE.step}
                  onValueChange={(v) => updateOcrField("backoff_after_quiet_ticks", v as number)}
                  class="studio-setting-slider"
                />
              </div>
            </div>
            <div class="studio-setting-row">
              <div class="studio-setting-label">
                <strong>Maks. interwał backoffu</strong>
                <span>Najdłuższa przerwa między zrzutami</span>
              </div>
              <div class="flex items-center gap-2">
                <span class="studio-setting-value">
                  {wizard.settingsForm.ocr.backoff_max_interval_ms ?? OCR_BACKOFF_INTERVAL_DEFAULT} ms
                </span>
                <Slider
                  type="single"
                  value={wizard.settingsForm.ocr.backoff_max_interval_ms ??
                    OCR_BACKOFF_INTERVAL_DEFAULT}
                  min={OCR_BACKOFF_INTERVAL_RANGE.min}
                  max={OCR_BACKOFF_INTERVAL_RANGE.max}
                  step={OCR_BACKOFF_INTERVAL_RANGE.step}
                  onValueChange={(v) => updateOcrField("backoff_max_interval_ms", v as number)}
                  class="studio-setting-slider"
                />
              </div>
            </div>
          {/if}
          <div class="studio-setting-row">
            <div class="studio-setting-label">
              <strong>Próg pewności</strong>
              <span>Poniżej tej pewności rozpoznania tekst jest odrzucany</span>
            </div>
            <div class="flex items-center gap-2">
              <span class="studio-setting-value">
                {round2(
                  wizard.settingsForm.ocr.confidence_threshold ?? OCR_CONFIDENCE_DEFAULT,
                ).toFixed(2)}
              </span>
              <Slider
                type="single"
                value={wizard.settingsForm.ocr.confidence_threshold ?? OCR_CONFIDENCE_DEFAULT}
                min={OCR_CONFIDENCE_RANGE.min}
                max={OCR_CONFIDENCE_RANGE.max}
                step={OCR_CONFIDENCE_RANGE.step}
                onValueChange={(v) => updateOcrField("confidence_threshold", round2(v as number))}
                class="studio-setting-slider"
              />
            </div>
          </div>
          <div class="studio-setting-row">
            <div class="studio-setting-label">
              <strong>Minimalna długość tekstu</strong>
              <span>Krótsze odczyty są odrzucane jako szum OCR</span>
            </div>
            <div class="flex items-center gap-2">
              <span class="studio-setting-value">
                {wizard.settingsForm.ocr.min_text_length ?? OCR_MIN_TEXT_DEFAULT} znaków
              </span>
              <Slider
                type="single"
                value={wizard.settingsForm.ocr.min_text_length ?? OCR_MIN_TEXT_DEFAULT}
                min={OCR_MIN_TEXT_RANGE.min}
                max={OCR_MIN_TEXT_RANGE.max}
                step={OCR_MIN_TEXT_RANGE.step}
                onValueChange={(v) => updateOcrField("min_text_length", v as number)}
                class="studio-setting-slider"
              />
            </div>
          </div>
          <div class="studio-setting-row">
            <div class="studio-setting-label">
              <strong>Próg stabilizacji tekstu</strong>
              <span>Jak zgodny musi być kolejny odczyt, by napis uznać za ustabilizowany</span>
            </div>
            <div class="flex items-center gap-2">
              <span class="studio-setting-value">
                {round2(
                  wizard.settingsForm.ocr.emission_similarity ?? OCR_EMISSION_DEFAULT,
                ).toFixed(2)}
              </span>
              <Slider
                type="single"
                value={wizard.settingsForm.ocr.emission_similarity ?? OCR_EMISSION_DEFAULT}
                min={OCR_EMISSION_RANGE.min}
                max={OCR_EMISSION_RANGE.max}
                step={OCR_EMISSION_RANGE.step}
                onValueChange={(v) => updateOcrField("emission_similarity", round2(v as number))}
                class="studio-setting-slider"
              />
            </div>
          </div>
          <div class="studio-setting-row">
            <div class="studio-setting-label">
              <strong>Klatki stabilizacji</strong>
              <span>Ile razy z rzędu napis musi się powtórzyć przed odtworzeniem</span>
            </div>
            <div class="flex items-center gap-2">
              <span class="studio-setting-value">
                {wizard.settingsForm.ocr.stable_frames ?? OCR_STABLE_FRAMES_DEFAULT} klatek
              </span>
              <Slider
                type="single"
                value={wizard.settingsForm.ocr.stable_frames ?? OCR_STABLE_FRAMES_DEFAULT}
                min={OCR_STABLE_FRAMES_RANGE.min}
                max={OCR_STABLE_FRAMES_RANGE.max}
                step={OCR_STABLE_FRAMES_RANGE.step}
                onValueChange={(v) => updateOcrField("stable_frames", v as number)}
                class="studio-setting-slider"
              />
            </div>
          </div>
          <div class="studio-setting-row">
            <div class="studio-setting-label">
              <strong>Pomijaj detekcję przy stałym napisie</strong>
              <span>Oszczędza CPU, gdy obszar napisu się nie zmienia</span>
            </div>
            <Switch
              checked={wizard.settingsForm.ocr.hold_skip_detection ?? OCR_HOLD_SKIP_DEFAULT}
              onCheckedChange={(v) => updateOcrField("hold_skip_detection", v)}
              aria-label="Pomijaj detekcję przy stałym napisie"
            />
          </div>
          {#if wizard.settingsForm.ocr.hold_skip_detection !== false}
            <div class="studio-setting-row">
              <div class="studio-setting-label">
                <strong>Wymuszona ponowna detekcja</strong>
                <span>Po tylu pominiętych klatkach model uruchamia się mimo wszystko</span>
              </div>
              <div class="flex items-center gap-2">
                <span class="studio-setting-value">
                  {wizard.settingsForm.ocr.hold_redetect_ticks ?? OCR_HOLD_REDETECT_DEFAULT} klatek
                </span>
                <Slider
                  type="single"
                  value={wizard.settingsForm.ocr.hold_redetect_ticks ?? OCR_HOLD_REDETECT_DEFAULT}
                  min={OCR_HOLD_REDETECT_RANGE.min}
                  max={OCR_HOLD_REDETECT_RANGE.max}
                  step={OCR_HOLD_REDETECT_RANGE.step}
                  onValueChange={(v) => updateOcrField("hold_redetect_ticks", v as number)}
                  class="studio-setting-slider"
                />
              </div>
            </div>
          {/if}
          <div class="studio-field studio-strategy">
            <span class="studio-field-label" id="ocr-strategy-label">Strategia dopasowania</span>
            <div class="studio-segmented" role="radiogroup" aria-labelledby="ocr-strategy-label">
              {#each OCR_STRATEGIES as s (s.value)}
                {@const selected =
                  (wizard.settingsForm.ocr.match_strategy ?? OCR_DEFAULT_STRATEGY) === s.value}
                <button
                  type="button"
                  role="radio"
                  aria-checked={selected}
                  onclick={() => updateOcrField("match_strategy", s.value)}
                >
                  {s.label}
                </button>
              {/each}
            </div>
            <p class="text-foreground-muted text-sm">
              {OCR_STRATEGIES.find(
                (s) => s.value === (wizard.settingsForm.ocr.match_strategy ?? OCR_DEFAULT_STRATEGY),
              )?.desc}
            </p>
          </div>
        {:else}
          <p class="text-foreground-muted flex items-center gap-2 text-sm">
            <Info class="size-3.5" />
            Wyłączone — użyte zostaną globalne ustawienia OCR.
          </p>
        {/if}
      </div>
    </section>

    <!-- HOOK -->
    <section class="studio-panel" data-on={wizard.settingsForm.hookEnabled}>
      <div class="studio-panel-heading studio-settings-head">
        <div class="flex min-w-0 items-start gap-2.5">
          <span class="studio-panel-glyph" data-on={wizard.settingsForm.hookEnabled}
            ><Webhook class="size-4" /></span
          >
          <div class="min-w-0">
            <h3>HOOK</h3>
            <p>Strategia dopasowania dla sesji HOOK. Wymaga <code>plugin.dll</code>.</p>
          </div>
        </div>
        <Switch
          checked={wizard.settingsForm.hookEnabled}
          onCheckedChange={setHookEnabled}
          aria-label="Włącz nadpisania HOOK"
        />
      </div>

      <div class="studio-panel-body studio-settings-body">
        {#if !wizard.folderSummary?.has_plugin}
          <p class="text-foreground-muted flex items-center gap-2 text-sm">
            <Info class="size-3.5" />
            Folder nie zawiera <code>plugin.dll</code> — nadpisania HOOK nie będą miały efektu.
          </p>
        {/if}

        {#if wizard.settingsForm.hookEnabled}
          <div class="studio-field">
            <span class="studio-field-label" id="hook-strategy-label">Strategia dopasowania</span>
            <div class="studio-segmented" role="radiogroup" aria-labelledby="hook-strategy-label">
              {#each HOOK_STRATEGIES as s (s.value)}
                {@const selected =
                  (wizard.settingsForm.hook.match_strategy ?? HOOK_DEFAULT_STRATEGY) === s.value}
                <button
                  type="button"
                  role="radio"
                  aria-checked={selected}
                  onclick={() => (wizard.settingsForm.hook = { match_strategy: s.value })}
                >
                  {s.label}
                </button>
              {/each}
            </div>
            <p class="text-foreground-muted text-sm">
              {HOOK_STRATEGIES.find(
                (s) =>
                  s.value === (wizard.settingsForm.hook.match_strategy ?? HOOK_DEFAULT_STRATEGY),
              )?.desc}
            </p>
          </div>
        {:else}
          <p class="text-foreground-muted flex items-center gap-2 text-sm">
            <Info class="size-3.5" />
            Wyłączone — użyte zostaną dokładne dopasowania (domyślne).
          </p>
        {/if}
      </div>
    </section>
  </div>
</section>
