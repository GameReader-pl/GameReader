import type {
  EntryMeta,
  ManifestRequirement,
  ManifestSummary,
  VoicePackEntry,
} from "#lib/bindings.ts";

/**
 * Schema version stamped into every emitted index envelope. Mirrors
 * `SUPPORTED_SCHEMA_MAJOR` (1) in `crates/gr-core/src/repository/entry.rs`
 * and is the value the fetcher tolerates as a major-version match.
 */
export const SCHEMA_VERSION = "1.0.0";

/** Permissive semver: `MAJOR.MINOR.PATCH` with optional pre-release/build. */
export const SEMVER_RE = /^\d+\.\d+\.\d+(?:[-+][0-9A-Za-z.-]+)?$/;

/** Matches the HTTPS-only `RepositoryUrl::parse` constraint in `gr-core`. */
export const HTTPS_URL_RE = /^https:\/\/\S+$/;

/**
 * Editable form state for a single voice-pack entry. The pack-builder wizard
 * keeps the **manifest** as the source of truth for name/version/tts_engine/
 * author/locale/description/requirements (carried by the saved
 * `manifest.json`); only distribution metadata that lives in the index
 * envelope is hand-edited here.
 */
export type DistributionForm = {
  download_url: string;
  cover_url: string;
  min_app_version: string;
  published_at: string;
};

export function emptyDistributionForm(): DistributionForm {
  return {
    download_url: "",
    cover_url: "",
    min_app_version: "",
    published_at: "",
  };
}

export type DistributionField = keyof DistributionForm | "artifact";
export type DistributionError = { field: DistributionField; message: string };

export type DistributionBuildResult =
  | { ok: true; entry: VoicePackEntry }
  | { ok: false; errors: DistributionError[] };

/**
 * Per-field errors for the editable form. Pure — does not consult any
 * external state — so callers (the pack-builder wizard today, anything else
 * tomorrow) just feed in their `DistributionForm` + selected artifact path.
 */
export function validateDistribution(
  form: DistributionForm,
  hasArtifact: boolean,
): DistributionError[] {
  const errors: DistributionError[] = [];
  if (!form.download_url.trim()) {
    errors.push({ field: "download_url", message: "URL pobierania jest wymagany" });
  } else if (!HTTPS_URL_RE.test(form.download_url.trim())) {
    errors.push({
      field: "download_url",
      message: "URL musi zaczynać się od https://",
    });
  }

  if (!form.cover_url.trim()) {
    errors.push({ field: "cover_url", message: "URL okładki jest wymagany" });
  } else if (!HTTPS_URL_RE.test(form.cover_url.trim())) {
    errors.push({
      field: "cover_url",
      message: "URL okładki musi zaczynać się od https://",
    });
  }
  if (form.min_app_version.trim() && !SEMVER_RE.test(form.min_app_version.trim())) {
    errors.push({
      field: "min_app_version",
      message: "Minimalna wersja aplikacji musi być semverem",
    });
  }

  if (!hasArtifact) {
    errors.push({ field: "artifact", message: "Wybierz artefakt" });
  }
  return errors;
}

export type EntryCapabilities = {
  has_preset: boolean;
  has_plugin: boolean;
};

/**
 * Build the single entry from the saved manifest + validated distribution
 * form + computed artifact metadata. The id is taken from the manifest
 * (generated once by the wizard in the Manifest step) so re-publishing an
 * update is treated as the same pack, not a new one — install keys are
 * `repo:id`.
 */
export function buildEntry(
  manifest: ManifestSummary,
  capabilities: EntryCapabilities,
  form: DistributionForm,
  fileSizeBytes: number,
  checksum: string,
): DistributionBuildResult {
  const errors = validateDistribution(form, true);
  if (errors.length > 0) return { ok: false, errors };

  if (!manifest.id) {
    return {
      ok: false,
      errors: [
        {
          field: "artifact",
          message: "Brak stabilnego id manifestu — wróć do kroku Manifest.",
        },
      ],
    };
  }

  const meta: EntryMeta = {
    id: manifest.id,
    name: manifest.name.trim(),
    version: manifest.version.trim(),
    download_url: form.download_url.trim(),
    file_size_bytes: fileSizeBytes,
    checksum,
    description: manifest.description?.trim() || null,
    published_at: form.published_at.trim() || new Date().toISOString().replace(/\.\d{3}Z$/, "Z"),
    min_app_version: form.min_app_version.trim() || null,
  };

  const requirements: ManifestRequirement[] = (manifest.requirements ?? []).filter(
    (r) => r.name.trim() && r.description.trim(),
  );

  return {
    ok: true,
    entry: {
      ...meta,
      tts_engine: manifest.tts_engine.trim(),
      author: manifest.author.trim() || null,
      locale: manifest.locale?.trim() || null,
      tts_voice: manifest.tts_voice?.trim() || null,
      has_preset: capabilities.has_preset,
      has_plugin: capabilities.has_plugin,
      cover_url: form.cover_url.trim(),
      requirements: requirements.length > 0 ? requirements : undefined,
    } satisfies VoicePackEntry,
  };
}

/**
 * Builds the pretty-printed JSON envelope containing a single entry. `null`
 * fields are stripped so the emitted payload matches
 * `#[serde(skip_serializing_if = "Option::is_none")]` on the Rust side.
 * `generatedAt` is supplied by the caller — the wizard uses the
 * `freezeGeneratedAt` toggle pattern from the legacy `Generator indeksu`.
 */
export function previewEntryJson(entry: VoicePackEntry, generatedAt: string): string {
  const envelope = {
    schema_version: SCHEMA_VERSION,
    generated_at: generatedAt,
    voice_packs: [stripNullsAndEmpty(entry)],
  };
  return JSON.stringify(envelope, null, 2);
}

/** Recursively drop `null` properties and empty arrays so the emitted JSON
 * mirrors `#[serde(skip_serializing_if = "Option::is_none")]` and
 * `skip_serializing_if = "Vec::is_empty"` on the Rust side. */
function stripNullsAndEmpty<T>(value: T): T {
  if (Array.isArray(value)) {
    if (value.length === 0) return undefined as unknown as T;
    return value.map((v) => stripNullsAndEmpty(v)) as unknown as T;
  }
  if (value !== null && typeof value === "object") {
    const out: Record<string, unknown> = {};
    for (const [k, v] of Object.entries(value as Record<string, unknown>)) {
      if (v === null) continue;
      if (Array.isArray(v) && v.length === 0) continue;
      out[k] = stripNullsAndEmpty(v);
    }
    return out as T;
  }
  return value;
}
