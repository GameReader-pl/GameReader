// @vitest-environment node
import { describe, expect, test } from "vitest";
import type { CatalogItemView } from "#lib/bindings.ts";
import { updatableVersions } from "#lib/utils/catalog-feed.ts";

function item(overrides: Partial<CatalogItemView> = {}): CatalogItemView {
  return {
    content_type: "VoicePacks",
    source: "Repository",
    repository_id: "11111111-1111-1111-1111-111111111111",
    repository_name: "Main",
    entry_id: "22222222-2222-2222-2222-222222222222",
    voice_pack_id: null,
    name: "Pack",
    version: "1.0.0",
    file_size_bytes: 1024,
    installed: true,
    installed_version: "1.0.0",
    update_available: false,
    is_new: false,
    description: null,
    tts_engine: "ElevenLabs",
    author: "author",
    locale: null,
    tts_voice: null,
    has_preset: false,
    has_plugin: false,
    cover_url: null,
    requirements: [],
    ...overrides,
  } as CatalogItemView;
}

/** Stands in for the store's `itemKey`; the name is unique per fixture. */

describe("updatableVersions", () => {
  test("maps voice_pack_id to the newer version for items with an update", () => {
    const items = [
      item({
        name: "Alpha",
        voice_pack_id: "aaaaaaaa-1111-1111-1111-111111111111",
        version: "1.2.0",
        update_available: true,
      }),
      item({
        name: "Beta",
        voice_pack_id: "bbbbbbbb-2222-2222-2222-222222222222",
        update_available: false,
      }),
    ];

    const result = updatableVersions(items);

    expect(result.get("aaaaaaaa-1111-1111-1111-111111111111")).toBe("1.2.0");
    expect(result.has("bbbbbbbb-2222-2222-2222-222222222222")).toBe(false);
  });

  test("skips items with no voice_pack_id even when flagged", () => {
    // Shouldn't happen in practice (update_available implies installed, which
    // implies a voice_pack_id), but the map must not throw or insert "null".
    const items = [item({ voice_pack_id: null, update_available: true })];

    expect(updatableVersions(items).size).toBe(0);
  });

  test("an empty page yields an empty map", () => {
    expect(updatableVersions([]).size).toBe(0);
  });
});
