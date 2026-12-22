import { afterEach, expect, test, vi } from "vitest";
import { matches, shortcut } from "#lib/actions/shortcut.ts";
import { lockBodyScroll, portal } from "#lib/actions/portal.ts";
import { trapFocus } from "#lib/actions/trap-focus.ts";

afterEach(() => {
  document.body.replaceChildren();
  delete document.body.dataset.scrollLock;
  document.body.style.overflow = "";
});

test("shortcut matches keys and modifiers and releases its listener", () => {
  const node = document.createElement("button");
  const callback = vi.fn();
  node.addEventListener("shortcut", callback);
  const binding = shortcut(node, { key: "k", ctrl: true });
  const key = (options: KeyboardEventInit) =>
    new KeyboardEvent("keydown", { key: "k", cancelable: true, ...options });
  const event = key({ ctrlKey: true, metaKey: true });
  document.dispatchEvent(event);
  expect(callback).toHaveBeenCalledOnce();
  expect(event.defaultPrevented).toBe(true);
  expect(matches(key({}), { key: "K" })).toBe(true);
  expect(matches(key({}), { key: "k", ctrl: true })).toBe(false);
  expect(matches(key({}), { key: "k", enabled: false })).toBe(false);
  expect(matches(key({ shiftKey: true }), { key: "k" })).toBe(false);
  expect(matches(key({ altKey: true }), { key: "k" })).toBe(false);
  expect(matches(key({ altKey: true, shiftKey: true }), { key: "k", alt: true, shift: true })).toBe(
    true,
  );
  binding?.update?.({ key: "b", preventDefault: false });
  document.dispatchEvent(key({}));
  const other = key({ key: "b" });
  document.dispatchEvent(other);
  expect(other.defaultPrevented).toBe(false);
  expect(callback).toHaveBeenCalledTimes(2);
  binding?.destroy?.();
  document.dispatchEvent(other);
  expect(callback).toHaveBeenCalledTimes(2);
});

test("portal moves to selector or fallback targets and removes on destroy", () => {
  const target = document.createElement("section");
  target.id = "target";
  document.body.append(target);
  const node = document.createElement("div");
  const action = portal(node, "#target");
  expect(node.parentElement).toBe(target);
  action?.update?.("#target");
  expect(node.parentElement).toBe(target);
  action?.update?.("#missing");
  expect(node.parentElement).toBe(document.body);
  action?.update?.(undefined);
  expect(node.parentElement).toBe(document.body);
  action?.destroy?.();
  expect(node.isConnected).toBe(false);
  const fallback = portal(node);
  expect(node.parentElement).toBe(document.body);
  fallback?.destroy?.();
});

test("concurrent modals keep body scrolling locked until the final unlock", () => {
  lockBodyScroll(true);
  lockBodyScroll(true);
  expect(document.body.dataset.scrollLock).toBe("2");
  expect(document.body.style.overflow).toBe("hidden");
  lockBodyScroll(false);
  expect(document.body.style.overflow).toBe("hidden");
  lockBodyScroll(false);
  expect(document.body.style.overflow).toBe("");
});

test("focus trap wraps tabs, ignores hidden elements and restores the trigger", () => {
  const trigger = document.createElement("button");
  const container = document.createElement("div");
  const buttons = Array.from({ length: 3 }, () => document.createElement("button"));
  for (const button of buttons) Object.defineProperty(button, "offsetParent", { value: container });
  buttons[1].setAttribute("aria-hidden", "true");
  container.append(...buttons);
  document.body.append(trigger, container);
  trigger.focus();
  const trap = trapFocus(container);
  expect(document.activeElement).toBe(buttons[0]);
  document.dispatchEvent(new KeyboardEvent("keydown", { key: "Tab", shiftKey: true }));
  expect(document.activeElement).toBe(buttons[2]);
  document.dispatchEvent(new KeyboardEvent("keydown", { key: "Tab" }));
  expect(document.activeElement).toBe(buttons[0]);
  document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" }));
  expect(document.activeElement).toBe(buttons[0]);
  trap?.update?.({ active: false });
  expect(document.activeElement).toBe(trigger);
  trap?.update?.({ active: true, initialFocus: "container", restoreFocus: false });
  expect(document.activeElement).toBe(container);
  trap?.destroy?.();
  expect(document.activeElement).toBe(container);
});

test("empty traps can start inactive and prevent Tab after activation", () => {
  const node = document.createElement("div");
  document.body.append(node);
  const trap = trapFocus(node, { active: false });
  trap?.update?.(undefined);
  const tab = new KeyboardEvent("keydown", { key: "Tab", cancelable: true });
  document.dispatchEvent(tab);
  expect(tab.defaultPrevented).toBe(true);
  trap?.destroy?.();
});
