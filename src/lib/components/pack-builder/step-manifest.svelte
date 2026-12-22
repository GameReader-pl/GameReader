<script lang="ts">
  import Plus from "@lucide/svelte/icons/plus";
  import Trash2 from "@lucide/svelte/icons/trash-2";
  import CircleAlert from "@lucide/svelte/icons/circle-alert";
  import CircleCheck from "@lucide/svelte/icons/circle-check";
  import Copy from "@lucide/svelte/icons/copy";
  import StepIntro from "./step-intro.svelte";
  import { Label } from "#lib/components/ui/label/index.ts";
  import { Button } from "#lib/components/ui/button/index.ts";
  import { countLabel } from "#lib/utils/format.ts";
  import { copyWithFeedback } from "#lib/utils/clipboard.ts";
  import type { ManifestRequirement } from "#lib/bindings.ts";
  import type { PackWizardState } from "./wizard-state.svelte";

  type Props = { wizard: PackWizardState };
  let { wizard }: Props = $props();

  const HTTPS_URL_RE = /^https:\/\/\S+$/;

  let copiedId = $state(false);

  async function copyId() {
    if (!wizard.savedManifestId) return;
    await copyWithFeedback(wizard.savedManifestId, (v) => (copiedId = v), 2000);
  }

  function addRequirement() {
    wizard.manifestForm.requirements = [
      ...wizard.manifestForm.requirements,
      { name: "", description: "", url: null },
    ];
  }

  function removeRequirement(index: number) {
    wizard.manifestForm.requirements = wizard.manifestForm.requirements.filter(
      (_, i) => i !== index,
    );
  }

  function requirementError(r: ManifestRequirement): string | null {
    if (!r.name.trim()) return "Nazwa jest wymagana";
    if (!r.description.trim()) return "Opis jest wymagany";
    if (r.url && r.url.trim() && !HTTPS_URL_RE.test(r.url.trim())) {
      return "URL musi zaczynać się od https://";
    }
    return null;
  }

  const errors = $derived(wizard.validateManifest());
  const errorFor = $derived.by(() => {
    const map: Record<string, string> = {};
    for (const error of errors) map[error.field] ??= error.message;
    return map;
  });
</script>

<section class="flex flex-col gap-4">
  {#if !wizard.manifestForm}
    <p class="text-foreground-muted text-sm">Ładowanie…</p>
  {:else}
    <StepIntro
      title="Informacje o paczce"
      description="To informacje, które gracze zobaczą w bibliotece. Opisz grę, autora i głos, który usłyszą."
    >
      {#snippet side()}
        <div class="flex items-center gap-2">
          {#if errors.length === 0}
            <span class="studio-tag" data-tone="success">
              <CircleCheck class="size-3" /> Gotowe do zapisu
            </span>
          {:else}
            <span class="studio-tag" data-tone="warning"
              >{countLabel(errors.length, "pole", "pola", "pól")} do uzupełnienia</span
            >
          {/if}
        </div>
      {/snippet}
    </StepIntro>
    {#if wizard.manifestError}
      <div class="studio-alert" data-tone="destructive" role="alert">
        <CircleAlert class="mt-0.5 size-4 shrink-0" />
        <span>{wizard.manifestError}</span>
      </div>
    {/if}

    <div class="flex flex-col gap-3">
      <div class="studio-panel">
        <div class="studio-panel-heading">
          <div>
            <h3>Informacje o paczce</h3>
            <p>Pola wymagane i widoczne dla graczy w bibliotece.</p>
          </div>
          <span class="studio-tag">manifest.json</span>
        </div>
        <div class="studio-panel-body flex flex-col gap-3">
          <div class="grid gap-3 sm:grid-cols-2">
            <div class="studio-field">
              <span class="studio-field-label">
                <Label for="manifest-name">Nazwa</Label>
                <span class="text-destructive" aria-hidden="true">*</span>
                <span class="sr-only">(pole wymagane)</span>
              </span>
              <input
                id="manifest-name"
                value={wizard.manifestForm.name ?? ""}
                oninput={(e) => (wizard.manifestForm.name = e.currentTarget.value)}
                placeholder="Nazwa Gry"
                required
                aria-invalid={!!errorFor.name}
              />
            </div>
            <div class="studio-field">
              <span class="studio-field-label">
                <Label for="manifest-version">Wersja</Label>
                <span class="text-destructive" aria-hidden="true">*</span>
                <span class="sr-only">(pole wymagane)</span>
              </span>
              <input
                id="manifest-version"
                value={wizard.manifestForm.version ?? ""}
                oninput={(e) => (wizard.manifestForm.version = e.currentTarget.value)}
                placeholder="1.2.3"
                required
                aria-invalid={!!errorFor.version}
              />
              <p>semver, np. <code>1.2.3</code></p>
            </div>
          </div>
          <div class="grid gap-3 sm:grid-cols-2">
            <div class="studio-field">
              <span class="studio-field-label">
                <Label for="manifest-author">Autor</Label>
                <span class="text-destructive" aria-hidden="true">*</span>
                <span class="sr-only">(pole wymagane)</span>
              </span>
              <input
                id="manifest-author"
                value={wizard.manifestForm.author ?? ""}
                oninput={(e) => (wizard.manifestForm.author = e.currentTarget.value)}
                placeholder="twórca"
                required
                aria-invalid={!!errorFor.author}
              />
            </div>
            <div class="studio-field">
              <span class="studio-field-label">
                <Label for="manifest-locale">Język</Label>
                <span class="text-destructive" aria-hidden="true">*</span>
                <span class="sr-only">(pole wymagane)</span>
              </span>
              <input
                id="manifest-locale"
                value={wizard.manifestForm.locale ?? ""}
                oninput={(e) => (wizard.manifestForm.locale = e.currentTarget.value)}
                placeholder="pl-PL"
                required
                aria-invalid={!!errorFor.locale}
              />
              <p>BCP 47, np. <code>pl-PL</code></p>
            </div>
          </div>
          <div class="grid gap-3 sm:grid-cols-2">
            <div class="studio-field">
              <span class="studio-field-label">
                <Label for="manifest-tts">Silnik TTS</Label>
                <span class="text-destructive" aria-hidden="true">*</span>
                <span class="sr-only">(pole wymagane)</span>
              </span>
              <input
                id="manifest-tts"
                value={wizard.manifestForm.tts_engine ?? ""}
                oninput={(e) => (wizard.manifestForm.tts_engine = e.currentTarget.value)}
                placeholder="ElevenLabs"
                required
                aria-invalid={!!errorFor.tts_engine}
              />
            </div>
            <div class="studio-field">
              <Label for="manifest-tts-voice">Głos</Label>
              <input
                id="manifest-tts-voice"
                value={wizard.manifestForm.tts_voice ?? ""}
                oninput={(e) => (wizard.manifestForm.tts_voice = e.currentTarget.value)}
                placeholder="np. Brian, pl-PL-Marek"
              />
            </div>
          </div>
          <div class="studio-field">
            <Label for="manifest-desc">Opis</Label>
            <textarea
              id="manifest-desc"
              value={wizard.manifestForm.description ?? ""}
              oninput={(e) => (wizard.manifestForm.description = e.currentTarget.value)}
              rows={3}
              placeholder="Krótki opis widoczny w repozytorium"></textarea>
          </div>
        </div>
      </div>

      <div class="studio-panel">
        <div class="studio-panel-heading">
          <div>
            <h3>Wymagania dodatkowe</h3>
            <p>Zależności pokazywane przed uruchomieniem sesji (np. spolszczenie, mod).</p>
          </div>
          <Button variant="outline" size="sm" onclick={addRequirement}>
            <Plus class="size-3.5" />
            Dodaj
          </Button>
        </div>
        <div class="studio-panel-body flex flex-col gap-3">
          {#if wizard.manifestForm.requirements.length === 0}
            <p class="text-foreground-muted text-sm leading-relaxed">
              Brak wymagań dodatkowych — voicepack zadziała bez dodatkowych zależności.
            </p>
          {/if}

          {#each wizard.manifestForm.requirements as requirement, i (i)}
            {@const err = requirementError(requirement)}
            <div class="studio-subcard">
              <div class="flex items-center justify-between gap-3">
                <span class="studio-section-label">Wymaganie {i + 1}</span>
                <button
                  type="button"
                  class="studio-row-action studio-row-action-destructive"
                  onclick={() => removeRequirement(i)}
                  aria-label="Usuń wymaganie"
                >
                  <Trash2 class="size-3.5" />
                </button>
              </div>
              <div class="grid gap-3 sm:grid-cols-2">
                <div class="studio-field">
                  <Label for={`req-name-${i}`}>Nazwa</Label>
                  <input
                    id={`req-name-${i}`}
                    value={requirement.name ?? ""}
                    oninput={(e) => (requirement.name = e.currentTarget.value)}
                    placeholder="np. Spolszczenie RDR2"
                    aria-invalid={!!err && !requirement.name.trim()}
                  />
                </div>
                <div class="studio-field">
                  <Label for={`req-url-${i}`}>URL (opcjonalnie)</Label>
                  <input
                    id={`req-url-${i}`}
                    value={requirement.url ?? ""}
                    oninput={(e) => (requirement.url = e.currentTarget.value)}
                    placeholder="https://…"
                    aria-invalid={!!err &&
                      !!requirement.url &&
                      !HTTPS_URL_RE.test(requirement.url.trim())}
                  />
                </div>
                <div class="studio-field sm:col-span-2">
                  <Label for={`req-desc-${i}`}>Opis (instrukcja instalacji)</Label>
                  <textarea
                    id={`req-desc-${i}`}
                    value={requirement.description ?? ""}
                    oninput={(e) => (requirement.description = e.currentTarget.value)}
                    rows={2}
                    placeholder="Jak zainstalować to wymaganie"
                    aria-invalid={!!err && !requirement.description.trim()}></textarea>
                </div>
              </div>
              {#if err}
                <p class="text-destructive text-sm">{err}</p>
              {/if}
            </div>
          {/each}
        </div>
      </div>

      <div class="studio-panel studio-idbar">
        <span class="studio-section-label shrink-0">ID voicepacka</span>
        <code class="studio-idbar-value" title={wizard.savedManifestId ?? undefined}
          >{wizard.savedManifestId ?? "— jeszcze nie zapisano —"}</code
        >
        {#if wizard.savedManifestId}
          <Button variant="outline" size="sm" onclick={copyId} data-tooltip="Skopiuj identyfikator">
            <Copy class="size-3.5" />
            {copiedId ? "Skopiowano" : "Kopiuj"}
          </Button>
        {/if}
      </div>
    </div>
  {/if}
</section>
