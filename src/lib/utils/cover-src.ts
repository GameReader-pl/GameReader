import { commands } from "#lib/bindings.ts";

/**
 * Resolves a `cover_url` from the catalog feed into a src usable in an
 * `<img>`/CSS `url()`. Repository browse art is already an http(s) URL and is
 * returned as-is; a locally-imported pack's cover is a path relative to the
 * current voice-pack library root (which may have been moved to a
 * user-configured location, see `LibrarySettings`).
 *
 * The backend reads the file directly and hands back a `data:` URL rather
 * than going through Tauri's asset protocol + `convertFileSrc`: that path
 * requires the resolved absolute path to match the app's configured
 * filesystem scope, which ties correct image loading to scope config
 * matching wherever the user has pointed the library. Reading server-side
 * sidesteps that: a `#[tauri::command]` already has full filesystem access
 * with no scope involved, so this keeps working regardless of which drive or
 * folder the library root has been moved to.
 */
export async function resolveCoverSrc(coverUrl: string | null | undefined): Promise<string | null> {
  if (!coverUrl) return null;
  if (/^https?:\/\//.test(coverUrl)) return coverUrl;
  return commands.readLibraryImage(coverUrl);
}
