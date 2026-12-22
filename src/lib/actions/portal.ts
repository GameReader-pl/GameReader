import type { Action } from "svelte/action";

export const portal: Action<HTMLElement, string | undefined> = (
  node: HTMLElement,
  target: string | undefined,
) => {
  function mount() {
    if (typeof document === "undefined") return;
    const dest: HTMLElement =
      (target ? document.querySelector<HTMLElement>(target) : null) ?? document.body;
    if (node.parentElement !== dest) dest.appendChild(node);
  }

  mount();

  return {
    update(next: string | undefined) {
      target = next;
      mount();
    },
    destroy() {
      node.remove();
    },
  };
};

export function lockBodyScroll(active: boolean) {
  if (typeof document === "undefined") return;
  if (active) {
    document.body.dataset.scrollLock = String(Number(document.body.dataset.scrollLock ?? 0) + 1);
    document.body.style.overflow = "hidden";
  } else {
    const v = Number(document.body.dataset.scrollLock ?? 0) - 1;
    document.body.dataset.scrollLock = String(Math.max(0, v));
    if (v <= 0) document.body.style.overflow = "";
  }
}
