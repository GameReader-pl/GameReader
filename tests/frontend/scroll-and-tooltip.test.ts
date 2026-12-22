import { afterEach, expect, test, vi } from "vitest";
import { fireEvent, render } from "@testing-library/svelte";
import { tick } from "svelte";
import ScrollHint from "#lib/components/scroll-hint.svelte";
import Tooltip from "./fixtures/tooltip.svelte";
afterEach(() => vi.unstubAllGlobals());
test("scroll hint reflects visible overflow in large panes and clears when scrolled or detached", async () => {
  const disconnect = vi.fn();
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      disconnect = disconnect;
    },
  );
  const root = document.createElement("div");
  root.style.overflowY = "auto";
  document.body.append(root);
  vi.spyOn(root, "getBoundingClientRect").mockReturnValue(new DOMRect(0, 0, 500, 500));
  Object.defineProperty(root, "clientHeight", { value: 500 });
  Object.defineProperty(root, "scrollHeight", { configurable: true, value: 1000 });
  const view = render(ScrollHint, { root: null });
  try {
    expect(view.container.querySelector('[aria-hidden="true"]')).toBeNull();
    await view.rerender({ root });
    expect(view.container.querySelector('[aria-hidden="true"]')).not.toBeNull();
    root.scrollTop = 500;
    await fireEvent.scroll(root);
    expect(view.container.querySelector('[aria-hidden="true"]')).toBeNull();
    root.scrollTop = 0;
    await fireEvent.scroll(root);
    expect(view.container.querySelector('[aria-hidden="true"]')).not.toBeNull();
    root.style.visibility = "hidden";
    await fireEvent.scroll(root);
    expect(view.container.querySelector('[aria-hidden="true"]')).toBeNull();
    root.style.visibility = "visible";
    root.style.overflowY = "hidden";
    const small = document.createElement("div");
    small.style.overflowY = "auto";
    vi.spyOn(small, "getBoundingClientRect").mockReturnValue(new DOMRect(0, 0, 500, 100));
    Object.defineProperties(small, {
      clientHeight: { configurable: true, value: 100 },
      scrollHeight: { value: 1000 },
    });
    root.append(small);
    await tick();
    await fireEvent.scroll(small);
    expect(view.container.querySelector('[aria-hidden="true"]')).toBeNull();
    Object.defineProperty(small, "clientHeight", { value: 300 });
    await fireEvent.scroll(small);
    expect(view.container.querySelector('[aria-hidden="true"]')).not.toBeNull();
    small.style.display = "none";
    await fireEvent.scroll(small);
    expect(view.container.querySelector('[aria-hidden="true"]')).toBeNull();
    await fireEvent.scroll(document.body);
    await view.rerender({ root: null });
    expect(disconnect).toHaveBeenCalledOnce();
  } finally {
    root.remove();
  }
});
test("tooltip waits for hover or focus, cancels quick exits, and removes portal/timers on unmount", async () => {
  vi.useFakeTimers();
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      unobserve() {}
      disconnect() {}
    },
  );
  const view = render(Tooltip);
  const anchor = view.getByRole("presentation");
  await fireEvent.mouseEnter(anchor);
  await vi.advanceTimersByTimeAsync(399);
  expect(view.getAllByText("Tooltip label")).toHaveLength(1);
  await fireEvent.mouseLeave(anchor);
  await vi.advanceTimersByTimeAsync(100);
  expect(view.getAllByText("Tooltip label")).toHaveLength(1);
  await fireEvent.focusIn(anchor);
  await fireEvent.focusIn(anchor);
  await vi.advanceTimersByTimeAsync(400);
  await tick();
  expect(view.getAllByText("Tooltip label")).toHaveLength(2);
  await fireEvent.focusOut(anchor);
  await fireEvent.mouseEnter(anchor);
  await vi.advanceTimersByTimeAsync(80);
  expect(view.getAllByText("Tooltip label")).toHaveLength(2);
  await fireEvent.mouseLeave(anchor);
  await fireEvent.mouseLeave(anchor);
  await vi.advanceTimersByTimeAsync(80);
  await tick();
  expect(view.getAllByText("Tooltip label")).toHaveLength(1);
  await fireEvent.mouseEnter(anchor);
  view.unmount();
  await vi.advanceTimersByTimeAsync(500);
  expect(view.queryAllByText("Tooltip label")).toHaveLength(0);
});
