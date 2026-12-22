<script lang="ts">
  import { onDestroy } from "svelte";
  import Cast from "@lucide/svelte/icons/cast";
  import Monitor from "@lucide/svelte/icons/monitor";
  import RefreshCw from "@lucide/svelte/icons/refresh-cw";
  import { Button } from "#lib/components/ui/button/index.ts";
  import { commands, type CaptureTarget, type CaptureTargetInfo } from "#lib/bindings.ts";
  import { releasePortalTarget, type PortalTarget } from "./portal-capture";

  type Props = {
    selected: CaptureTarget | null;
    onSelected: (target: CaptureTarget) => void;
    onCleared: () => void;
    /**
     * One-shot request from the session page to open the system picker (used
     * after an overlay monitor-source recovery). The component calls
     * `onSelectionRequestConsumed` when it starts the attempt, so a later
     * remount does not open the picker again.
     */
    selectionRequest?: number;
    onSelectionRequestConsumed?: () => void;
  };

  let {
    selected,
    onSelected,
    onCleared,
    selectionRequest = 0,
    onSelectionRequestConsumed,
  }: Props = $props();

  let selecting = $state(false);
  let error = $state<string | null>(null);
  let info = $state<CaptureTargetInfo | null>(null);
  let infoError = $state<string | null>(null);
  let preview = $state<string | null>(null);
  let previewError = $state<string | null>(null);

  let detailKey = $state<string | null>(null);
  let detailGeneration = 0;
  // A portal pick is an async native dialog with no cancellation command. The
  // component may be destroyed while it is open, so remember disposal and the
  // attempt generation: a late handle must be released instead of published,
  // and a resolved attempt must not resurrect a replaced picker.
  let disposed = false;
  let selectionGeneration = 0;

  const portalTarget = $derived(selected?.kind === "portal" ? (selected as PortalTarget) : null);

  function describeSelectionError(cause: unknown, hadSelection: boolean): string {
    const message = String(cause);
    if (/cancelled|canceled|dismissed/i.test(message)) {
      return hadSelection
        ? "Nie wybrano nowego źródła. Poprzednie źródło zostało zwolnione — wybierz je ponownie, aby kontynuować."
        : "Nie wybrano źródła. Wybierz je ponownie, aby rozpocząć sesję.";
    }
    return `Nie udało się wybrać źródła przechwytywania: ${message}`;
  }

  async function loadDetails(target: PortalTarget) {
    const generation = ++detailGeneration;
    info = null;
    infoError = null;
    preview = null;
    previewError = null;

    const [infoResult, thumbnailResult] = await Promise.allSettled([
      commands.getCaptureTargetInfo(target),
      commands.captureTargetThumbnails([target]),
    ]);
    if (generation !== detailGeneration) return;

    if (infoResult.status === "fulfilled") {
      info = infoResult.value;
    } else {
      infoError = String(infoResult.reason);
    }

    if (thumbnailResult.status === "fulfilled") {
      const result = thumbnailResult.value.results[0];
      preview = result?.data_url ?? null;
      previewError = result?.error ?? (result ? null : "Nie zwrócono podglądu źródła.");
    } else {
      previewError = String(thumbnailResult.reason);
    }
  }

  async function choose() {
    if (selecting) return;
    const hadSelection = portalTarget !== null;
    const generation = ++selectionGeneration;
    selecting = true;
    error = null;
    // The backend releases the previous portal session before it opens the
    // system picker. Clearing the target here keeps the page from offering a
    // handle the backend just invalidated when the user cancels.
    onCleared();
    detailGeneration++;
    detailKey = null;
    info = null;
    infoError = null;
    preview = null;
    previewError = null;

    try {
      const target = await commands.selectPortalCaptureTarget();
      if (disposed || generation !== selectionGeneration) {
        // The picker that opened this system dialog is gone. The backend has
        // already authorized the source, so release it; publishing it here
        // would leave an unowned capture stream running after setup was left.
        if (target.kind === "portal") {
          await releasePortalTarget(target.id, "portal picker was destroyed before publishing");
        }
        return;
      }
      if (target.kind !== "portal") {
        throw new Error("Backend zwrócił cel przechwytywania inny niż źródło portalu.");
      }
      onSelected(target);
    } catch (cause) {
      if (!disposed && generation === selectionGeneration) {
        error = describeSelectionError(cause, hadSelection);
      }
    } finally {
      selecting = false;
    }
  }

  function refreshPreview() {
    if (portalTarget) void loadDetails(portalTarget);
  }

  $effect(() => {
    const target = portalTarget;
    if (!target) {
      detailKey = null;
      detailGeneration++;
      info = null;
      infoError = null;
      preview = null;
      previewError = null;
      return;
    }
    if (detailKey === target.id) return;
    detailKey = target.id;
    void loadDetails(target);
  });

  let consumedSelectionRequest = 0;

  $effect(() => {
    if (selectionRequest <= consumedSelectionRequest) return;
    consumedSelectionRequest = selectionRequest;
    onSelectionRequestConsumed?.();
    void choose();
  });

  onDestroy(() => {
    disposed = true;
    selectionGeneration++;
    detailGeneration++;
  });
</script>

<section class="flex flex-col gap-2.5" aria-label="Źródło przechwytywania ekranu">
  {#if error}
    <div
      role="alert"
      class="border-warning/40 border-l-2 text-warning flex flex-col gap-2 rounded-md border px-3 py-2 text-xs"
    >
      <p>{error}</p>
      <Button
        variant="outline"
        size="xs"
        class="border-warning/40 text-warning hover:bg-warning/10 w-fit"
        onclick={choose}
      >
        Spróbuj ponownie
      </Button>
    </div>
  {/if}

  {#if selecting}
    <div
      role="status"
      aria-live="polite"
      class="border-border bg-surface flex items-center gap-3 rounded-xl border p-4"
    >
      <span
        class="border-accent block size-4 shrink-0 animate-spin rounded-full border-2 border-t-transparent"
        aria-hidden="true"
      ></span>
      <div class="flex min-w-0 flex-col gap-0.5">
        <span class="text-foreground text-sm font-medium">Wybieranie źródła…</span>
        <span class="text-foreground-muted text-xs">
          Wskaż okno lub ekran w systemowym oknie udostępniania.
        </span>
      </div>
    </div>
  {:else if portalTarget}
    <div class="border-border bg-surface overflow-hidden rounded-xl border">
      <div
        class="bg-muted/30 flex aspect-video max-h-48 w-full items-center justify-center overflow-hidden"
      >
        {#if preview}
          <img src={preview} alt={portalTarget.name} class="h-full w-full object-contain" />
        {:else}
          <div class="text-foreground-muted flex flex-col items-center gap-1 text-ui-meta">
            <Monitor class="size-5" aria-hidden="true" />
            <span>{previewError ? "Brak podglądu źródła" : "Wczytywanie podglądu…"}</span>
          </div>
        {/if}
      </div>
      <div class="flex flex-wrap items-center gap-2 px-3 py-2.5">
        <Cast class="text-accent size-3.5 shrink-0" aria-hidden="true" />
        <div class="flex min-w-0 flex-1 flex-col gap-0.5">
          <span class="text-foreground truncate text-xs font-medium">{portalTarget.name}</span>
          <span class="text-foreground-muted text-ui-meta">
            {#if info}
              {info.width}×{info.height}
            {:else if infoError}
              Nie udało się odczytać rozmiaru źródła
            {:else}
              Źródło portalu pulpitu
            {/if}
          </span>
        </div>
        {#if previewError}
          <Button
            variant="ghost"
            size="xs"
            onclick={refreshPreview}
            data-tooltip={previewError}
            aria-label="Odśwież podgląd źródła"
          >
            <RefreshCw class="size-3" />
          </Button>
        {/if}
        <Button variant="outline" size="xs" onclick={choose} disabled={selecting}>
          Zmień źródło
        </Button>
      </div>
    </div>
    <p class="text-foreground-muted text-ui-meta">
      Podgląd i regiony ROI odnoszą się do wybranego źródła. Zmiana źródła wymaga ponownego
      wskazania go w systemowym oknie.
    </p>
  {:else}
    <Button
      variant="outline"
      onclick={choose}
      disabled={selecting}
      class="w-full justify-between"
      data-tooltip="Otwórz systemowe okno wyboru okna lub ekranu"
    >
      <span class="flex items-center gap-2">
        <Cast class="size-3.5" />
        Wybierz źródło ekranu
      </span>
      <span class="text-foreground-subtle font-mono text-ui-meta">Portal</span>
    </Button>
    <p class="text-foreground-muted text-ui-meta">
      Otworzy się systemowe okno udostępniania ekranu. Wybierz okno gry albo cały ekran — ten wybór
      jest wymagany do odczytu napisów. Karty przechwytywania nie są dostępne na tej platformie.
    </p>
  {/if}
</section>
