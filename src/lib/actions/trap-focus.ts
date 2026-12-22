import type { Action } from "svelte/action";

const FOCUSABLE =
  'a[href], area[href], button:not([disabled]), input:not([disabled]):not([type="hidden"]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"]), [contenteditable="true"]';

export interface TrapFocusOptions {
  active?: boolean;
  initialFocus?: "first" | "container";
  restoreFocus?: boolean;
}

export const trapFocus: Action<HTMLElement, TrapFocusOptions | undefined> = (
  node: HTMLElement,
  options: TrapFocusOptions | undefined,
) => {
  let active = options?.active ?? true;
  let restoreFocus = options?.restoreFocus ?? true;
  let initial: "first" | "container" = options?.initialFocus ?? "first";
  let previouslyFocused: Element | null = null;

  function focusables(): HTMLElement[] {
    return Array.from(node.querySelectorAll<HTMLElement>(FOCUSABLE)).filter(
      (el) => !el.hasAttribute("aria-hidden") && el.offsetParent !== null,
    );
  }

  function onKey(e: KeyboardEvent) {
    if (!active) return;
    if (e.key !== "Tab") return;
    const list = focusables();
    if (list.length === 0) {
      e.preventDefault();
      return;
    }
    const first = list[0];
    const last = list[list.length - 1];
    const current = document.activeElement as HTMLElement | null;

    if (e.shiftKey) {
      if (current === first || !node.contains(current)) {
        e.preventDefault();
        last.focus();
      }
    } else {
      if (current === last || !node.contains(current)) {
        e.preventDefault();
        first.focus();
      }
    }
  }

  function activate() {
    previouslyFocused = document.activeElement;
    if (initial === "first") {
      const list = focusables();
      if (list[0]) list[0].focus();
    } else {
      node.setAttribute("tabindex", "-1");
      node.focus();
    }
    document.addEventListener("keydown", onKey, true);
  }

  function deactivate() {
    document.removeEventListener("keydown", onKey, true);
    if (restoreFocus && previouslyFocused instanceof HTMLElement) {
      previouslyFocused.focus();
    }
  }

  if (active) activate();

  return {
    update(next: TrapFocusOptions | undefined) {
      const wasActive = active;
      active = next?.active ?? true;
      restoreFocus = next?.restoreFocus ?? true;
      if (next?.initialFocus) initial = next.initialFocus;
      if (active && !wasActive) activate();
      if (!active && wasActive) deactivate();
    },
    destroy() {
      deactivate();
    },
  };
};
