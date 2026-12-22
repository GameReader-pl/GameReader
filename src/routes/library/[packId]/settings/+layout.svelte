<script lang="ts">
  import { goto } from "$app/navigation";
  import { page } from "$app/state";
  import { onMount } from "svelte";
  import ArrowLeft from "@lucide/svelte/icons/arrow-left";
  import Volume2 from "@lucide/svelte/icons/volume-2";
  import Camera from "@lucide/svelte/icons/camera";
  import Gauge from "@lucide/svelte/icons/gauge";
  import Cpu from "@lucide/svelte/icons/cpu";
  import ScanEye from "@lucide/svelte/icons/scan-eye";
  import ListRestart from "@lucide/svelte/icons/list-restart";
  import CircleDot from "@lucide/svelte/icons/circle-dot";
  import SectionSideNav from "#lib/components/shell/section-side-nav.svelte";
  import { Button } from "#lib/components/ui/button/index.ts";
  import { ROUTES } from "#lib/routes.ts";
  import { packOverridesStore } from "#lib/stores/pack-overrides.svelte.ts";
  import { voicePackDetailsStore } from "#lib/stores/voice-pack-details.svelte.ts";
  import { platformStore } from "#lib/stores/platform.svelte.ts";
  import type { VoicePackId } from "#lib/bindings.ts";

  let { children } = $props();

  const packId = $derived(page.params.packId as VoicePackId);
  const pack = $derived(
    voicePackDetailsStore.item?.voice_pack_id === packId ? voicePackDetailsStore.item : null,
  );
  const pathname = $derived(page.url?.pathname ?? "");

  onMount(() => {
    void platformStore.load();
    void packOverridesStore.load(packId);
    void voicePackDetailsStore.load(`local:${packId}`);
  });

  const navItems = $derived(buildNavItems());
  const activeItem = $derived(navItems.find((item) => pathname.startsWith(item.href)));

  function buildNavItems() {
    const items: { href: string; label: string; description: string; icon: typeof Volume2 }[] = [
      {
        href: ROUTES.libraryPackSettingsSound(packId),
        label: "Dźwięk",
        description: "Tempo mowy lektora dla tego voicepacka.",
        icon: Volume2,
      },
    ];
    if (pack?.has_preset) {
      items.push(
        {
          href: ROUTES.libraryPackSettingsRoi(packId),
          label: "Regiony ROI",
          description: "Obszary ekranu, z których OCR czyta napisy.",
          icon: ScanEye,
        },
        {
          href: ROUTES.libraryPackSettingsOcrQuality(packId),
          label: "Jakość OCR",
          description: "Jak często i jak ostrożnie OCR czyta ekran.",
          icon: Camera,
        },
        {
          href: ROUTES.libraryPackSettingsOcrPerformance(packId),
          label: "Wydajność",
          description: "Oszczędzanie CPU, gdy napisy się nie zmieniają.",
          icon: Gauge,
        },
        {
          href: ROUTES.libraryPackSettingsOcrMatch(packId),
          label: "Dopasowanie",
          description: "Dopasowanie odczytu do kwestii.",
          icon: CircleDot,
        },
      );
    }
    // HOOK is runtime-only on Windows. Its saved overrides stay in the pack;
    // the section merely disappears from platforms that cannot execute it.
    if (pack?.has_plugin && (!platformStore.loaded || platformStore.hooks)) {
      items.push({
        href: ROUTES.libraryPackSettingsHook(packId),
        label: "HOOK",
        description: "Dopasowanie tekstu przechwyconego z gry.",
        icon: Cpu,
      });
    }
    return items;
  }
</script>

<svelte:head>
  <title>Ustawienia voicepacka · GameReader</title>
</svelte:head>

<div class="flex min-h-0 flex-1">
  <SectionSideNav title="Ustawienia paczki" items={navItems} currentPath={pathname}>
    {#snippet action()}
      <button
        type="button"
        class="text-foreground-muted hover:bg-surface hover:text-foreground text-ui-label mr-1 inline-flex shrink-0 items-center gap-1.5 rounded px-2 py-1 transition-colors duration-150"
        onclick={() => goto(ROUTES.session, { state: { voicePackId: packId } })}
        data-tooltip="Wróć do tego voicepacka w Sesji"
      >
        <ArrowLeft class="size-3.5" aria-hidden="true" />
        Paczka
      </button>
    {/snippet}
  </SectionSideNav>
  <div class="scrollbar-thin bg-background min-w-0 flex-1 overflow-y-auto">
    <div class="flex max-w-3xl flex-col gap-6 p-6 lg:p-8">
      <header class="flex flex-col gap-2">
        {#if pack}
          <p class="text-foreground-subtle truncate text-sm">{pack.name}</p>
        {/if}
        <div class="flex items-start justify-between gap-3">
          <h1 class="text-display-xl text-foreground">
            {activeItem?.label ?? "Ustawienia paczki"}
          </h1>
          <Button
            variant="ghost"
            size="sm"
            class="mt-1 shrink-0"
            disabled={!pack}
            onclick={() => void packOverridesStore.reset("all")}
          >
            <ListRestart class="size-3.5" aria-hidden="true" />
            Przywróć domyślne
          </Button>
        </div>
        {#if activeItem}
          <p class="text-foreground-muted max-w-2xl text-body">{activeItem.description}</p>
        {/if}
      </header>
      {@render children?.()}
    </div>
  </div>
</div>
