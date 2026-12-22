import type { CatalogItemView } from "#lib/bindings.ts";

/**
 * Reduces a list of installed packs to `voice_pack_id -> the newer version
 * available`, for every item that has one. Used wherever installed packs are
 * listed outside the Library grid (e.g. the session pack picker) so those
 * places can flag "update available" without re-deriving the comparison.
 */
export function updatableVersions(items: CatalogItemView[]): Map<string, string> {
  const map = new Map<string, string>();
  for (const item of items) {
    if (item.update_available && item.voice_pack_id) {
      map.set(item.voice_pack_id, item.version);
    }
  }
  return map;
}
