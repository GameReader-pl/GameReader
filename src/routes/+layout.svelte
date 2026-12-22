<script lang="ts">
  // Must stay the first import: it seeds the stored theme before mode-watcher's
  // module evaluates (see the module for why `defaultMode` alone is not enough).
  import "#lib/theme/default-mode.ts";
  import "../app.css";
  import { onMount, tick } from "svelte";
  import { getCurrentWindow } from "@tauri-apps/api/window";
  import { ModeWatcher } from "mode-watcher";
  import TitleBar from "#lib/components/title-bar.svelte";
  import StatusBar from "#lib/components/status-bar.svelte";
  import CommandPalette from "#lib/components/launcher/command-palette.svelte";
  import { ToastHost } from "#lib/components/ui/toast/index.ts";
  import CursorTooltip from "#lib/components/cursor-tooltip.svelte";
  import OnboardingWizard from "#lib/components/onboarding-wizard.svelte";
  import ScrollHint from "#lib/components/scroll-hint.svelte";
  import { page } from "$app/state";
  import { afterNavigate, goto } from "$app/navigation";
  import { commands, events } from "#lib/bindings.ts";
  import { settingsStore } from "#lib/stores/settings.svelte.ts";
  import { platformStore } from "#lib/stores/platform.svelte.ts";
  import { appUpdateStore } from "#lib/stores/app-update.svelte.ts";
  import { toasts } from "#lib/stores/toast.svelte.ts";
  import { log } from "#lib/logger.ts";

  let { children } = $props();

  let mainEl = $state<HTMLElement | null>(null);

  const pathKey = $derived(page.url?.pathname ?? "");

  const uiScale = $derived(settingsStore.state?.system.ui_scale_percent ?? 100);

  onMount(() => {
    if (!("__TAURI_INTERNALS__" in window)) return;
    void platformStore.load();
    void appUpdateStore.hydrate();
    // Hidden webviews may suspend animation frames. Wait for Svelte's DOM
    // update instead, then reveal the mounted route without a fixed delay.
    void tick()
      .then(async () => {
        const appWindow = getCurrentWindow();
        await appWindow.show();
        await appWindow.setFocus();
      })
      .catch((error: unknown) => {
        log.error("startup", "Could not reveal the application window", { error: String(error) });
      });
  });

  // Completed route reports. Tauri exposes navigation request acceptance, not
  // SPA completion (history.pushState produces no page-load callback), so the
  // native controller needs the actual completed route to clear its pending
  // target. Reports stay ordered: a newer user route cannot overtake the
  // requested navigation's acknowledgement.
  let pendingNavigationRequest: number | null = null;
  let routeReports = Promise.resolve();
  const reportRoute = (route: string, requestId: number | null) => {
    routeReports = routeReports
      .then(() => commands.mainWindowRouteReached(route, requestId))
      .catch((error: unknown) => {
        log.error("startup", "Could not report the completed route", {
          error: String(error),
        });
      });
  };

  afterNavigate((navigation) => {
    if (!navigation.to) return;
    // The initial page load can complete after a tray request was accepted; it
    // is an older observation, so it is never tagged as that request's ack.
    const requestId = navigation.type === "enter" ? null : pendingNavigationRequest;
    if (requestId !== null) pendingNavigationRequest = null;
    reportRoute(`${navigation.to.url.pathname}${navigation.to.url.search}`, requestId);
  });

  // Tray-driven navigation. Only fires when the window already existed — a
  // window the tray had to recreate opens directly on the requested route.
  $effect(() => {
    if (typeof window === "undefined" || !("__TAURI_INTERNALS__" in window)) return;
    const unlisten = events.navigateRequested.listen((event) => {
      pendingNavigationRequest = event.payload.request_id;
      void goto(event.payload.route).catch((error: unknown) => {
        log.error("startup", "Could not apply the requested route", {
          error: String(error),
        });
        // A failed request still completes as "the page stayed here"; report
        // that actual route instead of leaving the native target pending.
        if (pendingNavigationRequest === event.payload.request_id) {
          pendingNavigationRequest = null;
          reportRoute(
            `${window.location.pathname}${window.location.search}`,
            event.payload.request_id,
          );
        }
      });
    });
    return () => void unlisten.then((stop) => stop());
  });

  $effect(() => {
    if (typeof document === "undefined") return;
    const blockContextMenu = (e: MouseEvent) => {
      e.preventDefault();
    };
    document.addEventListener("contextmenu", blockContextMenu);
    return () => document.removeEventListener("contextmenu", blockContextMenu);
  });

  $effect(() => {
    if (typeof document === "undefined") return;
    const onVisibility = () => {
      document.documentElement.dataset.hidden = String(document.hidden);
    };
    onVisibility();
    document.addEventListener("visibilitychange", onVisibility);
    return () => document.removeEventListener("visibilitychange", onVisibility);
  });

  $effect(() => {
    if (typeof document === "undefined") return;
    document.documentElement.style.setProperty("--ui-scale", String(uiScale / 100));
  });

  // Play a UI click sound (`resources/sfx/clik.opus`) on interactive controls.
  // Only when Tauri is present; debounced so rapid clicks don't stack threads,
  // and scoped to real click targets (button, link, select, checkable/range
  // input, [role=button]) so a click on plain UI background stays silent.
  $effect(() => {
    if (typeof document === "undefined" || !("__TAURI_INTERNALS__" in window)) return;
    const isInteractive = (el: Element | null): boolean => {
      if (!el) return false;
      if (el.closest("button, a, select, [role=button], summary, [data-click-sound]")) return true;
      if (el instanceof HTMLInputElement) {
        return ["checkbox", "radio", "range"].includes(el.type);
      }
      return false;
    };
    let timer: ReturnType<typeof setTimeout> | undefined;
    const onClick = (e: Event) => {
      if (!isInteractive(e.target as Element | null)) return;
      if (timer) return;
      timer = setTimeout(() => {
        timer = undefined;
      }, 60);
      void commands.playSfx("clik");
    };
    document.addEventListener("pointerdown", onClick, true);
    return () => {
      document.removeEventListener("pointerdown", onClick, true);
      if (timer) clearTimeout(timer);
    };
  });

  // Play an error sound (`resources/sfx/error.opus`) when a destructive or
  // warning toast is pushed. Only when Tauri is present.
  $effect(() => {
    if (typeof window === "undefined" || !("__TAURI_INTERNALS__" in window)) return;
    const unsub = toasts.subscribe((list) => {
      const last = list[list.length - 1];
      if (last && (last.variant === "destructive" || last.variant === "warning")) {
        void commands.playSfx("error");
      }
    });
    return unsub;
  });
</script>

<svelte:head>
  <title>GameReader 2.0</title>
</svelte:head>

<ModeWatcher defaultMode="dark" />

<div class="flex h-svh flex-col overflow-hidden">
  <TitleBar />
  <main
    bind:this={mainEl}
    class="scrollbar-thin flex flex-1 flex-col overflow-auto overscroll-none"
    data-route={pathKey}
  >
    {@render children?.()}
    <ScrollHint root={mainEl} />
  </main>
  <StatusBar />
</div>

<CommandPalette />
<ToastHost />
<CursorTooltip />
<OnboardingWizard />
