/**
 * The app opens in dark mode until the user picks a theme with the title-bar
 * toggle; their choice is then remembered.
 *
 * `ModeWatcher`'s `defaultMode` cannot express that on its own. mode-watcher
 * (1.1.0) creates its persisted preference when its module is first evaluated
 * and writes `"system"` to storage before `ModeWatcher` mounts, so the mount
 * then reads `"system"` back and follows the OS colour scheme. The toggle only
 * ever stores `"light"` or `"dark"`, so any other stored value (missing,
 * `"system"`, or garbage) means the user never chose: store `"dark"` before
 * mode-watcher loads. This module must be imported before `mode-watcher`.
 */

/**
 * mode-watcher's default `modeStorageKey`. Keep it: a custom key makes
 * mode-watcher migrate the `"system"` it already wrote into the new key, and
 * existing users' choices are stored under this one.
 */
export const MODE_STORAGE_KEY = "mode-watcher-mode";

/** The theme used until the user picks one. */
export const DEFAULT_MODE = "dark";

/** Stores {@link DEFAULT_MODE} unless the user has explicitly chosen a theme. */
export function ensureDefaultMode(storage: Pick<Storage, "getItem" | "setItem">): void {
  const stored = storage.getItem(MODE_STORAGE_KEY);
  if (stored === "light" || stored === "dark") return;
  storage.setItem(MODE_STORAGE_KEY, DEFAULT_MODE);
}

if (typeof localStorage !== "undefined") {
  ensureDefaultMode(localStorage);
}
