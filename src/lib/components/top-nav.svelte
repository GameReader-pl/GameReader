<script lang="ts">
  import { page } from "$app/state";
  import Mic from "@lucide/svelte/icons/mic";
  import Library from "@lucide/svelte/icons/library";
  import Settings from "@lucide/svelte/icons/settings";
  import Code2 from "@lucide/svelte/icons/code-2";
  import Info from "@lucide/svelte/icons/info";
  import ChevronLeft from "@lucide/svelte/icons/chevron-left";
  import ChevronRight from "@lucide/svelte/icons/chevron-right";
  import { settingsStore } from "#lib/stores/settings.svelte.ts";
  import { cn } from "#lib/utils.ts";
  import { ROUTES } from "#lib/routes.ts";

  const pathname = $derived(page.url?.pathname ?? "");

  /** `/library/<id>/settings/*` and `/library/<id>/roi`: an installed voicepack's pages. */
  function isPackRoute(p: string): boolean {
    return /^\/library\/[^/]+\/(settings|roi)(\/|$)/.test(p);
  }

  const devMode = $derived(settingsStore.state?.developer.developer_mode ?? false);

  $effect(() => {
    if (!settingsStore.loaded && !settingsStore.loading) {
      void settingsStore.load();
    }
  });

  type Item = {
    href: string;
    label: string;
    icon: typeof Library;
    match: (p: string) => boolean;
  };

  const items = $derived<Item[]>([
    {
      href: ROUTES.session,
      label: "Sesja",
      icon: Mic,
      // A voicepack's settings and ROI editor are opened from the session screen.
      match: (p) => p === ROUTES.session || isPackRoute(p),
    },
    {
      href: ROUTES.library,
      label: "Biblioteka",
      icon: Library,
      match: (p) => (p === ROUTES.library || p.startsWith(`${ROUTES.library}/`)) && !isPackRoute(p),
    },
    {
      href: ROUTES.settingsSystem,
      label: "Ustawienia",
      icon: Settings,
      match: (p) => p.startsWith(ROUTES.settings),
    },
    ...(devMode
      ? [
          {
            href: ROUTES.developerPackBuilder,
            label: "Programista",
            icon: Code2,
            match: (p) => p.startsWith(`${ROUTES.developer}/`),
          } as Item,
        ]
      : []),
    {
      href: ROUTES.info,
      label: "Informacje",
      icon: Info,
      match: (p) => p === ROUTES.info,
    },
  ]);

  let scrollEl = $state<HTMLUListElement | null>(null);
  let canScrollLeft = $state(false);
  let canScrollRight = $state(false);

  function updateScrollState() {
    const el = scrollEl;
    if (!el) {
      canScrollLeft = false;
      canScrollRight = false;
      return;
    }
    canScrollLeft = el.scrollLeft > 0;
    canScrollRight = el.scrollLeft + el.clientWidth < el.scrollWidth - 1;
  }

  function scrollBy(delta: number) {
    scrollEl?.scrollBy({ left: delta, behavior: "smooth" });
  }

  $effect(() => {
    const el = scrollEl;
    if (!el) return;
    updateScrollState();
    el.addEventListener("scroll", updateScrollState, { passive: true });
    const observer = new ResizeObserver(updateScrollState);
    observer.observe(el);
    return () => {
      el.removeEventListener("scroll", updateScrollState);
      observer.disconnect();
    };
  });
</script>

<nav
  class="relative flex h-full min-w-0 items-stretch overflow-hidden"
  aria-label="Główna nawigacja"
  data-tauri-drag-region="false"
>
  {#if canScrollLeft}
    <button
      type="button"
      class="text-foreground-muted hover:text-foreground absolute left-0 z-10 flex h-full w-6 items-center justify-center bg-[var(--chrome)] transition-colors"
      onclick={() => scrollBy(-120)}
      aria-label="Przewiń w lewo"
    >
      <ChevronLeft class="h-4 w-4" />
    </button>
  {/if}

  {#if canScrollRight}
    <button
      type="button"
      class="text-foreground-muted hover:text-foreground absolute right-0 z-10 flex h-full w-6 items-center justify-center bg-[var(--chrome)] transition-colors"
      onclick={() => scrollBy(120)}
      aria-label="Przewiń w prawo"
    >
      <ChevronRight class="h-4 w-4" />
    </button>
  {/if}

  <ul bind:this={scrollEl} class="flex items-stretch gap-0.5 overflow-x-auto scrollbar-hide">
    {#each items as item (item.href)}
      {@const Icon = item.icon}
      {@const active = item.match(pathname)}
      <li class="shrink-0">
        <a
          href={item.href}
          aria-current={active ? "page" : undefined}
          class={cn(
            "relative inline-flex h-full shrink-0 items-center gap-2 px-3 text-ui-label font-medium transition-colors duration-150 @max-[56rem]:px-2",
            active ? "text-foreground" : "text-foreground-muted hover:text-foreground",
          )}
        >
          <Icon class="size-4 opacity-70 @max-[56rem]:hidden" aria-hidden="true" />
          <span>{item.label}</span>
          {#if active}
            <span
              aria-hidden="true"
              class="pointer-events-none absolute inset-x-3 bottom-0 h-0.5 bg-foreground"
            ></span>
          {/if}
        </a>
      </li>
    {/each}
  </ul>
</nav>
