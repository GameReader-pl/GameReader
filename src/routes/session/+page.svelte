<script lang="ts">
  import { onDestroy, onMount, tick } from "svelte";
  import { afterNavigate, goto, replaceState } from "$app/navigation";
  import { resolve } from "$app/paths";
  import { page } from "$app/state";
  import ArrowDownUp from "@lucide/svelte/icons/arrow-down-up";
  import ArrowRight from "@lucide/svelte/icons/arrow-right";
  import Play from "@lucide/svelte/icons/play";
  import PackageOpen from "@lucide/svelte/icons/package-open";
  import LibraryIcon from "@lucide/svelte/icons/library";
  import History from "@lucide/svelte/icons/history";
  import RefreshCw from "@lucide/svelte/icons/refresh-cw";
  import Cpu from "@lucide/svelte/icons/cpu";
  import Search from "@lucide/svelte/icons/search";
  import SettingsIcon from "@lucide/svelte/icons/settings";
  import Trash2 from "@lucide/svelte/icons/trash-2";
  import Upload from "@lucide/svelte/icons/upload";
  import * as Select from "#lib/components/ui/select/index.ts";
  import * as Menu from "#lib/components/ui/menu/index.ts";
  import Ellipsis from "@lucide/svelte/icons/ellipsis";
  import { Button } from "#lib/components/ui/button/index.ts";
  import { ROUTES } from "#lib/routes.ts";
  import { log } from "#lib/logger.ts";
  import {
    commands,
    events,
    type CatalogItemView,
    type CaptureTarget,
    type SubtitleSource,
    type VoicePack,
    type WindowInfo,
  } from "#lib/bindings.ts";
  import { sessionStore } from "#lib/stores/session.svelte.ts";
  import { settingsStore } from "#lib/stores/settings.svelte.ts";
  import { formatBytes, myLibraryStore } from "#lib/stores/library.svelte.ts";
  import ConfirmRemoveDialog from "#lib/components/library/confirm-remove-dialog.svelte";
  import ExpandableText from "#lib/components/library/expandable-text.svelte";
  import ImportDialog from "#lib/components/library/import-dialog.svelte";
  import RequirementsNotice from "#lib/components/library/requirements-notice.svelte";
  import PackFacts from "#lib/components/library/pack-facts.svelte";
  import { platformStore } from "#lib/stores/platform.svelte.ts";
  import { overlayStatusStore } from "#lib/stores/overlay-status.svelte.ts";
  import { cn } from "#lib/utils.ts";
  import { updatableVersions } from "#lib/utils/catalog-feed.ts";
  import { resolveCoverSrc } from "#lib/utils/cover-src.ts";
  import { ambientStyle, coverColor, type Rgb } from "#lib/utils/cover-color.ts";
  import { translateOverlayReason } from "#lib/utils/shortcut-status.ts";
  import CaptureTargetPicker from "#lib/components/session-wizard/capture-target-picker.svelte";
  import PortalSourcePicker from "#lib/components/session-wizard/portal-source-picker.svelte";
  import {
    isPortalTarget,
    releasePortalTarget,
    type PortalTarget,
  } from "#lib/components/session-wizard/portal-capture.ts";
  import SessionMonitor from "#lib/components/session-wizard/session-monitor.svelte";
  import OverlayRuntimeNotice from "#lib/components/session-wizard/overlay-runtime-notice.svelte";
  import PlatformCapabilityNotice from "#lib/components/platform-capability-notice.svelte";

  let packs = $state<VoicePack[]>([]);
  let packSort = $state<string | undefined>("alphabetical");
  const packCollator = new Intl.Collator("pl", { numeric: true, sensitivity: "base" });
  const sortedPacks = $derived(
    packSort === "recent" ? packs : packs.toSorted((a, b) => packCollator.compare(a.name, b.name)),
  );
  let loading = $state(true);
  let error = $state<string | null>(null);
  let showLastSession = $state(false);
  let moreButton = $state<HTMLButtonElement | null>(null);
  // voice_pack_id -> the newer version available, for installed packs with an
  // update pending. Best-effort: a failed fetch just means no badges show.
  let updates = $state<Map<string, string>>(new Map());

  let source = $state<SubtitleSource>("Ocr");
  let selectedTarget = $state<CaptureTarget | null>(null);
  let selectedId = $state<string | undefined>(undefined);
  let selectedLanguage = $state<string | undefined>(undefined);
  let pickerOpen = $state(false);
  // A one-shot request for the portal picker. The session monitor's overlay
  // recovery increments it after stopping the session; PortalSourcePicker
  // consumes it and opens the system source dialog on the next setup mount.
  let selectionRequest = $state(0);
  let starting = $state(false);
  let nativeStarting = false;
  // Async session setup outlives the page: the start command keeps running
  // when the user navigates away. Cleanup decisions after that point must use
  // the state captured at teardown, not mount-time component state.
  let disposed = false;
  let unlistenLibraryChanged: (() => void) | null = null;

  let availableLanguages = $state<string[]>([]);

  // pack id -> resolved cover `src` (a data: URL for library files). Covers
  // are decoration: a failed read just leaves the neutral placeholder.
  let covers = $state<Record<string, string>>({});

  // voice_pack_id -> the installed pack's library row. The session screen is
  // where installed packs are managed (update, settings, removal), and the
  // library store's mutations take these rows.
  let installedItems = $state<Record<string, CatalogItemView>>({});
  let confirmRemoveOpen = $state(false);
  let importOpen = $state(false);

  async function loadCovers(list: VoicePack[]) {
    const next: Record<string, string> = {};
    await Promise.all(
      list.map(async (pack) => {
        try {
          const src = await resolveCoverSrc(pack.cover_path);
          if (src) next[pack.id] = src;
        } catch {
          // Missing or unreadable cover: keep the placeholder.
        }
      }),
    );
    if (!disposed) covers = next;
  }

  const status = $derived(sessionStore.status);
  const isActive = $derived(sessionStore.active);

  async function closeLastSession() {
    showLastSession = false;
    await tick();
    moreButton?.focus();
  }

  afterNavigate(({ to }) => {
    if (
      !isActive &&
      to?.url.pathname === ROUTES.session &&
      to.url.searchParams.get("import") === "1"
    ) {
      importOpen = true;
      const url = new URL(to.url);
      url.searchParams.delete("import");
      replaceState(url, page.state);
    }
  });

  const devMode = $derived(settingsStore.state?.developer.developer_mode ?? false);

  // Never "no pack": an id that is unknown (not loaded yet, removed, from an
  // old session) resolves to the first installed pack, so the stage always
  // shows a real pack whenever the list has one.
  const selectedPack = $derived(packs.find((p) => p.id === selectedId) ?? sortedPacks[0]);
  const activeId = $derived(selectedPack?.id);

  // A launcher always has an installed pack on stage. The id can come from
  // navigation state or from the last session (which may name a pack that was
  // removed or reinstalled since), so anything not in the installed list falls
  // back to the first pack instead of leaving an orphaned selection.
  $effect(() => {
    if (loading || sortedPacks.length === 0) return;
    if (selectedId != null && packs.some((p) => p.id === selectedId)) return;
    selectedId = sortedPacks[0].id;
  });
  const selectedPackUpdate = $derived(selectedPack ? updates.get(selectedPack.id) : undefined);
  // A self-containing pack advertises its sources: OCR if it embeds a preset,
  // HOOK if it embeds a plugin.
  const hasOcr = $derived(selectedPack?.preset != null);
  const hasHook = $derived(selectedPack?.plugin != null);

  const hooksAvailable = $derived(platformStore.hooks);
  const usesPortal = $derived(platformStore.portal);
  const overlayUnavailable = $derived(platformStore.loaded && !platformStore.overlay);
  const overlayUnavailableReason = $derived(
    translateOverlayReason(platformStore.overlayReason) ??
      "Backend nie przekazał dokładnej przyczyny niedostępności nakładki.",
  );
  // A HOOK-only pack has no fallback subtitle source on a platform without
  // hook injection. Both the source choice and Start must stay blocked.
  const hookOnlyBlocked = $derived(hasHook && !hasOcr && platformStore.loaded && !hooksAvailable);

  // Auto-select the pack's only source; if it supports both, keep the current
  // choice (the user can toggle below). Capabilities decide whether HOOK is a
  // real option; until they load, a persisted/navigation HOOK choice is left
  // untouched so Windows does not silently fall back to OCR.
  $effect(() => {
    if (!selectedPack || !platformStore.loaded) return;
    if (hasOcr && !hasHook) source = "Ocr";
    else if (hasHook && !hasOcr) source = hooksAvailable ? "Hook" : "Ocr";
    else if (!hasOcr && !hasHook) source = "Ocr";
    else if (source === "Hook" && !hooksAvailable) source = "Ocr";
  });

  // A target chosen under different capabilities cannot be reused once the
  // backend report arrives (or is retried after a failure). An idle portal
  // handle is released with it; a starting/active session owns the stream.
  $effect(() => {
    if (!platformStore.loaded || !selectedTarget) return;
    if (platformStore.portal !== (selectedTarget.kind === "portal")) {
      const abandoned = selectedTarget;
      selectedTarget = null;
      if (!starting && !isActive && isPortalTarget(abandoned)) {
        void releasePortalTarget(abandoned.id, "platform capability report changed");
      }
    }
  });

  // Native teardown (the stop command, tray or the Home shortcut) owns the
  // exact handle a session consumed and releases it after OCR stops. Drop that
  // setup target when the backend reports the release; a newer selection has a
  // different opaque id and is left alone. The store keeps every released id,
  // not only the latest event, so a release burst cannot hide the handle this
  // page still shows.
  $effect(() => {
    if (!isPortalTarget(selectedTarget)) return;
    if (!sessionStore.releasedPortalTargets.has(selectedTarget.id)) return;
    selectedTarget = null;
  });

  // Load available subtitle languages when the selected pack changes and pick a
  // sensible default (pl → en → first available). If only `text` is present the
  // list is empty and no picker is shown.
  //
  // Reading the list parses the pack's whole subtitles.json, which takes a
  // noticeable moment on large packs. The previous pack's options are cleared
  // at once (they must never show under another pack), a late answer for a
  // pack that is no longer selected is dropped, and answers are cached per
  // pack so returning to one is instant. The cache is plain on purpose: the
  // effect below reads it, and a reactive map would re-run it on every write.
  // eslint-disable-next-line svelte/prefer-svelte-reactivity
  const languageCache = new Map<string, string[]>();
  let languageRevision = 0;

  function applyLanguages(langs: string[]) {
    availableLanguages = langs;
    if (langs.length === 0) {
      selectedLanguage = undefined;
      return;
    }
    if (selectedLanguage && langs.includes(selectedLanguage)) return;
    const preferred = ["pl", "en"];
    selectedLanguage = preferred.find((l) => langs.includes(l)) ?? langs[0];
  }

  $effect(() => {
    const revision = ++languageRevision;
    const packId = selectedPack?.id;
    if (!packId) {
      availableLanguages = [];
      selectedLanguage = undefined;
      return;
    }
    const cached = languageCache.get(packId);
    if (cached) {
      applyLanguages(cached);
      return;
    }
    availableLanguages = [];
    void commands
      .getVoicePackLanguages(packId)
      .then((langs) => {
        languageCache.set(packId, langs);
        if (revision !== languageRevision) return;
        applyLanguages(langs);
      })
      .catch(() => {
        if (revision !== languageRevision) return;
        availableLanguages = [];
        selectedLanguage = undefined;
      });
  });

  // Reloads can overlap (mount, a library-changed event, an update or removal
  // started here). Only the newest one may publish its result.
  let refreshRevision = 0;

  async function refresh(requestedEntryKey?: string) {
    const revision = ++refreshRevision;
    loading = true;
    try {
      const [v, catalog] = await Promise.all([
        commands.listVoicePacks(),
        commands
          .listLibrary({ repository_ids: [], search: null, sort: "Title", sort_dir: "Asc" })
          .catch(() => null),
      ]);
      if (disposed || revision !== refreshRevision) return;
      // An install, update or import can change a pack's subtitle languages.
      languageCache.clear();
      packs = v;
      if (catalog) {
        updates = updatableVersions(catalog);
        const rows: Record<string, CatalogItemView> = {};
        for (const row of catalog) if (row.voice_pack_id) rows[row.voice_pack_id] = row;
        installedItems = rows;
      }
      if (requestedEntryKey) {
        const installed = catalog?.find((row) => myLibraryStore.itemKey(row) === requestedEntryKey);
        if (installed?.voice_pack_id && v.some((pack) => pack.id === installed.voice_pack_id)) {
          selectedId = installed.voice_pack_id;
        } else {
          setError("Nie udało się otworzyć wybranej paczki. Wybierz ją z listy.");
        }
      }
      void loadCovers(v);
    } catch (e) {
      if (!disposed && revision === refreshRevision) setError(String(e));
    } finally {
      if (revision === refreshRevision) loading = false;
    }
  }

  // A native terminal release invalidates the setup target immediately, even
  // before the clearing effect runs. This keeps Start disabled for a closed
  // handle when a release event lands in the same tick as the session status.
  const portalTargetReleased = $derived(
    isPortalTarget(selectedTarget) && sessionStore.releasedPortalTargets.has(selectedTarget.id),
  );

  const canStart = $derived(
    selectedPack != null &&
      platformStore.loaded &&
      !hookOnlyBlocked &&
      (usesPortal ? selectedTarget !== null && !portalTargetReleased : true),
  );

  const startHint = $derived.by(() => {
    if (!platformStore.loaded) return "Sprawdzanie możliwości platformy…";
    if (hookOnlyBlocked) {
      return "Ten voicepack wymaga HOOK, który nie jest dostępny na tej platformie";
    }
    if (portalTargetReleased) {
      return "Źródło zostało zwolnione po zakończeniu sesji — wybierz je ponownie";
    }
    if (canStart) {
      return usesPortal
        ? "Rozpocznij sesję OCR z wybranym źródłem ekranu"
        : "Wybierz okno gry i rozpocznij sesję";
    }
    if (selectedPack != null) {
      return usesPortal
        ? "Wybierz źródło ekranu, aby rozpocząć"
        : "Wybierz okno gry, aby rozpocząć";
    }
    return usesPortal
      ? "Wybierz voicepack i źródło ekranu, aby rozpocząć"
      : "Wybierz voicepack i okno, aby rozpocząć";
  });

  function setError(msg: string | null) {
    error = msg;
  }

  function openPicker() {
    pickerOpen = true;
  }

  /**
   * Recovery for `select_monitor_source`.
   *
   * A portal capture source cannot be swapped underneath a running session, so
   * the user's explicit recovery action stops it and then asks the setup picker
   * to open for a monitor selection. The overlay failure alone never stops the
   * session; OCR/audio keep running until this action is chosen.
   */
  async function recoverOverlaySource(): Promise<void> {
    if (starting) throw new Error("Poczekaj na zakończenie uruchamiania sesji.");
    if (isActive) await commands.stopSession();
    selectionRequest += 1;
  }

  function languageLabel(code: string | undefined): string {
    if (!code) return "Domyślny";
    const labels: Record<string, string> = {
      pl: "Polski",
      en: "English",
      de: "Deutsch",
      fr: "Français",
      es: "Español",
      it: "Italiano",
      ru: "Русский",
      ja: "日本語",
      ko: "한국어",
      zh: "中文",
    };
    return labels[code] ?? code.toUpperCase();
  }

  function onTargetConfirmed(target: CaptureTarget, _windowInfo: WindowInfo | null, label: string) {
    selectedTarget = target;
    void start(label);
  }

  /**
   * The Start button. On direct-capture platforms the game window is chosen
   * as part of starting: Start opens the picker (seeded with the previous
   * choice) and confirming a target starts the session. Portal platforms pick
   * their source beforehand through the system dialog.
   */
  function requestStart() {
    if (starting || !canStart) return;
    if (usesPortal) {
      void start();
      return;
    }
    openPicker();
  }

  async function start(targetLabel?: string) {
    if (starting || !canStart || !activeId || !selectedTarget) return;
    if (source === "Hook" && !hooksAvailable) {
      setError("HOOK nie jest dostępny na tej platformie. Wybierz źródło OCR albo inny voicepack.");
      return;
    }
    let portalTarget: PortalTarget | null = null;
    starting = true;
    setError(null);
    try {
      // The native command reads this global setting from the database. Wait
      // for a debounced write queued on Settings (or here) to land first, so
      // an immediate Start cannot use the previous value. A failed save keeps
      // the last persisted value in the UI and blocks the start instead of
      // silently ignoring the user's choice.
      const saved = await settingsStore.flushSystem();
      if (disposed || !canStart || !selectedPack || !selectedTarget) return;
      if (!saved) {
        setError("Nie udało się zapisać ustawień przed startem. Spróbuj ponownie.");
        return;
      }
      portalTarget = isPortalTarget(selectedTarget) ? selectedTarget : null;
      nativeStarting = true;
      await sessionStore.start(
        selectedPack,
        source,
        selectedTarget,
        selectedLanguage ?? null,
        targetLabel,
      );
      // Accepted start: the native lifecycle now owns the exact portal handle
      // through stop or rollback. Relinquish the setup copy immediately so a
      // later restart requires a fresh selection even if a status or release
      // event is delayed or lost. Match the ID so a stale completion cannot
      // clear a target the user has already replaced.
      if (
        !disposed &&
        portalTarget &&
        isPortalTarget(selectedTarget) &&
        selectedTarget.id === portalTarget.id
      ) {
        selectedTarget = null;
      }
    } catch (e) {
      if (!disposed) setError(String(e));
      // A consumed source is released natively on every failed start; the
      // backend also emits `portalCaptureReleased` so the page can clear it.
      // This fallback only covers a start rejected before consumption (for
      // example another session already running) when setup was left while the
      // command was in flight. Skip it when the terminal event already arrived;
      // closing by ID cannot touch a newer pick either way.
      if (disposed && portalTarget && !sessionStore.wasPortalTargetReleased(portalTarget.id)) {
        void releasePortalTarget(portalTarget.id, "session start failed after setup was left");
      }
    } finally {
      nativeStarting = false;
      starting = false;
    }
  }

  onMount(() => {
    const navState = page.state as {
      voicePackId?: string;
      voicePackEntryKey?: string;
      source?: SubtitleSource;
    } | null;
    if (navState?.voicePackId) selectedId = navState.voicePackId;
    if (navState?.source) source = navState.source;

    void platformStore.load();
    // Updates started here report download progress through the library
    // store (the status bar reads it). Starting is idempotent.
    void myLibraryStore.startProgressListener();
    // The main window is destroyed during a session. Hydrating the retained
    // snapshot here is what surfaces an overlay failure that happened while no
    // webview existed; the listener keeps later transitions live.
    void overlayStatusStore.hydrate();
    void refresh(navState?.voicePackEntryKey);
    // Installs, updates and imports can finish while this page is mounted
    // even though they were started elsewhere (a Library download that
    // outlived its page). The backend announces every change to the installed
    // set, so the pack list follows it instead of only loading on mount.
    void events.libraryChanged
      .listen(() => void refresh())
      .then((unlisten) => {
        if (disposed) unlisten();
        else unlistenLibraryChanged = unlisten;
      })
      .catch((e: unknown) => {
        log.warn("session", "library-changed subscription failed", { error: String(e) });
      });
    if (!settingsStore.loaded && !settingsStore.loading) void settingsStore.load();
    void sessionStore.hydrate().then(() => {
      if (!navState?.voicePackId && !navState?.voicePackEntryKey && sessionStore.voicePackId) {
        selectedId = sessionStore.voicePackId;
      }
      if (!navState?.source && !sessionStore.ended && sessionStore.source)
        source = sessionStore.source;
    });
  });

  // Navigation away from idle setup abandons the selected portal source; the
  // backend keeps the authorized stream and its PipeWire consumer alive until
  // it is explicitly closed. A pending start or active session is owned by the
  // native lifecycle (including startup rollback and tray/Home stop), so those
  // teardowns leave the stream alone.
  onDestroy(() => {
    disposed = true;
    unlistenLibraryChanged?.();
    overlayStatusStore.dispose();
    if (nativeStarting || isActive) return;
    if (isPortalTarget(selectedTarget)) {
      void releasePortalTarget(selectedTarget.id, "session setup was left");
    }
  });

  const selectedCover = $derived(activeId ? covers[activeId] : undefined);

  // The stage takes the selected cover's colour as a soft fade at the top,
  // like the Library detail panel. Covers here are local data: URLs, so their
  // pixels are readable.
  let ambient = $state<Rgb | null>(null);
  $effect(() => {
    const src = selectedCover;
    let current = true;
    void coverColor(src ?? "").then((rgb) => {
      if (current) ambient = rgb;
    });
    return () => {
      current = false;
    };
  });

  // Long libraries get a filter above the list; short ones do not need it.
  const PACK_FILTER_THRESHOLD = 8;
  let packFilter = $state("");
  const visiblePacks = $derived.by(() => {
    const query = packFilter.trim().toLowerCase();
    return query
      ? sortedPacks.filter((pack) => pack.name.toLowerCase().includes(query))
      : sortedPacks;
  });
  const selectedItem = $derived(activeId ? installedItems[activeId] : undefined);
  const packFacts = $derived(
    selectedPack
      ? [
          { label: "Wersja", value: `v${selectedPack.version}`, mono: true },
          {
            label: "Rozmiar",
            value: formatBytes(selectedItem?.file_size_bytes ?? selectedPack.zip_size_bytes),
            mono: true,
          },
          { label: "Autor", value: selectedPack.author || "—" },
          {
            label: "Źródło",
            value:
              selectedItem?.repository_name ?? (selectedItem?.source === "Local" ? "Lokalne" : "—"),
          },
          { label: "Napisy", value: sourceLabel(selectedPack) },
          { label: "Język", value: selectedItem?.locale || "—", mono: true },
        ]
      : [],
  );
  const managing = $derived(
    !!selectedItem && !!myLibraryStore.busy[myLibraryStore.itemKey(selectedItem)],
  );

  async function updateSelected() {
    if (!selectedItem || managing) return;
    await myLibraryStore.update(selectedItem);
    await refresh();
  }

  async function removeSelected() {
    if (!selectedItem) return;
    await myLibraryStore.uninstall(selectedItem);
    confirmRemoveOpen = false;
    selectedId = undefined;
    await refresh();
  }

  function sourceLabel(pack: VoicePack): string {
    if (pack.preset && pack.plugin) return "OCR · HOOK";
    if (pack.plugin) return "HOOK";
    return "OCR";
  }
</script>

{#if isActive}
  <SessionMonitor {status} {devMode} onSelectMonitorSource={recoverOverlaySource} />
{:else if showLastSession && sessionStore.ended && sessionStore.sessionId}
  <SessionMonitor {status} onBack={closeLastSession} />
{:else}
  <div class="flex min-h-0 flex-1">
    <!-- Installed packs: the launcher's game list. -->
    <aside class="flex w-(--player-sidebar-width) shrink-0 flex-col border-r border-border bg-card">
      <div class="flex items-center justify-between gap-2 pr-2 pl-4 pt-2 pb-2">
        <h2 class="mr-auto text-foreground-subtle text-xs font-semibold">
          Zainstalowane{#if !loading}&nbsp;·&nbsp;{packs.length}{/if}
        </h2>
        <Select.Root type="single" bind:value={packSort}>
          <Select.Trigger
            size="icon-sm"
            class="text-foreground-muted border-transparent bg-transparent hover:border-transparent hover:text-foreground"
            aria-label="Sortowanie zainstalowanych paczek"
            disabled={packs.length < 2}
            data-tooltip={packSort === "recent" ? "Ostatnio zainstalowane" : "Alfabetycznie A–Z"}
          >
            <ArrowDownUp class="size-3.5" aria-hidden="true" />
          </Select.Trigger>
          <Select.Content class="min-w-52">
            <Select.Item value="alphabetical" label="Alfabetycznie A–Z" />
            <Select.Item value="recent" label="Ostatnio zainstalowane" />
          </Select.Content>
        </Select.Root>
        <!-- Less frequent actions live behind one button instead of the sidebar foot. -->
        <Menu.Root>
          <Menu.Trigger
            bind:ref={moreButton}
            size="sm"
            class="text-foreground-muted hover:text-foreground w-auto border-transparent bg-transparent px-1.5 hover:border-transparent [&>svg:last-child]:hidden"
            aria-label="Więcej"
            data-tooltip="Więcej"
          >
            <Ellipsis class="size-4" aria-hidden="true" />
          </Menu.Trigger>
          <Menu.Content class="min-w-56">
            {#if sessionStore.ended && sessionStore.sessionId}
              <Menu.Item
                value="last-session"
                label="Ostatnia sesja"
                onclick={() => {
                  showLastSession = true;
                  void sessionStore.reloadLog();
                }}
              >
                <History class="size-4 shrink-0" aria-hidden="true" />
                Ostatnia sesja
              </Menu.Item>
            {/if}
            <Menu.Item
              value="import"
              label="Importuj paczkę ZIP"
              onclick={() => (importOpen = true)}
            >
              <Upload class="size-4 shrink-0" aria-hidden="true" />
              Importuj paczkę ZIP
            </Menu.Item>
            <Menu.Item
              value="browse"
              label="Przeglądaj paczki głosowe"
              onclick={() => void goto(ROUTES.libraryAvailable)}
            >
              <LibraryIcon class="size-4 shrink-0" aria-hidden="true" />
              Przeglądaj paczki głosowe
            </Menu.Item>
          </Menu.Content>
        </Menu.Root>
      </div>

      {#if loading}
        <p class="text-foreground-muted px-4 py-2 text-xs">Ładowanie…</p>
      {:else if packs.length > 0}
        {#if packs.length > PACK_FILTER_THRESHOLD}
          <div class="relative mx-2 mb-2">
            <Search
              class="text-foreground-subtle pointer-events-none absolute top-1/2 left-2.5 size-3.5 -translate-y-1/2"
              aria-hidden="true"
            />
            <input
              type="search"
              bind:value={packFilter}
              placeholder="Szukaj voicepacka…"
              aria-label="Szukaj zainstalowanego voicepacka"
              class="border-border bg-background text-foreground placeholder:text-foreground-subtle focus-visible:border-border-strong text-ui-label h-8 w-full rounded border pr-2 pl-8 outline-none"
            />
          </div>
        {/if}
        <div
          role="listbox"
          aria-label="Zainstalowane voicepacki"
          class="scrollbar-thin flex min-h-0 flex-1 flex-col gap-px overflow-y-auto px-2 pb-2"
        >
          {#each visiblePacks as pack (pack.id)}
            {@const active = pack.id === activeId}
            {@const cover = covers[pack.id]}
            {@const updateVersion = updates.get(pack.id)}
            <button
              type="button"
              role="option"
              aria-selected={active}
              aria-label={pack.name}
              aria-describedby={updateVersion ? `pack-update-${pack.id}` : undefined}
              data-tooltip={updateVersion
                ? `${pack.name} · aktualizacja do v${updateVersion}`
                : pack.name}
              onclick={() => (selectedId = pack.id)}
              class={cn(
                "flex min-w-0 shrink-0 items-center gap-2.5 rounded px-2 py-1.5 text-left transition-colors duration-150",
                active
                  ? "bg-surface text-foreground"
                  : "text-foreground-muted hover:bg-surface/60 hover:text-foreground",
              )}
            >
              <span
                class="bg-surface-hover aspect-460/215 w-13 shrink-0 rounded-sm bg-cover bg-center"
                style={cover ? `background-image: url(${cover})` : undefined}
                aria-hidden="true"
              ></span>
              <span class="flex min-w-0 flex-1 flex-col">
                <span class="text-ui-label truncate leading-snug">{pack.name}</span>
                <span
                  class="text-foreground-subtle text-ui-meta flex items-center gap-1 leading-snug"
                >
                  {sourceLabel(pack)}
                  {#if updateVersion}
                    <RefreshCw class="text-accent-ink size-3 shrink-0" aria-hidden="true" />
                    <span id={`pack-update-${pack.id}`} class="sr-only">
                      Dostępna aktualizacja do v{updateVersion}
                    </span>
                  {/if}
                </span>
              </span>
            </button>
          {/each}
          {#if visiblePacks.length === 0}
            <p class="text-foreground-subtle px-2 py-3 text-xs">
              Żaden voicepack nie pasuje do „{packFilter.trim()}”.
            </p>
          {/if}
        </div>
      {:else}
        <div class="flex-1"></div>
      {/if}
    </aside>

    <!-- The selected pack on stage: cover, Start, then its session options. -->
    <section
      class="scrollbar-thin @container bg-background relative flex min-w-0 flex-1 flex-col overflow-y-auto overscroll-none"
      style={ambientStyle(ambient)}
    >
      {#if error}
        <div
          class="border-destructive/40 border-l-2 text-destructive mx-8 mt-6 rounded border px-4 py-3 text-sm"
          role="alert"
        >
          {error}
        </div>
      {/if}

      {#snippet startBar()}
        <button
          type="button"
          onclick={requestStart}
          disabled={!canStart || starting || managing}
          data-tooltip={startHint}
          class={cn(
            "inline-flex min-h-11 min-w-[min(100%,12rem)] max-w-full items-center justify-center gap-2.5 rounded px-6 py-2 text-[0.9375rem] font-semibold transition-colors duration-150",
            canStart && !managing
              ? "bg-primary-action text-primary-foreground hover:bg-primary-action-hover"
              : "bg-surface text-foreground-subtle cursor-not-allowed",
          )}
        >
          {#if starting}
            <span
              class="border-current block size-4 animate-spin rounded-full border-2 border-t-transparent"
            ></span>
            <span>Uruchamianie…</span>
          {:else}
            <Play class="size-4 fill-current" />
            <span>Uruchom sesję</span>
          {/if}
        </button>

        {#if selectedPackUpdate && selectedItem}
          <Button
            variant="outline"
            size="lg"
            class="h-11 px-4"
            disabled={managing || starting}
            onclick={updateSelected}
            data-tooltip={`Pobierz i zainstaluj v${selectedPackUpdate}`}
          >
            <RefreshCw
              class={managing ? "size-4 motion-safe:animate-spin" : "size-4"}
              aria-hidden="true"
            />
            {managing ? "Aktualizacja…" : "Aktualizuj"}
          </Button>
        {/if}

        <!-- Subtitle source sits with Start: it decides what Start launches. -->
        {#if selectedPack && hasOcr && hasHook && hooksAvailable}
          <div class="flex items-center gap-2.5">
            <span class="text-foreground-subtle text-xs">Napisy</span>
            <div
              class="bg-surface border-border-strong flex h-9 gap-0.5 rounded border p-0.5"
              role="group"
              aria-label="Źródło napisów"
            >
              <button
                type="button"
                aria-pressed={source === "Ocr"}
                class={cn(
                  "rounded-sm px-3.5 text-sm font-semibold transition-colors focus-visible:outline-offset-0",
                  source === "Ocr"
                    ? "bg-accent-active text-white"
                    : "text-foreground-muted hover:bg-surface-hover hover:text-foreground",
                )}
                onclick={() => (source = "Ocr")}
                data-tooltip="OCR: odczyt napisów z ekranu"
              >
                OCR
              </button>
              <button
                type="button"
                aria-pressed={source === "Hook"}
                class={cn(
                  "rounded-sm px-3.5 text-sm font-semibold transition-colors focus-visible:outline-offset-0",
                  source === "Hook"
                    ? "bg-accent-active text-white"
                    : "text-foreground-muted hover:bg-surface-hover hover:text-foreground",
                )}
                onclick={() => (source = "Hook")}
                data-tooltip="HOOK: wstrzyknięcie do gry (wymaga pluginu)"
              >
                HOOK
              </button>
            </div>
          </div>
        {/if}

        {#if !canStart && !starting}
          <p class="text-foreground-muted basis-full text-xs">{startHint}</p>
        {/if}
        {#if selectedPack && hasOcr && hasHook && !hooksAvailable && platformStore.loaded}
          <p class="text-foreground-muted basis-full text-xs">
            HOOK nie jest dostępny na tej platformie. Ten voicepack uruchomi się z OCR.
          </p>
        {/if}
      {/snippet}

      {#if !loading}
        {#if packs.length === 0}
          <header
            class="flex h-60 shrink-0 flex-col items-start justify-end gap-3 border-b border-border bg-card px-8 pb-6"
          >
            <PackageOpen class="text-foreground-subtle size-7" aria-hidden="true" />
            <div class="flex flex-col gap-1">
              <h1 class="text-foreground text-2xl font-bold tracking-tight">
                Nie masz jeszcze żadnego voicepacka
              </h1>
              <p class="text-foreground-muted max-w-md text-sm">
                Voicepack zawiera nagrania kwestii z gry. Pobierz go z biblioteki, a pojawi się na
                liście po lewej.
              </p>
            </div>
            <a
              href={ROUTES.libraryAvailable}
              data-tooltip="Przejdź do biblioteki, aby pobrać voicepacki"
              class="text-accent-ink inline-flex items-center gap-1.5 text-sm font-semibold underline-offset-4 hover:underline"
            >
              <span>Brak voicepacków — pobierz VoicePack</span>
              <ArrowRight class="size-4" aria-hidden="true" />
            </a>
          </header>
        {:else}
          <!-- The cover scales with the stage up to its native 460px, so nothing
               jumps while the window is resized. Beside it: the title, then Start
               (40rem), then the description too (62rem). -->
          <header
            class="border-border grid grid-cols-[min(40cqi,460px)_minmax(0,1fr)] gap-x-6 gap-y-4 border-b px-[clamp(1.5rem,3.5cqi,2rem)] py-6 @min-[40rem]:grid-rows-[auto_1fr] @min-[62rem]:grid-rows-[auto_auto_1fr]"
          >
            <div
              class={cn(
                "bg-surface flex aspect-[460/215] items-center justify-center self-start overflow-hidden rounded",
                "@min-[40rem]:row-span-2",
                selectedItem?.description && "@min-[62rem]:row-span-3",
              )}
            >
              {#if selectedCover}
                <img
                  src={selectedCover}
                  alt=""
                  draggable="false"
                  class="h-full w-full object-cover"
                />
              {:else}
                <PackageOpen class="text-foreground-subtle size-8" aria-hidden="true" />
              {/if}
            </div>
            <div class="flex flex-wrap items-start gap-x-4 gap-y-2 @min-[40rem]:flex-nowrap">
              <div class="flex min-w-0 flex-[1_1_10rem] flex-col gap-1">
                <h1
                  class="text-foreground text-2xl leading-tight font-bold tracking-tight text-balance wrap-anywhere"
                >
                  {selectedPack?.name ?? "Wybierz VoicePack"}
                </h1>
                {#if selectedPack}
                  <p class="text-foreground-subtle text-sm wrap-anywhere">
                    {selectedPack.author} · v{selectedPack.version}
                  </p>
                {/if}
              </div>
              {#if selectedPack}
                <div class="flex shrink-0 items-center gap-1.5">
                  <Button
                    variant="outline"
                    size="icon-lg"
                    class="size-10"
                    onclick={() => goto(ROUTES.libraryPackSettings(selectedPack.id))}
                    aria-label="Ustawienia voicepacka"
                    data-tooltip="Dostosuj tempo, OCR i regiony ROI dla tego voicepacka"
                  >
                    <SettingsIcon class="size-4" />
                  </Button>
                  {#if selectedItem}
                    <Button
                      variant="outline"
                      size="icon-lg"
                      class="hover:bg-destructive/15 hover:text-destructive hover:border-destructive/40 size-10"
                      disabled={managing}
                      onclick={() => (confirmRemoveOpen = true)}
                      aria-label="Usuń voicepack"
                      data-tooltip="Usuń zainstalowany voicepack"
                    >
                      <Trash2 class="size-4" />
                    </Button>
                  {/if}
                </div>
              {/if}
            </div>
            <div
              class="col-span-2 flex flex-wrap items-center gap-3 self-end @min-[40rem]:col-span-1 @min-[62rem]:order-last"
            >
              {@render startBar()}
            </div>
            {#if selectedItem?.description}
              {#key activeId}
                <ExpandableText
                  text={selectedItem.description}
                  class="col-span-2 @min-[62rem]:col-span-1"
                />
              {/key}
            {/if}
          </header>
        {/if}

        {#if packs.length === 0}
          <div class="flex flex-wrap items-center gap-x-8 gap-y-3 border-b border-border px-8 py-5">
            {@render startBar()}
          </div>
        {/if}

        <div class="flex flex-col gap-6 px-[clamp(1.5rem,3.5cqi,2rem)] py-6">
          {#if selectedItem?.requirements && selectedItem.requirements.length > 0}
            <RequirementsNotice requirements={selectedItem.requirements} />
          {/if}

          {#if hookOnlyBlocked}
            <div
              role="alert"
              class="border-warning/40 text-warning flex flex-col gap-2 rounded border border-l-2 p-3 text-sm"
            >
              <p class="flex items-center gap-2 font-semibold">
                <Cpu class="size-4 shrink-0" aria-hidden="true" />
                Ten voicepack działa tylko przez HOOK
              </p>
              <p class="text-warning/85 leading-relaxed">
                HOOK nie jest dostępny na tej platformie (Linux obsługuje wyłącznie OCR). Voicepack
                nie zawiera presetu OCR, więc nie można uruchomić tej sesji.
              </p>
              <p class="text-warning/85">Wybierz inny voicepack z listy po lewej.</p>
            </div>
          {/if}

          {#if !platformStore.loaded}
            <PlatformCapabilityNotice />
          {/if}

          <div class="flex flex-col gap-8">
            {#if availableLanguages.length > 0 || (platformStore.loaded && usesPortal)}
              <section class="flex min-w-0 flex-col gap-4" aria-label="Opcje sesji">
                <h2 class="text-foreground text-sm font-semibold">Opcje sesji</h2>
                {#if availableLanguages.length > 0}
                  <div class="border-border flex flex-col border-t">
                    <div
                      class="flex min-h-12 items-center justify-between gap-4 border-b border-border py-2"
                    >
                      <span class="text-foreground-muted text-sm">Język napisów</span>
                      <Select.Root type="single" bind:value={selectedLanguage}>
                        <Select.Trigger
                          class="w-44"
                          data-tooltip="Wybierz język napisów z voicepacka"
                        >
                          <span class="truncate">
                            {languageLabel(selectedLanguage)}
                          </span>
                        </Select.Trigger>
                        <Select.Content>
                          {#each availableLanguages as lang (lang)}
                            <Select.Item value={lang} label={languageLabel(lang)}>
                              {languageLabel(lang)}
                            </Select.Item>
                          {/each}
                        </Select.Content>
                      </Select.Root>
                    </div>
                  </div>
                {/if}
                {#if platformStore.loaded && usesPortal}
                  <PortalSourcePicker
                    selected={selectedTarget}
                    {selectionRequest}
                    onSelectionRequestConsumed={() => (selectionRequest = 0)}
                    onSelected={(target) => {
                      selectedTarget = target;
                    }}
                    onCleared={() => {
                      selectedTarget = null;
                    }}
                  />
                {/if}
              </section>
            {/if}

            {#if selectedPack}
              <section class="flex min-w-0 flex-col gap-4" aria-label="O voicepacku">
                <h2 class="text-foreground text-sm font-semibold">O voicepacku</h2>
                <PackFacts facts={packFacts} />
              </section>
            {/if}
          </div>

          {#if overlayUnavailable}
            <div
              role="status"
              class="border-warning/40 text-warning flex flex-col gap-1.5 rounded border border-l-2 px-4 py-3 text-xs"
              aria-live="polite"
            >
              <p class="font-semibold">Nakładka zewnętrzna nie będzie dostępna w tej sesji</p>
              <p class="text-warning/85 leading-relaxed">{overlayUnavailableReason}</p>
              <p class="text-warning/85 leading-relaxed">
                Sesja OCR i lektor działają normalnie.
                <a href={resolve(ROUTES.settingsOverlay)} class="underline underline-offset-2">
                  Sprawdź ustawienia nakładki
                </a>.
              </p>
            </div>
          {/if}

          {#if !starting}
            <OverlayRuntimeNotice onSelectMonitorSource={recoverOverlaySource} />
          {/if}
        </div>
      {/if}
    </section>
  </div>

  {#if selectedItem && confirmRemoveOpen}
    <ConfirmRemoveDialog
      bind:open={confirmRemoveOpen}
      name={selectedItem.name}
      busy={managing}
      onConfirm={removeSelected}
      onClose={() => (confirmRemoveOpen = false)}
    />
  {/if}

  <ImportDialog bind:open={importOpen} onClose={() => (importOpen = false)} />

  <CaptureTargetPicker
    bind:open={pickerOpen}
    mode={source}
    selected={selectedTarget}
    onConfirm={onTargetConfirmed}
    devicesSupported={platformStore.captureDevices}
  />
{/if}
