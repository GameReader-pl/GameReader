<script lang="ts">
  import CircleAlert from "@lucide/svelte/icons/circle-alert";
  import LoaderCircle from "@lucide/svelte/icons/loader-circle";
  import Monitor from "@lucide/svelte/icons/monitor";
  import RefreshCw from "@lucide/svelte/icons/refresh-cw";
  import { Button } from "#lib/components/ui/button/index.ts";
  import { overlayStatusStore } from "#lib/stores/overlay-status.svelte.ts";
  import { platformStore } from "#lib/stores/platform.svelte.ts";
  import { translateOverlayReason } from "#lib/utils/shortcut-status.ts";
  import { cn } from "#lib/utils.ts";

  type Props = {
    /** True while the monitor view is showing an active session. */
    activeSession?: boolean;
    /** Opens the portal source picker for a monitor-source recovery. */
    onSelectMonitorSource?: () => void | Promise<void>;
    class?: string;
  };

  let { activeSession = false, onSelectMonitorSource, class: className }: Props = $props();

  const status = $derived(overlayStatusStore.status);
  const error = $derived(overlayStatusStore.error);
  const observationError = $derived(overlayStatusStore.observationError);
  const loading = $derived(overlayStatusStore.loading);
  const retrying = $derived(overlayStatusStore.retrying);
  const retryError = $derived(overlayStatusStore.retryError);

  let recovering = $state(false);
  let recoveryError = $state<string | null>(null);

  // An unsupported platform already has a capability notice in setup. While a
  // session is active that notice is not on screen, so the session monitor
  // renders the same operational reason here. A supported platform must always
  // show the backend's unavailable reason (for example a missing managed
  // overlay after a shortcut path failure).
  const showUnavailable = $derived(
    status?.state === "unavailable" &&
      (activeSession || platformStore.overlay || !platformStore.loaded),
  );
  const showStatus = $derived(status?.state === "failed" || showUnavailable);
  // A pending or failed capability read keeps every runtime action closed; a
  // backend failure never makes an unsupported platform action callable.
  const actionsAvailable = $derived(platformStore.loaded && platformStore.overlay);

  const title = $derived.by(() => {
    if (status?.state !== "failed") return "Nakładka nie jest dostępna w tej sesji";
    // Keep both cases explicit: `retry` can succeed without changing the
    // capture source, while `select_monitor_source` needs a new portal pick.
    switch (status.recovery) {
      case "retry":
        return "Nie udało się pokazać nakładki";
      case "select_monitor_source":
        return "Nakładka nie może zostać umieszczona nad tym źródłem";
      default:
        return "Nakładka zgłosiła błąd";
    }
  });

  const translatedReason = $derived(translateOverlayReason(status?.reason));
  const reasonIsGeneric = $derived(
    translatedReason?.startsWith("Backend zgłosił ograniczenie:") ?? false,
  );
  const description = $derived.by(() => {
    if (status?.state === "failed" && reasonIsGeneric) {
      return "Nakładka zgłosiła błąd operacyjny. Szczegóły techniczne znajdują się poniżej.";
    }
    return (
      translatedReason ??
      "Backend nie przekazał szczegółowego powodu. Sprawdź stan ponownie po zmianie źródła lub sesji."
    );
  });

  async function recoverSource(): Promise<void> {
    if (!onSelectMonitorSource || recovering) return;
    recovering = true;
    recoveryError = null;
    try {
      await onSelectMonitorSource();
    } catch (cause) {
      recoveryError = String(cause);
    } finally {
      recovering = false;
    }
  }
</script>

{#if error}
  <div
    role="alert"
    class={cn(
      "border-warning/40 border-l-2 text-warning flex flex-col gap-2 rounded-xl border px-4 py-3 text-xs",
      className,
    )}
    aria-live="polite"
  >
    <div class="flex items-start gap-2">
      <CircleAlert class="mt-0.5 size-4 shrink-0" aria-hidden="true" />
      <div class="flex min-w-0 flex-col gap-1">
        <p class="font-semibold">Nie udało się odczytać stanu operacyjnego nakładki</p>
        <p class="text-warning/85 leading-relaxed">
          Nie wiadomo, czy nakładka działa w tej sesji. Sesja OCR i lektor nie zależą od tego
          odczytu.
        </p>
        <p class="text-warning/80 font-mono text-ui-meta break-words">{error}</p>
      </div>
    </div>
    <Button
      variant="outline"
      size="xs"
      class="border-warning/40 text-warning hover:bg-warning/10 w-fit"
      disabled={loading}
      onclick={() => void overlayStatusStore.refresh()}
    >
      {#if loading}
        <LoaderCircle class="size-3 animate-spin" aria-hidden="true" />
        Sprawdzam…
      {:else}
        <RefreshCw class="size-3" />
        Sprawdź stan nakładki
      {/if}
    </Button>
  </div>
{/if}

{#if showStatus && status}
  <div
    role={status.state === "failed" ? "alert" : "status"}
    class={cn(
      "flex flex-col gap-2 rounded-xl border px-4 py-3 text-xs",
      status.state === "failed"
        ? "border-destructive/40 border-l-2 text-destructive"
        : "border-warning/40 border-l-2 text-warning",
      className,
    )}
    aria-live="polite"
  >
    <div class="flex items-start gap-2">
      <CircleAlert class="mt-0.5 size-4 shrink-0" aria-hidden="true" />
      <div class="flex min-w-0 flex-col gap-1">
        <p class="font-semibold">{title}</p>
        <p class="leading-relaxed opacity-90">{description}</p>
        {#if status.reason}
          <p class="font-mono text-ui-meta leading-relaxed break-words opacity-75">
            {status.reason}
          </p>
        {/if}
        {#if status.recovery === "select_monitor_source"}
          <p class="leading-relaxed opacity-90">
            Wybierz źródło typu monitor. Zatrzymanie sesji nastąpi tylko po kliknięciu akcji
            odzyskiwania.
          </p>
        {/if}
        <p class="leading-relaxed opacity-90">
          Sesja OCR i lektor działają normalnie; nakładka nie jest warunkiem ich działania.
        </p>
      </div>
    </div>

    <div class="flex flex-wrap items-center gap-2">
      {#if status.state === "failed" && status.recovery === "retry" && activeSession && actionsAvailable}
        <Button
          variant="outline"
          size="xs"
          class="border-current/30 text-current hover:bg-current/10"
          disabled={retrying}
          onclick={() => void overlayStatusStore.retry()}
        >
          {#if retrying}
            <LoaderCircle class="size-3 animate-spin" aria-hidden="true" />
            Ponawiam…
          {:else}
            <RefreshCw class="size-3" />
            Ponów próbę
          {/if}
        </Button>
      {/if}
      {#if status.state === "failed" && status.recovery === "select_monitor_source" && onSelectMonitorSource && actionsAvailable}
        <Button
          variant="outline"
          size="xs"
          class="border-current/30 text-current hover:bg-current/10"
          disabled={recovering}
          onclick={recoverSource}
        >
          {#if recovering}
            <LoaderCircle class="size-3 animate-spin" aria-hidden="true" />
            Otwieram wybór źródła…
          {:else}
            <Monitor class="size-3" />
            {activeSession ? "Zatrzymaj sesję i wybierz monitor" : "Wybierz monitor"}
          {/if}
        </Button>
      {/if}
      <Button
        variant="ghost"
        size="xs"
        class="text-current hover:bg-current/10"
        disabled={loading}
        onclick={() => void overlayStatusStore.refresh()}
      >
        {#if loading}
          <LoaderCircle class="size-3 animate-spin" aria-hidden="true" />
          Sprawdzam…
        {:else}
          <RefreshCw class="size-3" />
          Odśwież stan
        {/if}
      </Button>
    </div>

    {#if retryError}
      <p class="w-full font-mono text-ui-meta break-words">
        Nie udało się ponowić nakładki: {retryError}
      </p>
    {/if}
    {#if recoveryError}
      <p class="w-full font-mono text-ui-meta break-words">
        Nie udało się otworzyć wyboru źródła: {recoveryError}
      </p>
    {/if}
  </div>
{/if}

{#if activeSession && observationError}
  <div
    role="alert"
    class={cn(
      "border-warning/40 border-l-2 text-warning flex flex-col gap-2 rounded-xl border px-4 py-3 text-xs",
      className,
    )}
    aria-live="polite"
  >
    <div class="flex items-start gap-2">
      <CircleAlert class="mt-0.5 size-4 shrink-0" aria-hidden="true" />
      <div class="flex min-w-0 flex-col gap-1">
        <p class="font-semibold">Nie można nasłuchiwać zmian stanu nakładki</p>
        <p class="text-warning/85 leading-relaxed">
          Kolejne błędy nakładki nie pojawią się tutaj automatycznie, dopóki nasłuchiwanie nie
          zostanie przywrócone. Sesja OCR i lektor działają dalej.
        </p>
        <p class="text-warning/80 font-mono text-ui-meta break-words">{observationError}</p>
      </div>
    </div>
    <Button
      variant="outline"
      size="xs"
      class="border-warning/40 text-warning hover:bg-warning/10 w-fit"
      onclick={() => void overlayStatusStore.refresh()}
    >
      <RefreshCw class="size-3" />
      Przywróć nasłuchiwanie
    </Button>
  </div>
{/if}
