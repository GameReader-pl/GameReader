# Repository index schema

A GameReader **repository** is any HTTPS root that serves a single index file:

```
[root]/index.json
```

The body is a flat envelope with three sibling arrays — one per content type — and any section may be omitted (treated as an empty list):

```json
{
  "schema_version": "1.0.0",
  "generated_at": "2026-07-02T22:10:01Z",
  "voice_packs": [ … ],
  "plugins":    [ … ],
  "presets":    [ … ]
}
```

Validation references the items schema for each array:

- [`voice-packs-1.0.0.json`](./voice-packs-1.0.0.json) — current entry shape for items in the `voice_packs` array, including external requirements.
- [`presets-1.0.0.json`](./presets-1.0.0.json) — entry shape for items in the `presets` array.
- [`plugins-1.0.0.json`](./plugins-1.0.0.json) — entry shape for items in the `plugins` array.

Array order is not significant. Hosts that still advertise the legacy per-section files (`/voice-packs/index.json`, `/presets/index.json`, `/plugins/index.json`) are not supported by this build — a refresh against them returns an error.

## Shared entry fields

Every entry carries: `id` (uuid), `name`, `version` (semver),
`download_url` (absolute `https`), `file_size_bytes`, and `checksum` (blake3 hex
of the downloadable artifact). Optional: `description`, `published_at`,
`min_app_version`.

`file_size_bytes` lets the app pre-check free disk space before a (possibly
multi-GB) download; `checksum` is verified against the streamed download.

## Type-specific fields

- **voice-packs**: `tts_engine` (required), `author`, `locale` (BCP-47, required, blank → entry rejected), optional `tts_voice` identifier, capability flags, `cover_url` (required — an `https://` browse cover), and optional external `requirements` with install instructions.
- **plugins**: `arch` (`x86`/`x64`, required), `abi_version`.
- **presets**: none beyond the shared fields; `download_url` points to a `preset.json`.

## Compatibility

`schema_version` is the runtime gate — the app accepts any `1.x` index and
ignores unknown fields, so additive changes are backward compatible.
