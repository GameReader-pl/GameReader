<script lang="ts">
  import BrandMark from "$lib/components/shell/brand-mark.svelte";
  import { openUrl } from "@tauri-apps/plugin-opener";
  import Coffee from "@lucide/svelte/icons/coffee";
  import UpdateButton from "$lib/components/app-update/update-button.svelte";
  import TopNav from "$lib/components/top-nav.svelte";
  import WindowControls from "$lib/components/window-controls.svelte";

  let version = $state("");

  const SUPPORT_URL = "https://buycoffee.to/gamereader";

  async function openSupport() {
    try {
      await openUrl(SUPPORT_URL);
    } catch {
      // Opening the browser failed; nothing to recover in the title bar.
    }
  }

  $effect(() => {
    // Imported lazily: the prerender pass compiles this effect away, which
    // leaves a static `@tauri-apps` import looking unused in that bundle.
    import("@tauri-apps/api/app")
      .then(({ getVersion }) => getVersion())
      .then((v) => {
        version = v;
      })
      .catch(() => {
        version = "";
      });
  });
</script>

<!--
  One bar, like a game launcher: wordmark, the main navigation, then the
  window controls. The empty stretch between them stays a drag region.
-->
<header
  class="@container flex shrink-0 items-stretch border-b border-border bg-[var(--chrome)]"
  style="height: var(--titlebar-height)"
  data-tauri-drag-region
>
  <!-- The wordmark is part of the drag area; its children ignore the pointer so the drag starts. -->
  <div
    class="flex shrink-0 items-center gap-2.5 pr-5 pl-4 *:pointer-events-none"
    data-tauri-drag-region
  >
    <BrandMark size={24} class="size-6" />
    <span class="text-sm font-bold tracking-tight text-foreground @max-[46rem]:sr-only">
      GameReader
    </span>
    {#if version}
      <span class="font-mono text-ui-meta text-foreground-subtle @max-[56rem]:hidden"
        >v{version}</span
      >
    {/if}
  </div>

  <TopNav />

  <div class="min-w-10 flex-1" data-tauri-drag-region></div>

  <div class="flex items-center" data-tauri-drag-region="false">
    <UpdateButton />
    <button
      type="button"
      onclick={openSupport}
      class="text-foreground-muted hover:text-foreground hover:bg-surface mr-1 inline-flex h-8 shrink-0 items-center gap-1.5 rounded px-2.5 text-ui-label font-medium whitespace-nowrap transition-colors"
      data-tooltip="Wesprzyj GameReader na buycoffee.to"
      aria-label="Wesprzyj nas"
    >
      <Coffee class="size-4" aria-hidden="true" />
      <!-- Narrow windows keep only the icon so the label never wraps. -->
      <span class="@max-[74rem]:sr-only">Wesprzyj nas</span>
    </button>
    <div class="mx-2 h-4 w-px bg-border-strong"></div>
    <WindowControls />
  </div>
</header>
