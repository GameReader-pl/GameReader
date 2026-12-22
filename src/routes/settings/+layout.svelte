<script lang="ts">
  import { onNavigate } from "$app/navigation";
  import { page } from "$app/state";
  import Monitor from "@lucide/svelte/icons/monitor";
  import Volume2 from "@lucide/svelte/icons/volume-2";
  import Keyboard from "@lucide/svelte/icons/keyboard";
  import Layers from "@lucide/svelte/icons/layers";
  import Wrench from "@lucide/svelte/icons/wrench";
  import HardDrive from "@lucide/svelte/icons/hard-drive";
  import FolderGit2 from "@lucide/svelte/icons/folder-git-2";
  import SectionSideNav from "#lib/components/shell/section-side-nav.svelte";
  import { settingsStore } from "#lib/stores/settings.svelte.ts";
  import { platformStore } from "#lib/stores/platform.svelte.ts";
  import { ROUTES } from "#lib/routes.ts";

  let { children } = $props();

  const pathname = $derived(page.url?.pathname ?? "");

  $effect(() => {
    void platformStore.load();
  });

  const baseItems = [
    {
      href: ROUTES.settingsSystem,
      label: "System",
      icon: Monitor,
      hint: "Aktualizacje, zasobnik",
    },
    {
      href: ROUTES.settingsSound,
      label: "Dźwięk",
      icon: Volume2,
      hint: "Głośność, tempo, wyciszenie",
    },
    {
      href: ROUTES.settingsOverlay,
      label: "Nakładka",
      icon: Layers,
      hint: "Widoczność, zawartość",
    },
    {
      href: ROUTES.settingsShortcuts,
      label: "Skróty",
      icon: Keyboard,
      hint: "Akceleratory globalne",
    },
    {
      href: ROUTES.settingsLibrary,
      label: "Biblioteka",
      icon: HardDrive,
      hint: "Lokalizacja danych voicepacków",
    },
    {
      href: ROUTES.repositories,
      label: "Repozytoria",
      icon: FolderGit2,
      hint: "Źródła katalogów voicepacków",
    },
    {
      href: ROUTES.settingsDeveloper,
      label: "Programista",
      icon: Wrench,
      hint: "Tryb deweloperski",
    },
  ];

  // The overlay page stays reachable by deep link, where it explains the
  // platform limitation; the section nav only lists runtime features.
  const items = $derived(
    platformStore.loaded && !platformStore.overlay
      ? baseItems.filter((item) => item.href !== ROUTES.settingsOverlay)
      : baseItems,
  );

  // No returned promise: SvelteKit would hold the navigation until it settles.
  onNavigate(() => {
    void settingsStore.flushAll();
  });

  $effect(() => {
    const onPageHide = () => void settingsStore.flushAll();
    window.addEventListener("pagehide", onPageHide);
    return () => window.removeEventListener("pagehide", onPageHide);
  });
</script>

<div class="flex min-h-0 flex-1">
  <SectionSideNav title="Ustawienia" {items} currentPath={pathname} />
  <div class="scrollbar-thin min-w-0 flex-1 overflow-y-auto">
    <div class="max-w-3xl">
      {@render children?.()}
    </div>
  </div>
</div>
