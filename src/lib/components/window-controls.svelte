<script lang="ts">
  import { onMount, onDestroy } from "svelte";

  let isMaximized = $state(false);
  let unlisten: (() => void) | undefined;

  async function isTauri(): Promise<boolean> {
    return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
  }

  onMount(async () => {
    if (!(await isTauri())) return;
    try {
      const { getCurrentWindow } = await import("@tauri-apps/api/window");
      const win = getCurrentWindow();
      isMaximized = await win.isMaximized();
      unlisten = await win.onResized(async () => {
        isMaximized = await win.isMaximized();
      });
    } catch {
      // dev-mode browser: window controls are inert
    }
  });

  onDestroy(() => {
    unlisten?.();
  });

  async function minimize() {
    if (!(await isTauri())) return;
    try {
      const { getCurrentWindow } = await import("@tauri-apps/api/window");
      await getCurrentWindow().minimize();
    } catch {
      // no-op in dev browser
    }
  }

  async function toggleMaximize() {
    if (!(await isTauri())) return;
    try {
      const { getCurrentWindow } = await import("@tauri-apps/api/window");
      await getCurrentWindow().toggleMaximize();
    } catch {
      // no-op in dev browser
    }
  }

  async function close() {
    if (!(await isTauri())) return;
    try {
      const { getCurrentWindow } = await import("@tauri-apps/api/window");
      await getCurrentWindow().close();
    } catch {
      // no-op in dev browser
    }
  }
</script>

<!--
  Caption buttons drawn like Windows 11's own: 46 px wide, the full title-bar
  height, flush to the window edge, 10 px hairline glyphs, a faint hover and
  the system red behind Close.
-->
<div class="flex h-full self-stretch">
  <button
    type="button"
    class="text-foreground hover:bg-foreground/[0.08] active:bg-foreground/[0.05] flex h-full w-[46px] cursor-default items-center justify-center transition-colors duration-100"
    onclick={minimize}
    aria-label="Minimalizuj"
  >
    <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true">
      <path d="M0 5.5h10" stroke="currentColor" stroke-width="1" />
    </svg>
  </button>
  <button
    type="button"
    class="text-foreground hover:bg-foreground/[0.08] active:bg-foreground/[0.05] flex h-full w-[46px] cursor-default items-center justify-center transition-colors duration-100"
    onclick={toggleMaximize}
    aria-label={isMaximized ? "Przywróć" : "Maksymalizuj"}
  >
    <svg width="10" height="10" viewBox="0 0 10 10" fill="none" aria-hidden="true">
      {#if isMaximized}
        <rect x="0.5" y="2.5" width="7" height="7" rx="1" stroke="currentColor" />
        <path
          d="M2.5 2.5v-1a1 1 0 0 1 1-1h5a1 1 0 0 1 1 1v5a1 1 0 0 1-1 1h-1"
          stroke="currentColor"
        />
      {:else}
        <rect x="0.5" y="0.5" width="9" height="9" rx="1" stroke="currentColor" />
      {/if}
    </svg>
  </button>
  <button
    type="button"
    class="text-foreground flex h-full w-[46px] cursor-default items-center justify-center transition-colors duration-100 hover:bg-[#c42b1c] hover:text-white active:bg-[#c42b1c]/90"
    onclick={close}
    aria-label="Zamknij"
  >
    <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true">
      <path d="M0.5 0.5l9 9M9.5 0.5l-9 9" stroke="currentColor" stroke-width="1" />
    </svg>
  </button>
</div>
