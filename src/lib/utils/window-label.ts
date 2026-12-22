import type { WindowInfo } from "#lib/bindings.ts";

/**
 * What an enumerated window should *display* as in a picker.
 *
 * The backend reports `title` exactly as Windows gives it, empty included — that value feeds
 * `CaptureTarget::Window { title }`, which re-identifies the window after a re-create event,
 * so it must stay the real title. Borderless/fullscreen games routinely never call
 * `SetWindowText`, so the label falls back to the process's app name, then the hwnd.
 */
export function windowLabel(w: Pick<WindowInfo, "title" | "app_name" | "hwnd">): string {
  return w.title || w.app_name || `Okno ${w.hwnd}`;
}
