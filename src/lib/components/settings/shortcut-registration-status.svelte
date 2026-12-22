<script lang="ts">
  import LoaderCircle from "@lucide/svelte/icons/loader-circle";
  import CircleAlert from "@lucide/svelte/icons/circle-alert";
  import CircleCheck from "@lucide/svelte/icons/circle-check";
  import RefreshCw from "@lucide/svelte/icons/refresh-cw";
  import { Button } from "#lib/components/ui/button/index.ts";
  import { shortcutStatusStore } from "#lib/stores/shortcut-status.svelte.ts";
  import {
    comparePortalTrigger,
    shortcutBackendLabel,
    translateShortcutReason,
  } from "#lib/utils/shortcut-status.ts";
  import { cn } from "#lib/utils.ts";

  const status = $derived(shortcutStatusStore.status);
  const error = $derived(shortcutStatusStore.error);
  const observationError = $derived(shortcutStatusStore.observationError);
  const loading = $derived(shortcutStatusStore.loading);
  const retrying = $derived(shortcutStatusStore.retrying);
  const retryError = $derived(shortcutStatusStore.retryError);

  const changedTriggers = $derived(
    status?.bindings.some(
      (binding) =>
        comparePortalTrigger(binding.accelerator, binding.active_trigger) === "different",
    ) ?? false,
  );
  const reason = $derived(translateShortcutReason(status?.reason));
  const backend = $derived(status ? shortcutBackendLabel(status.backend) : null);

  type Tone = "success" | "warning" | "danger" | "info";

  const toneClasses: Record<Tone, string> = {
    success: "border-success/40 border-l-2 text-success",
    warning: "border-warning/40 border-l-2 text-warning",
    danger: "border-destructive/40 border-l-2 text-destructive",
    info: "border-info/40 border-l-2 text-info",
  };

  const tone = $derived.by((): Tone => {
    if (!status) return "info";
    if (status.state === "failed") return "danger";
    if (status.state === "active" && !changedTriggers) return "success";
    return "warning";
  });

  const title = $derived.by(() => {
    if (!status) return "";
    switch (status.state) {
      case "pending":
        return "Rejestrowanie skrótów…";
      case "active":
        return changedTriggers
          ? "Skróty są zarejestrowane, ale system przypisał inne klawisze"
          : "Skróty globalne są aktywne";
      case "partial":
        return "Część skrótów nie działa";
      case "failed":
        return "Skróty globalne nie są aktywne";
      case "unsupported":
        return "Skróty globalne są niedostępne w tej sesji";
    }
  });

  const description = $derived.by(() => {
    if (!status) return "";
    switch (status.state) {
      case "pending":
        return "System może wyświetlić prośbę o zatwierdzenie. Zapisane skróty pozostają bez zmian.";
      case "active":
        return changedTriggers
          ? "Sprawdź ostrzeżenia przy poszczególnych akcjach i ponów rejestrację, jeśli przypisania mają być inne."
          : "Wszystkie zapisane skróty zostały zarejestrowane.";
      case "partial":
        return "Niektóre akcje nie mają aktywnego skrótu. Zapisane ustawienia pozostają bez zmian.";
      case "failed":
        return "Żaden zapisany skrót nie został zarejestrowany. Możesz ponowić próbę.";
      case "unsupported":
        return "Nie ma kanału rejestracji skrótów. Po zmianie sesji możesz spróbować ponownie.";
    }
  });

  const retryable = $derived(
    status !== null &&
      (status.state === "partial" ||
        status.state === "failed" ||
        status.state === "unsupported" ||
        changedTriggers),
  );
  const refreshable = $derived(status !== null && status.state === "pending");
</script>

{#if observationError}
  <div
    role="alert"
    class="border-warning/40 border-l-2 text-warning flex flex-col gap-2 rounded-xl border px-4 py-3 text-xs"
    aria-live="polite"
  >
    <div class="flex items-start gap-2">
      <CircleAlert class="mt-0.5 size-4 shrink-0" aria-hidden="true" />
      <div class="flex min-w-0 flex-col gap-1">
        <p class="font-semibold">Nie można nasłuchiwać zmian stanu skrótów</p>
        <p class="text-warning/85 leading-relaxed">
          Stan poniżej pochodzi z ostatniego odczytu. Aktywacja, zmiana lub utrata skrótu w portalu
          nie zaktualizuje tej strony, dopóki nasłuchiwanie nie zostanie przywrócone.
        </p>
        <p class="text-warning/80 font-mono text-[11px] break-words">{observationError}</p>
      </div>
    </div>
    <Button
      variant="outline"
      size="xs"
      class="border-warning/40 text-warning hover:bg-warning/10 w-fit"
      onclick={() => void shortcutStatusStore.refresh()}
    >
      <RefreshCw class="size-3" />
      Przywróć nasłuchiwanie
    </Button>
  </div>
{/if}

{#if error}
  <div
    role="alert"
    class="border-warning/40 border-l-2 text-warning flex flex-col gap-2 rounded-xl border px-4 py-3 text-xs"
  >
    <div class="flex items-start gap-2">
      <CircleAlert class="mt-0.5 size-4 shrink-0" aria-hidden="true" />
      <div class="flex min-w-0 flex-col gap-1">
        <p class="font-semibold">Nie udało się odczytać stanu rejestracji skrótów</p>
        <p class="text-warning/85 leading-relaxed">
          Zapisane skróty pozostają bez zmian, ale nie wiadomo, które z nich działają w tej sesji.
        </p>
        <p class="text-warning/80 font-mono text-[11px] break-words">{error}</p>
      </div>
    </div>
    <Button
      variant="outline"
      size="xs"
      class="border-warning/40 text-warning hover:bg-warning/10 w-fit"
      onclick={() => void shortcutStatusStore.refresh()}
    >
      <RefreshCw class="size-3" />
      Sprawdź ponownie
    </Button>
  </div>
{:else if loading}
  <p role="status" class="text-foreground-muted flex items-center gap-2 text-xs" aria-live="polite">
    <LoaderCircle class="size-3.5 animate-spin" aria-hidden="true" />
    Sprawdzanie stanu rejestracji skrótów…
  </p>
{:else if !status}
  <div
    role="status"
    class="border-border bg-surface text-foreground-muted flex flex-col gap-2 rounded-xl border px-4 py-3 text-xs"
  >
    <div class="flex items-start gap-2">
      <CircleAlert class="mt-0.5 size-4 shrink-0" aria-hidden="true" />
      <div class="flex flex-col gap-1">
        <p class="font-semibold">Stan rejestracji skrótów nie został jeszcze odczytany</p>
        <p>Zapisane skróty pozostają bez zmian. Odśwież stan, aby sprawdzić, które działają.</p>
      </div>
    </div>
    <Button
      variant="outline"
      size="xs"
      class="w-fit"
      onclick={() => void shortcutStatusStore.refresh()}
    >
      <RefreshCw class="size-3" />
      Odśwież stan
    </Button>
  </div>
{:else}
  <div
    role={status.state === "failed" ? "alert" : "status"}
    class={cn("flex flex-col gap-2 rounded-xl border px-4 py-3 text-xs", toneClasses[tone])}
    aria-live="polite"
  >
    <div class="flex items-start gap-2">
      {#if tone === "success"}
        <CircleCheck class="mt-0.5 size-4 shrink-0" aria-hidden="true" />
      {:else if status.state === "pending"}
        <LoaderCircle class="mt-0.5 size-4 shrink-0 animate-spin" aria-hidden="true" />
      {:else}
        <CircleAlert class="mt-0.5 size-4 shrink-0" aria-hidden="true" />
      {/if}
      <div class="flex min-w-0 flex-col gap-1">
        <p class="font-semibold">{title}</p>
        <p class="leading-relaxed opacity-90">{description}</p>
        {#if reason}
          <p class="leading-relaxed opacity-90">{reason}</p>
        {/if}
        {#if backend}
          <p class="font-mono text-[11px] opacity-75">Kanał: {backend}</p>
        {/if}
      </div>
    </div>

    {#if retryable || refreshable || retryError}
      <div class="flex flex-wrap items-center gap-2">
        {#if retryable}
          <Button
            variant="outline"
            size="xs"
            class="border-current/30 text-current hover:bg-current/10"
            disabled={retrying}
            onclick={() => void shortcutStatusStore.retryRegistration()}
          >
            {#if retrying}
              <LoaderCircle class="size-3 animate-spin" aria-hidden="true" />
              Ponawiam…
            {:else}
              <RefreshCw class="size-3" />
              Ponów rejestrację
            {/if}
          </Button>
        {/if}
        {#if refreshable}
          <Button
            variant="outline"
            size="xs"
            class="border-current/30 text-current hover:bg-current/10"
            onclick={() => void shortcutStatusStore.refresh()}
          >
            <RefreshCw class="size-3" />
            Odśwież stan
          </Button>
        {/if}
        {#if retryError}
          <p class="text-destructive w-full break-words font-mono text-[11px]">
            Nie udało się ponowić rejestracji: {retryError}
          </p>
        {/if}
      </div>
    {/if}
  </div>
{/if}
