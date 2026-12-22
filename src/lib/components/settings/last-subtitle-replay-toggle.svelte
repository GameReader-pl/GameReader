<script lang="ts">
  import RepeatOff from "@lucide/svelte/icons/repeat-off";
  import { Switch } from "#lib/components/ui/switch/index.ts";
  import { settingsStore } from "#lib/stores/settings.svelte.ts";

  let {
    variant = "settings",
    disabled = false,
    disabledReason = null,
  }: {
    variant?: "settings" | "compact";
    disabled?: boolean;
    disabledReason?: string | null;
  } = $props();

  const uid = $props.id();
  const labelId = `${uid}-label`;
  const descriptionId = `${uid}-description`;
  const errorId = `${uid}-error`;

  const checked = $derived(settingsStore.state?.system.suppress_last_subtitle_replay ?? true);
  const unavailable = $derived(disabled || !settingsStore.loaded);
  const error = $derived(
    settingsStore.systemErrorFields.has("suppress_last_subtitle_replay")
      ? settingsStore.systemError
      : null,
  );
  const describedBy = $derived(error ? `${descriptionId} ${errorId}` : descriptionId);

  function onCheckedChange(value: boolean) {
    settingsStore.updateSystem({ suppress_last_subtitle_replay: value });
  }
</script>

{#if variant === "settings"}
  <section class="setting-row">
    <div class="flex items-center gap-3">
      <span class="setting-icon" aria-hidden="true"><RepeatOff class="size-5" /></span>
      <div class="flex-1">
        <div class="flex items-center justify-between gap-4">
          <div>
            <span id={labelId} class="text-foreground font-medium"
              >Pomijaj powtórki ostatniej kwestii</span
            >
            <p id={descriptionId} class="text-foreground-muted text-xs">
              Po powrocie z menu gry ta sama kwestia nie zostanie odtworzona. Nowe kwestie działają
              bez zmian. Opcja dotyczy sesji OCR i działa od następnego startu.
            </p>
            {#if error}
              <p id={errorId} role="alert" class="text-destructive mt-1 text-xs">
                Nie udało się zapisać ustawienia — przywrócono poprzednią wartość.
              </p>
            {/if}
          </div>
          <Switch
            {checked}
            disabled={unavailable}
            aria-labelledby={labelId}
            aria-describedby={describedBy}
            {onCheckedChange}
          />
        </div>
      </div>
    </div>
  </section>
{:else}
  <div class="border-border flex items-center justify-between gap-4 border-b py-3">
    <div class="flex min-w-0 flex-col gap-0.5">
      <span id={labelId} class="text-foreground text-sm">Pomijaj powtórki ostatniej kwestii</span>
      <p id={descriptionId} class="text-foreground-subtle text-xs leading-relaxed">
        Po powrocie z menu ta sama kwestia nie zostanie odtworzona. Dotyczy sesji OCR.
      </p>
      {#if disabled && disabledReason}
        <p class="text-foreground-subtle text-xs leading-relaxed">{disabledReason}</p>
      {/if}
      {#if error}
        <p id={errorId} role="alert" class="text-destructive text-xs leading-relaxed">
          Nie udało się zapisać ustawienia — przywrócono poprzednią wartość.
        </p>
      {/if}
    </div>
    <Switch
      size="sm"
      {checked}
      disabled={unavailable}
      aria-labelledby={labelId}
      aria-describedby={describedBy}
      {onCheckedChange}
    />
  </div>
{/if}
