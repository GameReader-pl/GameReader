<script lang="ts">
  import { open } from "@tauri-apps/plugin-dialog";
  import CircleAlert from "@lucide/svelte/icons/circle-alert";
  import Copy from "@lucide/svelte/icons/copy";
  import FileUp from "@lucide/svelte/icons/file-up";
  import RefreshCw from "@lucide/svelte/icons/refresh-cw";
  import { Button } from "#lib/components/ui/button/index.ts";
  import { Input } from "#lib/components/ui/input/index.ts";
  import { Label } from "#lib/components/ui/label/index.ts";
  import { Switch } from "#lib/components/ui/switch/index.ts";
  import { commands } from "#lib/bindings.ts";
  import type { PackZipSummary } from "#lib/bindings.ts";
  import {
    buildEntry,
    emptyDistributionForm,
    previewEntryJson,
    validateDistribution,
    type DistributionForm,
  } from "#lib/utils/index-entry.ts";
  import { destructive, success } from "#lib/stores/toast.svelte.ts";

  let zipPath = $state<string | null>(null);
  let summary = $state<PackZipSummary | null>(null);
  let loading = $state(false);
  let loadError = $state<string | null>(null);

  const form = $state<DistributionForm>(emptyDistributionForm());
  let freezeGeneratedAt = $state(false);
  let frozenGeneratedAt = $state<string | null>(null);

  let copied = $state(false);
  let copyError = $state<string | null>(null);

  const BYTES_PER_UNIT = 1024;

  function formatBytes(n: number): string {
    if (!Number.isFinite(n) || n <= 0) return "0 B";
    const units = ["B", "KB", "MB", "GB", "TB"];
    let i = 0;
    let v = n;
    while (v >= BYTES_PER_UNIT && i < units.length - 1) {
      v /= BYTES_PER_UNIT;
      i += 1;
    }
    return `${v.toFixed(v >= 100 || i === 0 ? 0 : v >= 10 ? 1 : 2)} ${units[i]}`;
  }

  function fileName(path: string | null): string {
    if (!path) return "Nie wybrano pliku";
    const parts = path.split(/[\\/]/);
    return parts[parts.length - 1] ?? path;
  }

  const errors = $derived(summary ? validateDistribution(form, true) : []);
  const errorByField = $derived.by(() => {
    const m: Record<string, string> = {};
    for (const e of errors) m[e.field] = e.message;
    return m;
  });

  function generatedAt(): string {
    return freezeGeneratedAt && frozenGeneratedAt ? frozenGeneratedAt : new Date().toISOString();
  }

  function setFreezeGeneratedAt(frozen: boolean) {
    if (frozen && !frozenGeneratedAt) frozenGeneratedAt = new Date().toISOString();
    freezeGeneratedAt = frozen;
  }

  const previewText = $derived.by(() => {
    if (!summary || errors.length > 0) return "";
    const result = buildEntry(
      summary.manifest,
      { has_preset: summary.has_preset, has_plugin: summary.has_plugin },
      form,
      summary.file_size_bytes,
      summary.checksum,
    );
    if (!result.ok) return "";
    return previewEntryJson(result.entry, generatedAt());
  });

  async function pickZip() {
    loadError = null;
    try {
      const selected = (await open({
        multiple: false,
        filters: [{ name: "Voicepack", extensions: ["zip"] }],
      })) as string | null;
      if (!selected) return;
      zipPath = selected;
      await loadSummary();
    } catch (e) {
      loadError = String(e);
    }
  }

  async function loadSummary() {
    if (!zipPath) return;
    loading = true;
    loadError = null;
    summary = null;
    try {
      summary = await commands.summarizePackZipFile(zipPath);
    } catch (e) {
      loadError = String(e);
    } finally {
      loading = false;
    }
  }

  async function copyPreview() {
    copied = false;
    copyError = null;
    try {
      await navigator.clipboard.writeText(previewText);
      copied = true;
      setTimeout(() => (copied = false), 1500);
      success("Skopiowano", "Wpis index.json zapisany w schowku");
    } catch (e) {
      copyError = `Nie udało się skopiować: ${String(e)}`;
      destructive("Nie udało się skopiować", String(e));
    }
  }
</script>

<div class="flex min-h-0 flex-1 flex-col gap-6 overflow-y-auto p-6 pb-10">
  <header class="flex flex-col gap-1">
    <h1 class="text-display-lg tracking-tight">Generator indeksu</h1>
    <p class="text-muted-foreground text-sm">
      Wskaż gotowy voicepack <code>.zip</code>. Manifest, zawartość i suma kontrolna są odczytywane
      bezpośrednio z archiwum, bez otwierania folderu źródłowego w wizardzie.
    </p>
  </header>

  {#if loadError}
    <div
      class="border-destructive/40 border-l-2 text-destructive flex items-start gap-2 rounded-md border px-4 py-3 text-sm"
      role="alert"
    >
      <CircleAlert class="mt-0.5 size-4 shrink-0" />
      <span>{loadError}</span>
    </div>
  {/if}

  <section class="flex flex-col gap-3">
    <div class="flex flex-wrap items-center gap-3">
      <Button variant="outline" onclick={pickZip} disabled={loading}>
        <FileUp />
        Wybierz plik .zip
      </Button>
      <span class="text-muted-foreground truncate text-sm" title={zipPath ?? ""}>
        {fileName(zipPath)}
      </span>
      {#if zipPath}
        <Button
          variant="ghost"
          size="icon"
          onclick={loadSummary}
          disabled={loading}
          title="Odczytaj ponownie"
        >
          <RefreshCw class={loading ? "animate-spin" : ""} />
        </Button>
      {/if}
    </div>
  </section>

  {#if summary}
    <section class="flex flex-col gap-4">
      <h2 class="text-muted-foreground text-xs font-semibold">Manifest voicepacka</h2>
      <div
        class="border-border grid gap-x-6 gap-y-2 rounded-md border px-4 py-3 text-sm sm:grid-cols-2"
      >
        <div><span class="text-muted-foreground">Nazwa:</span> {summary.manifest.name}</div>
        <div><span class="text-muted-foreground">Wersja:</span> {summary.manifest.version}</div>
        <div><span class="text-muted-foreground">Autor:</span> {summary.manifest.author}</div>
        <div>
          <span class="text-muted-foreground">TTS engine:</span>
          {summary.manifest.tts_engine}
        </div>
        <div>
          <span class="text-muted-foreground">Głos TTS:</span>
          {summary.manifest.tts_voice ?? "—"}
        </div>
        <div>
          <span class="text-muted-foreground">Locale:</span>
          {summary.manifest.locale ?? "—"}
        </div>
        <div class="sm:col-span-2">
          <span class="text-muted-foreground">Opis:</span>
          {summary.manifest.description ?? "—"}
        </div>
        <div>
          <span class="text-muted-foreground">Preset OCR:</span>
          {summary.has_preset ? "tak" : "nie"}
        </div>
        <div>
          <span class="text-muted-foreground">Wtyczka HOOK:</span>
          {summary.has_plugin ? "tak" : "nie"}
        </div>
        <div>
          <span class="text-muted-foreground">Okładka w paczce:</span>
          {summary.cover ?? "brak"}
        </div>
        <div>
          <span class="text-muted-foreground">Rozmiar:</span>
          {formatBytes(summary.file_size_bytes)}
        </div>
        <div class="sm:col-span-2 truncate">
          <span class="text-muted-foreground">blake3:</span>
          <code>{summary.checksum}</code>
        </div>
        {#if summary.manifest.requirements.length > 0}
          <div class="sm:col-span-2">
            <span class="text-muted-foreground">Wymagania:</span>
            <ul class="list-disc pl-5">
              {#each summary.manifest.requirements as req (req.name)}
                <li>{req.name}</li>
              {/each}
            </ul>
          </div>
        {/if}
      </div>
    </section>

    <section class="flex flex-col gap-4">
      <h2 class="text-muted-foreground text-xs font-semibold">Dystrybucja</h2>
      <div class="grid gap-4 sm:grid-cols-2">
        <div class="grid gap-1.5 sm:col-span-2">
          <Label for="idx-dl">URL pobierania</Label>
          <Input
            id="idx-dl"
            value={form.download_url}
            oninput={(e) => (form.download_url = e.currentTarget.value)}
            placeholder="https://…"
            aria-invalid={!!errorByField.download_url}
          />
          {#if errorByField.download_url}
            <p class="text-destructive text-xs">{errorByField.download_url}</p>
          {/if}
        </div>
        <div class="grid gap-1.5 sm:col-span-2">
          <Label for="idx-cover">URL okładki</Label>
          <Input
            id="idx-cover"
            value={form.cover_url}
            oninput={(e) => (form.cover_url = e.currentTarget.value)}
            placeholder="https://…/cover.jpg"
            aria-invalid={!!errorByField.cover_url}
          />
          {#if errorByField.cover_url}
            <p class="text-destructive text-xs">{errorByField.cover_url}</p>
          {:else if summary.cover}
            <p class="text-muted-foreground text-xs">
              Voicepack zawiera okładkę pod <code>{summary.cover}</code> — wklej link do jej hostowanej
              kopii.
            </p>
          {/if}
        </div>
        <div class="grid gap-1.5">
          <Label for="idx-minv">Minimalna wersja aplikacji</Label>
          <Input
            id="idx-minv"
            value={form.min_app_version}
            oninput={(e) => (form.min_app_version = e.currentTarget.value)}
            placeholder="0.2.0"
            aria-invalid={!!errorByField.min_app_version}
          />
          {#if errorByField.min_app_version}
            <p class="text-destructive text-xs">{errorByField.min_app_version}</p>
          {/if}
        </div>
        <div class="grid gap-1.5">
          <Label for="idx-pub">Data publikacji</Label>
          <Input
            id="idx-pub"
            value={form.published_at}
            oninput={(e) => (form.published_at = e.currentTarget.value)}
            placeholder="2026-06-28"
          />
          <p class="text-muted-foreground text-xs">wolny tekst, np. data lub RFC3339</p>
        </div>
      </div>

      <div
        class="border-border flex items-center justify-between gap-4 rounded-md border px-4 py-3"
      >
        <div class="flex flex-col gap-0.5">
          <span class="text-sm font-medium">Zamrożona data publikacji</span>
          <span class="text-muted-foreground text-xs">
            Przypnij stałą wartość <code>generated_at</code> przy każdym podglądzie.
          </span>
        </div>
        <Switch checked={freezeGeneratedAt} onCheckedChange={setFreezeGeneratedAt} />
      </div>
    </section>

    <section class="flex flex-col gap-2">
      <h2 class="text-muted-foreground text-xs font-semibold">Podgląd JSON</h2>
      {#if copyError}
        <div
          class="border-destructive/40 border-l-2 text-destructive rounded-md border px-3 py-2 text-xs"
          role="alert"
        >
          {copyError}
        </div>
      {/if}
      <pre
        class="bg-muted/30 overflow-auto rounded-md p-3 font-mono text-xs leading-relaxed">{previewText ||
          "Uzupełnij wymagane pola dystrybucji, aby zobaczyć podgląd."}</pre>
      <div class="flex gap-2">
        <Button onclick={copyPreview} disabled={errors.length > 0}>
          <Copy />
          {copied ? "Skopiowano" : "Kopiuj do schowka"}
        </Button>
      </div>
    </section>
  {/if}
</div>
