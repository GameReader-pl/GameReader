import type { Action } from "svelte/action";

export interface ShortcutOptions {
  key: string;
  ctrl?: boolean;
  meta?: boolean;
  shift?: boolean;
  alt?: boolean;
  preventDefault?: boolean;
  enabled?: boolean;
}

const isMac = typeof navigator !== "undefined" && /Mac|iPhone|iPad|iPod/.test(navigator.platform);

export function matches(event: KeyboardEvent, opts: ShortcutOptions): boolean {
  if (opts.enabled === false) return false;
  const wantMeta = opts.ctrl || opts.meta;
  const hasMeta = isMac ? event.metaKey : event.ctrlKey;
  if (wantMeta && !hasMeta) return false;
  if (!!opts.shift !== event.shiftKey) return false;
  if (!!opts.alt !== event.altKey) return false;
  return event.key.toLowerCase() === opts.key.toLowerCase();
}

export const shortcut: Action<HTMLElement, ShortcutOptions> = (
  node: HTMLElement,
  opts: ShortcutOptions,
) => {
  function onKey(e: KeyboardEvent) {
    if (!matches(e, opts)) return;
    if (opts.preventDefault ?? true) e.preventDefault();
    node.dispatchEvent(new CustomEvent("shortcut", { detail: opts }));
  }
  document.addEventListener("keydown", onKey);
  return {
    update(next: ShortcutOptions) {
      opts = next;
    },
    destroy() {
      document.removeEventListener("keydown", onKey);
    },
  };
};
