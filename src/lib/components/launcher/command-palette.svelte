<script lang="ts">
  import { onMount } from "svelte";
  import { get } from "svelte/store";
  import { goto } from "$app/navigation";
  import { SvelteMap } from "svelte/reactivity";
  import { commandPaletteOpen, modalOpenCount } from "#lib/stores/ui-overlay.svelte.ts";
  import { portal } from "#lib/actions/portal.ts";
  import { lockBodyScroll } from "#lib/actions/portal.ts";
  import { trapFocus } from "#lib/actions/trap-focus.ts";
  import { recent } from "#lib/stores/recent.svelte.ts";
  import { sessionStore } from "#lib/stores/session.svelte.ts";
  import { ROUTES } from "#lib/routes.ts";
  import KbdHint from "./kbd-hint.svelte";
  import Library from "@lucide/svelte/icons/library";
  import FolderGit2 from "@lucide/svelte/icons/folder-git-2";
  import Settings from "@lucide/svelte/icons/settings";
  import Play from "@lucide/svelte/icons/play";
  import Download from "@lucide/svelte/icons/download";
  import Upload from "@lucide/svelte/icons/upload";
  import Plus from "@lucide/svelte/icons/plus";
  import RefreshCw from "@lucide/svelte/icons/refresh-cw";
  import PackageOpen from "@lucide/svelte/icons/package-open";
  import CircleDot from "@lucide/svelte/icons/circle-dot";
  import Search from "@lucide/svelte/icons/search";
  import ArrowRight from "@lucide/svelte/icons/arrow-right";
  import { cn } from "#lib/utils.ts";

  type Item = {
    id: string;
    label: string;
    hint?: string;
    icon: typeof Library;
    section: "Nawigacja" | "Voicepacki" | "Akcje" | "Sesja";
    keywords: string[];
    run: () => void;
    __idx?: number;
  };

  let open = $state(false);
  let query = $state("");
  let cursor = $state(0);
  let inputEl: HTMLInputElement | undefined = $state();
  let listEl: HTMLDivElement | undefined = $state();

  const baseItems: Item[] = [
    {
      id: "nav.library",
      label: "Biblioteka",
      hint: "Przeglądaj paczki głosowe",
      icon: Library,
      section: "Nawigacja",
      keywords: ["library", "voice", "voicepack", "browse"],
      run: () => goto(ROUTES.library),
    },
    {
      id: "nav.repositories",
      label: "Repozytoria",
      hint: "Zarządzaj źródłami HTTPS",
      icon: FolderGit2,
      section: "Nawigacja",
      keywords: ["repo", "repositories", "źródła", "url"],
      run: () => goto(ROUTES.repositories),
    },
    {
      id: "nav.session",
      label: "Nowa sesja",
      hint: "Konfigurator OCR/HOOK",
      icon: Play,
      section: "Nawigacja",
      keywords: ["session", "sesja", "start", "ocr", "hook"],
      run: () => goto(ROUTES.session),
    },
    {
      id: "nav.settings",
      label: "Ustawienia",
      hint: "System, dźwięk, OCR, skróty",
      icon: Settings,
      section: "Nawigacja",
      keywords: ["settings", "config", "prefs", "preferences"],
      run: () => goto(ROUTES.settingsSystem),
    },
    {
      id: "action.add_repo",
      label: "Dodaj repozytorium",
      hint: "Otwórz formularz dodawania źródła",
      icon: Plus,
      section: "Akcje",
      keywords: ["add", "repo", "dodaj"],
      run: () => goto(ROUTES.repositoriesAdd),
    },
    {
      id: "action.refresh_repos",
      label: "Odśwież wszystkie repozytoria",
      hint: "Wymuś ponowne pobranie katalogów",
      icon: RefreshCw,
      section: "Akcje",
      keywords: ["refresh", "sync", "fetch", "odśwież"],
      run: () => goto(ROUTES.repositories),
    },
    {
      id: "action.import_pack",
      label: "Importuj paczkę ZIP",
      hint: "Wybierz plik ZIP z dysku",
      icon: Upload,
      section: "Akcje",
      keywords: ["import", "zip", "voicepack", "dodaj"],
      run: () => goto(ROUTES.sessionImport),
    },
    {
      id: "action.download_offline",
      label: "Pobierz voicepack offline",
      hint: "Otwórz listę zainstalowanych voicepacków do pobrania",
      icon: Download,
      section: "Akcje",
      keywords: ["download", "pobierz", "offline", "kopia", "lokalna"],
      run: () => goto(ROUTES.libraryFilterInstalled),
    },
    {
      id: "action.open_settings",
      label: "Przejdź do Ustawień systemowych",
      icon: Settings,
      section: "Akcje",
      keywords: ["system", "settings"],
      run: () => goto(ROUTES.settingsSystem),
    },
  ];

  let cachedRecent: Item[] = $state([]);
  let cachedSession: Item[] = $state([]);

  $effect(() => {
    if (!open) {
      cachedRecent = [];
      cachedSession = [];
      return;
    }
    cachedRecent = $recent.slice(0, 6).map((r) => ({
      id: `recent.${r.kind}.${r.id}`,
      label: r.name,
      hint: r.gameId ? `${r.kind} · ${r.gameId}` : r.kind,
      icon: PackageOpen,
      section: "Voicepacki" as const,
      keywords: [r.name.toLowerCase(), r.kind, r.id],
      run: () => {
        if (r.kind === "voice-pack") {
          goto(ROUTES.session);
        } else {
          goto(ROUTES.library);
        }
      },
    }));

    if (sessionStore.active) {
      cachedSession = [
        {
          id: "session.status",
          label: "Sesja aktywna",
          hint: `Status: ${sessionStore.status}`,
          icon: CircleDot,
          section: "Sesja" as const,
          keywords: ["session", "active", "sesja", "aktywna"],
          run: () => goto(ROUTES.session),
        },
      ];
    } else {
      cachedSession = [];
    }
  });

  function buildList(): Item[] {
    if (!open) return [];
    const q = query.trim().toLowerCase();
    const source: Item[] = q ? [] : [...cachedRecent, ...cachedSession, ...baseItems];
    if (!q) return source;

    const out: Item[] = [];
    for (const src of [cachedRecent, cachedSession, baseItems]) {
      for (const i of src) {
        if (
          i.label.toLowerCase().includes(q) ||
          i.hint?.toLowerCase().includes(q) ||
          i.keywords.some((k) => k.includes(q))
        ) {
          out.push(i);
        }
      }
    }
    return out;
  }

  const filtered = $derived.by(buildList);

  const grouped = $derived.by(() => {
    if (!open) return new SvelteMap<string, Item[]>();
    const out = new SvelteMap<string, Item[]>();
    let idx = 0;
    for (const i of filtered) {
      let arr = out.get(i.section);
      if (!arr) {
        arr = [];
        out.set(i.section, arr);
      }
      arr.push({ ...i, __idx: idx++ });
    }
    return out;
  });

  $effect(() => {
    open = $commandPaletteOpen;
    if (open) {
      cursor = 0;
      query = "";
      queueMicrotask(() => inputEl?.focus());
      lockBodyScroll(true);
    } else {
      lockBodyScroll(false);
    }
  });

  function setOpen(v: boolean) {
    // A modal that owns the interaction layer (mandatory onboarding, a sheet or
    // a dialog) must not be bypassed by the palette shortcut.
    if (v && get(modalOpenCount) > 0) return;
    open = v;
    commandPaletteOpen.set(v);
  }

  // If another modal opens while the palette is already visible, the modal
  // takes ownership and the palette closes instead of lingering behind it.
  $effect(() => {
    if ($modalOpenCount > 0 && open) setOpen(false);
  });

  function move(delta: number) {
    if (filtered.length === 0) return;
    cursor = (cursor + delta + filtered.length) % filtered.length;
    queueMicrotask(() => {
      const el = listEl?.querySelector<HTMLElement>(`[data-cursor="${cursor}"]`);
      el?.scrollIntoView({ block: "nearest" });
    });
  }

  function commit() {
    const item = filtered[cursor];
    if (!item) return;
    setOpen(false);
    item.run();
  }

  function onKey(e: KeyboardEvent) {
    if (!open) return;
    if (e.key === "ArrowDown") {
      e.preventDefault();
      move(1);
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      move(-1);
    } else if (e.key === "Enter") {
      e.preventDefault();
      commit();
    }
  }

  onMount(() => {
    function onGlobalKey(e: KeyboardEvent) {
      const mod = e.ctrlKey || e.metaKey;
      if (mod && e.key.toLowerCase() === "k") {
        e.preventDefault();
        setOpen(!open);
      } else if (e.key === "Escape" && open) {
        e.preventDefault();
        setOpen(false);
      }
    }
    document.addEventListener("keydown", onGlobalKey);
    return () => document.removeEventListener("keydown", onGlobalKey);
  });
</script>

<svelte:window onkeydown={onKey} />

{#if open}
  <div
    use:portal
    class="fixed inset-0 z-120 flex items-start justify-center px-4 pt-[10vh]"
    aria-hidden="false"
  >
    <div
      class="absolute inset-0"
      style="background-color: oklch(0 0 0 / 0.72);"
      onclick={() => setOpen(false)}
      role="presentation"
    ></div>

    <div
      use:trapFocus={{ active: true, initialFocus: "container" }}
      role="dialog"
      aria-modal="true"
      aria-label="Paleta poleceń"
      tabindex={-1}
      class="grain-overlay bg-popover text-popover-foreground border-border-strong relative z-10 flex w-full max-w-xl flex-col overflow-hidden rounded-xl border shadow-elevated animate-in fade-in-0 slide-in-from-top-2 zoom-in-95 duration-200"
    >
      <div class="border-border-strong flex items-center gap-2 border-b px-3 py-2.5">
        <Search class="text-foreground-subtle size-4" aria-hidden="true" />
        <input
          bind:this={inputEl}
          value={query ?? ""}
          oninput={(e) => (query = e.currentTarget.value)}
          placeholder="Wyszukaj polecenie, voicepack, ustawienie…"
          class="text-foreground placeholder:text-foreground-subtle w-full bg-transparent text-sm outline-none"
          aria-label="Pole wyszukiwania"
        />
        <KbdHint keys={["Esc"]} />
      </div>

      <div bind:this={listEl} class="scrollbar-thin max-h-80 overflow-y-auto py-1" role="listbox">
        {#if filtered.length === 0}
          <div class="text-foreground-subtle px-4 py-8 text-center text-sm">
            Brak wyników dla "{query}"
          </div>
        {:else}
          {#each grouped.entries() as [section, items] (section)}
            <div class="text-foreground-subtle text-caption px-3 pt-2 pb-1 font-sans">
              {section}
            </div>
            {#each items as item (item.id)}
              {@const idx = item.__idx ?? 0}
              <button
                type="button"
                role="option"
                aria-selected={idx === cursor}
                data-cursor={idx}
                onclick={() => {
                  setOpen(false);
                  item.run();
                }}
                onmouseenter={() => (cursor = idx)}
                class={cn(
                  "flex w-full items-center gap-3 px-3 py-2 text-left text-sm transition-colors",
                  idx === cursor
                    ? "bg-surface text-foreground"
                    : "text-foreground hover:bg-surface",
                )}
              >
                <span
                  class={cn(
                    "flex h-7 w-7 shrink-0 items-center justify-center rounded-md border",
                    idx === cursor
                      ? "border-accent bg-accent text-white"
                      : "border-border bg-surface text-foreground-muted",
                  )}
                >
                  <item.icon class="size-3.5" />
                </span>
                <span class="flex flex-1 flex-col">
                  <span class="font-medium">{item.label}</span>
                  {#if item.hint}
                    <span class="text-foreground-subtle text-xs">{item.hint}</span>
                  {/if}
                </span>
                <ArrowRight
                  class={cn("size-3.5", idx === cursor ? "text-accent" : "text-foreground-subtle")}
                />
              </button>
            {/each}
          {/each}
        {/if}
      </div>

      <div
        class="border-border-strong text-foreground-subtle flex items-center justify-between border-t px-3 py-2 text-xs"
      >
        <div class="flex items-center gap-3">
          <KbdHint keys={["↑", "↓"]} /> nawigacja
          <KbdHint keys={["↵"]} /> wybierz
        </div>
        <div>{filtered.length} wyników</div>
      </div>
    </div>
  </div>
{/if}
