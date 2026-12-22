<script lang="ts">
  import Copy from "@lucide/svelte/icons/copy";
  import CircleX from "@lucide/svelte/icons/circle-x";
  import CircleAlert from "@lucide/svelte/icons/circle-alert";
  import CircleCheck from "@lucide/svelte/icons/circle-check";
  import Snowflake from "@lucide/svelte/icons/snowflake";
  import { Button } from "#lib/components/ui/button/index.ts";
  import { Input } from "#lib/components/ui/input/index.ts";
  import { Label } from "#lib/components/ui/label/index.ts";
  import { Switch } from "#lib/components/ui/switch/index.ts";
  import * as Sheet from "#lib/components/ui/sheet/index.ts";
  import { destructive, success } from "#lib/stores/toast.svelte.ts";
  import { copyWithFeedback } from "#lib/utils/clipboard.ts";
  import type { PackWizardState } from "./wizard-state.svelte";

  type Props = {
    wizard: PackWizardState;
    open: boolean;
    onOpenChange: (open: boolean) => void;
  };
  let { wizard, open, onOpenChange }: Props = $props();

  let copied = $state(false);
  let copyError = $state<string | null>(null);

  const errors = $derived(wizard.distributionErrors());
  const errorByField = $derived.by(() => {
    const m: Record<string, string> = {};
    for (const e of errors) m[e.field] = e.message;
    return m;
  });

  const previewText = $derived(wizard.entryPreview(wizard.generatedAt()));

  const requiredFields = $derived([
    {
      id: "download_url",
      label: "URL pobierania",
      ok: !!wizard.distributionForm.download_url?.trim(),
    },
    {
      id: "min_app_version",
      label: "Min. wersja aplikacji",
      ok: !!wizard.distributionForm.min_app_version?.trim(),
    },
  ]);
  const filledRequired = $derived(requiredFields.filter((field) => field.ok).length);

  async function copyPreview() {
    copyError = null;
    const result = await copyWithFeedback(previewText, (v) => (copied = v));
    if (result.ok) {
      success("Skopiowano", "Wpis index.json zapisany w schowku");
    } else {
      copyError = `Nie udało się skopiować: ${String(result.error)}`;
      destructive("Nie udało się skopiować", String(result.error));
    }
  }
</script>

<Sheet.Root {open} {onOpenChange}>
  <Sheet.Content side="right" class="flex w-[640px] max-w-[92vw] flex-col">
    <Sheet.Header>
      <p class="studio-eyebrow mb-2">Publikacja / Repozytorium</p>
      <Sheet.Title>Wpis index.json</Sheet.Title>
      <Sheet.Description>
        Dodaj adres pobierania gotowego voicepacka i skopiuj wpis do swojego repozytorium.
      </Sheet.Description>
    </Sheet.Header>

    <div class="min-h-0 flex-1 overflow-auto p-6">
      {#if copyError}
        <div class="studio-alert" data-tone="destructive" role="alert">
          <CircleAlert class="mt-0.5 size-3.5 shrink-0" />
          <span>{copyError}</span>
        </div>
      {/if}

      <div class="flex flex-col gap-4">
        <div class="studio-metrics">
          <div class="studio-metric">
            <span class="studio-metric-value">{filledRequired}/2</span>
            <span class="studio-metric-label">Pola wymagane</span>
          </div>
          <div class="studio-metric">
            <span class="studio-metric-value">{errors.length}</span>
            <span class="studio-metric-label">Błędy wpisu</span>
          </div>
        </div>

        <div class="studio-alert flex items-center justify-between gap-4">
          <div class="flex items-start gap-3">
            <Snowflake class="text-foreground-muted mt-0.5 size-4 shrink-0" />
            <div class="flex flex-col gap-0.5">
              <span class="text-sm font-medium">Zamrożona data publikacji</span>
              <span class="text-muted-foreground text-sm">
                Przypnij stałą wartość <code>generated_at</code> przy każdym podglądzie.
              </span>
            </div>
          </div>
          <Switch
            checked={wizard.freezeGeneratedAt}
            onCheckedChange={(v) => (wizard.freezeGeneratedAt = v)}
            aria-label="Zamrożona data publikacji"
          />
        </div>

        <div class="grid gap-4 sm:grid-cols-2">
          <div class="grid gap-1.5 sm:col-span-2">
            <Label for="dist-url">URL pobierania</Label>
            <Input
              id="dist-url"
              value={wizard.distributionForm.download_url ?? ""}
              oninput={(e) => (wizard.distributionForm.download_url = e.currentTarget.value)}
              placeholder="https://…"
              aria-invalid={!!errorByField.download_url}
            />
            {#if errorByField.download_url}
              <p class="text-destructive text-sm">{errorByField.download_url}</p>
            {/if}
          </div>
          <div class="grid gap-1.5">
            <Label for="dist-minv">Minimalna wersja aplikacji</Label>
            <Input
              id="dist-minv"
              value={wizard.distributionForm.min_app_version ?? ""}
              oninput={(e) => (wizard.distributionForm.min_app_version = e.currentTarget.value)}
              placeholder="0.2.0"
              aria-invalid={!!errorByField.min_app_version}
            />
            {#if errorByField.min_app_version}
              <p class="text-destructive text-sm">{errorByField.min_app_version}</p>
            {/if}
          </div>
          <div class="grid gap-1.5">
            <Label for="dist-pub">Data publikacji</Label>
            <Input
              id="dist-pub"
              value={wizard.distributionForm.published_at ?? ""}
              oninput={(e) => (wizard.distributionForm.published_at = e.currentTarget.value)}
              placeholder="2026-06-28"
            />
            <p class="text-muted-foreground text-sm">wolny tekst, np. data lub RFC3339</p>
          </div>
          <div class="grid gap-1.5 sm:col-span-2">
            <Label for="dist-cover">URL okładki</Label>
            <Input
              id="dist-cover"
              value={wizard.distributionForm.cover_url ?? ""}
              oninput={(e) => (wizard.distributionForm.cover_url = e.currentTarget.value)}
              placeholder="https://…/cover.jpg"
              aria-invalid={!!errorByField.cover_url}
            />
            {#if errorByField.cover_url}
              <p class="text-destructive text-sm">{errorByField.cover_url}</p>
            {/if}
          </div>
        </div>
      </div>

      {#if errors.length > 0}
        <div class="studio-alert mt-4" data-tone="destructive" role="alert">
          <CircleAlert class="size-3.5 shrink-0" />
          <span>Popraw błędy przed skopiowaniem wpisu.</span>
        </div>
      {/if}

      <div class="mt-6 flex flex-col gap-2">
        <div class="flex items-center justify-between">
          <h3 class="studio-section-label">Podgląd JSON</h3>
          {#if previewText}
            <span class="text-success flex items-center gap-1.5 text-sm">
              <CircleCheck class="size-3" /> Wpis gotowy
            </span>
          {/if}
        </div>
        <pre
          class="border-border bg-background max-h-80 overflow-auto rounded-lg border p-4 font-mono text-sm leading-relaxed">{previewText}</pre>
      </div>
    </div>

    <Sheet.Footer class="px-6 pb-6">
      <Button onclick={copyPreview} disabled={errors.length > 0 || !previewText}>
        <Copy />
        {copied ? "Skopiowano" : "Kopiuj do schowka"}
      </Button>
      <Button variant="ghost" onclick={() => onOpenChange(false)}>
        <CircleX />
        Zamknij
      </Button>
    </Sheet.Footer>
  </Sheet.Content>
</Sheet.Root>
