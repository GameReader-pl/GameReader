<script lang="ts">
  import { goto } from "$app/navigation";
  import type { DownloadProgress } from "#lib/stores/install-actions.svelte.ts";
  import ArrowRight from "@lucide/svelte/icons/arrow-right";
  import Download from "@lucide/svelte/icons/download";
  import FileText from "@lucide/svelte/icons/file-text";
  import Cpu from "@lucide/svelte/icons/cpu";
  import Globe from "@lucide/svelte/icons/globe";
  import { ROUTES } from "#lib/routes.ts";
  import type { LibraryFeedStore } from "#lib/stores/library.svelte.ts";
  import { commands } from "#lib/bindings.ts";
  import { resolveCoverSrc } from "#lib/utils/cover-src.ts";
  import { ambientStyle, coverColor, type Rgb } from "#lib/utils/cover-color.ts";
  import { Button } from "#lib/components/ui/button/index.ts";
  import DownloadProgressBar from "#lib/components/library/download-progress-bar.svelte";

  interface Props {
    item: import("#lib/bindings.ts").CatalogItemView;
    store: LibraryFeedStore;
  }

  let { item, store }: Props = $props();

  const key = $derived(store.itemKey(item));

  const busy_install = $derived(!!(item && store.busy[key]));
  const voicePackProgress: DownloadProgress | undefined = $derived(
    item ? store.progressFor(item) : undefined,
  );

  const isDownloading = $derived(
    !!voicePackProgress &&
      voicePackProgress.downloaded != null &&
      voicePackProgress.downloaded < (voicePackProgress.total ?? Infinity),
  );
  const isDownloaded = $derived(
    !!voicePackProgress &&
      voicePackProgress.downloaded != null &&
      voicePackProgress.total != null &&
      voicePackProgress.downloaded >= voicePackProgress.total,
  );
  const showProgress = $derived(isDownloading || (isDownloaded && !item?.installed));

  const sizeLabel = $derived.by(() => {
    const b = item?.file_size_bytes;
    if (b == null) return null;
    if (b >= 1024 * 1024 * 1024) return `${(b / (1024 * 1024 * 1024)).toFixed(1)} GB`;
    if (b >= 1024 * 1024) return `${(b / (1024 * 1024)).toFixed(1)} MB`;
    return `${Math.round(b / 1024)} KB`;
  });

  let heroImage = $state<string | null>(null);
  $effect(() => {
    const coverUrl = item?.cover_url;
    resolveCoverSrc(coverUrl).then((src) => {
      if (item?.cover_url === coverUrl) heroImage = src;
    });
  });

  // The panel takes the cover's colour as a soft fade at the top. Repository
  // covers are cross-origin without CORS, so their pixels cannot be read; an
  // installed voicepack's cover is read from its local copy instead.
  let ambient = $state<Rgb | null>(null);
  $effect(() => {
    const remote = heroImage;
    const installedId = item?.installed ? item.voice_pack_id : null;
    let current = true;
    void (async () => {
      let src: string | null = null;
      if (installedId) {
        try {
          const packs = await commands.listVoicePacks();
          src = await resolveCoverSrc(packs.find((p) => p.id === installedId)?.cover_path);
        } catch {
          src = null;
        }
      }
      const rgb = await coverColor(src ?? remote ?? "");
      if (current) ambient = rgb;
    })();
    return () => {
      current = false;
    };
  });

  function openInSession() {
    // A card patched after download may not yet have the installed UUID.
    const state = item.voice_pack_id
      ? { voicePackId: item.voice_pack_id }
      : { voicePackEntryKey: key };
    void goto(ROUTES.session, { state });
  }
</script>

<!--
  Store-page layout: cover on the left, facts on the right, actions in one bar
  underneath. Flat surfaces and hairlines; the cover is the only image.
-->
<div class="border-border bg-card overflow-hidden rounded-lg border" style={ambientStyle(ambient)}>
  <div class="grid grid-cols-1 gap-6 p-5 lg:grid-cols-[minmax(0,1.1fr)_1fr] lg:gap-8">
    <div
      class="bg-surface relative aspect-460/215 w-full overflow-hidden rounded-md"
      style={heroImage ? `background: center / cover no-repeat url(${heroImage});` : undefined}
      aria-hidden="true"
    ></div>

    <div class="flex min-w-0 flex-col gap-4">
      <div class="flex flex-col gap-2">
        <h1 class="text-foreground text-2xl leading-tight font-bold tracking-tight break-words">
          {item.name}
        </h1>
        {#if item.tts_engine || item.tts_voice || item.locale}
          <div class="text-foreground-muted flex flex-wrap items-center gap-x-3 gap-y-1 text-xs">
            {#if item.tts_engine}
              <span class="font-mono">{item.tts_engine}</span>
            {/if}
            {#if item.tts_voice}
              <span class="font-mono" title="TTS voice">{item.tts_voice}</span>
            {/if}
            {#if item.locale}
              <span class="inline-flex items-center gap-1 font-mono">
                <Globe class="size-3" />
                {item.locale}
              </span>
            {/if}
          </div>
        {/if}
      </div>

      {#if item.description}
        <p class="text-foreground-muted text-sm leading-relaxed">{item.description}</p>
      {/if}

      <!-- Same facts grid as the session screen (`pack-facts.svelte`); values wrap, never truncate. -->
      <dl class="grid grid-cols-[repeat(auto-fill,minmax(9rem,1fr))] gap-x-8 gap-y-4">
        <div class="flex min-w-0 flex-col gap-1">
          <dt class="text-foreground-subtle text-xs font-medium">Rozmiar</dt>
          <dd class="text-foreground flex gap-1 font-mono text-sm font-medium tabular-nums">
            {#if sizeLabel}
              {@const [value, unit] = sizeLabel.split(" ")}
              <span>{value}</span>
              <span class="text-foreground-muted">{unit}</span>
            {:else}
              <span>—</span>
            {/if}
          </dd>
        </div>
        <div class="flex min-w-0 flex-col gap-1">
          <dt class="text-foreground-subtle text-xs font-medium">Wersja</dt>
          <dd class="text-foreground flex flex-wrap gap-x-2 font-mono text-sm font-medium">
            <span>v{item.installed_version ?? item.version}</span>
          </dd>
        </div>
        <div class="flex min-w-0 flex-col gap-1">
          <dt class="text-foreground-subtle text-xs font-medium">Autor</dt>
          <dd class="text-foreground text-sm font-semibold break-words">{item.author ?? "—"}</dd>
        </div>
        <div class="flex min-w-0 flex-col gap-1">
          <dt class="text-foreground-subtle text-xs font-medium">Źródło</dt>
          <dd class="text-foreground text-sm font-semibold break-words">
            {item.source === "Local" ? "Lokalne" : (item.repository_name ?? "Repozytorium")}
          </dd>
        </div>
        <div class="flex min-w-0 flex-col gap-1">
          <dt class="text-foreground-subtle text-xs font-medium">Możliwości</dt>
          <dd class="text-foreground flex flex-wrap gap-x-3 text-sm font-semibold">
            {#if item.has_preset}
              <span class="inline-flex items-center gap-1"><FileText class="size-3.5" /> OCR</span>
            {/if}
            {#if item.has_plugin}
              <span class="inline-flex items-center gap-1"><Cpu class="size-3.5" /> HOOK</span>
            {/if}
            {#if !item.has_preset && !item.has_plugin}
              <span class="text-foreground-muted">—</span>
            {/if}
          </dd>
        </div>
      </dl>
    </div>
  </div>

  <div class="border-border flex flex-col gap-4 border-t px-5 py-4">
    {#if showProgress}
      <DownloadProgressBar progress={voicePackProgress!} />
    {:else if busy_install}
      <Button size="lg" disabled class="h-11 w-full text-sm font-semibold">
        <span class="border-current size-3 animate-spin rounded-full border-2 border-t-transparent"
        ></span>
        Pobieranie…
      </Button>
    {:else if item.installed}
      <Button size="lg" class="h-11 w-full text-sm font-semibold" onclick={openInSession}>
        Pokaż paczkę w Sesji
        <ArrowRight class="size-4" aria-hidden="true" />
      </Button>
    {:else}
      <Button
        size="lg"
        class="h-11 w-full text-sm font-semibold"
        disabled={busy_install}
        onclick={() => store.install(item)}
        data-tooltip="Pobierz i zainstaluj tę paczkę"
      >
        <Download class="size-4" />
        Pobierz
      </Button>
    {/if}
  </div>
</div>
