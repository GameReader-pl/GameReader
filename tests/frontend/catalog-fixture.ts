import type { CatalogItemView } from "#lib/bindings.ts";

export function catalogItem(overrides: Partial<CatalogItemView> = {}): CatalogItemView {
  return {
    content_type: "VoicePacks",
    source: "Repository",
    repository_id: "repo",
    repository_name: "Main",
    entry_id: "entry",
    voice_pack_id: "pack",
    name: "Test pack",
    version: "2.0.0",
    published_at: null,
    file_size_bytes: 1024,
    installed: false,
    installed_version: "1.0.0",
    update_available: false,
    is_new: false,
    description: null,
    tts_engine: "Engine",
    author: "Author",
    locale: "pl",
    tts_voice: null,
    has_preset: false,
    has_plugin: false,
    cover_url: null,
    requirements: [],
    ...overrides,
  };
}
