import { afterEach, expect, test, vi } from "vitest";
import { fireEvent, render, waitFor } from "@testing-library/svelte";
import { createRawSnippet, tick } from "svelte";
import CursorTooltip from "#lib/components/cursor-tooltip.svelte";
import Popover from "#lib/components/ui/popover/popover.svelte";

afterEach(() => vi.unstubAllGlobals());

test("cursor tooltip delays appearance, follows the pointer and cancels on exit or visibility loss", async () => {
  vi.useFakeTimers();
  const hidden = vi.spyOn(document, "hidden", "get").mockReturnValue(false);
  const view = render(CursorTooltip);
  const anchor = document.createElement("button");
  anchor.dataset.tooltip = "Helpful hint";
  document.body.append(anchor);
  try {
    await fireEvent.pointerMove(document, { clientX: 1, clientY: 2 });
    await fireEvent.mouseOver(anchor, { clientX: 10, clientY: 20 });
    await vi.advanceTimersByTimeAsync(999);
    expect(view.queryByRole("tooltip")).toBeNull();
    await vi.advanceTimersByTimeAsync(1);
    await tick();
    expect(view.getByRole("tooltip")).toHaveTextContent("Helpful hint");
    expect(view.getByRole("tooltip").style.transform).toBe("translate3d(22px, 32px, 0)");
    await fireEvent(document, new MouseEvent("pointermove", { clientX: 30, clientY: 40 }));
    await fireEvent(document, new MouseEvent("pointermove", { clientX: 50, clientY: 60 }));
    await vi.advanceTimersByTimeAsync(20);
    expect(view.getByRole("tooltip").style.transform).toBe("translate3d(62px, 72px, 0)");
    await fireEvent.mouseOut(anchor);
    expect(view.queryByRole("tooltip")).toBeNull();
    await fireEvent.mouseOver(anchor);
    await fireEvent.mouseOver(anchor);
    await vi.advanceTimersByTimeAsync(500);
    await fireEvent.mouseOut(anchor);
    await vi.advanceTimersByTimeAsync(1000);
    expect(view.queryByRole("tooltip")).toBeNull();
    await fireEvent.mouseOver(anchor);
    hidden.mockReturnValue(true);
    await fireEvent(document, new Event("visibilitychange"));
    await fireEvent.mouseOver(anchor);
    await fireEvent.pointerMove(document);
    await vi.advanceTimersByTimeAsync(1000);
    expect(view.queryByRole("tooltip")).toBeNull();
    hidden.mockReturnValue(false);
    await fireEvent(document, new Event("visibilitychange"));
    await fireEvent.mouseOver(anchor);
    await vi.advanceTimersByTimeAsync(1000);
    await tick();
    expect(view.getByRole("tooltip")).toBeInTheDocument();
    await fireEvent.pointerMove(document);
    view.unmount();
    await vi.advanceTimersByTimeAsync(1000);
    expect(view.queryByRole("tooltip")).toBeNull();
  } finally {
    anchor.remove();
  }
});

test("popover positions against focused anchor, ignores internal clicks and removes dismissal listeners", async () => {
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      unobserve() {}
      disconnect() {}
    },
  );
  const anchor = document.createElement("button");
  document.body.append(anchor);
  anchor.focus();
  vi.spyOn(anchor, "getBoundingClientRect").mockReturnValue(new DOMRect(10, 20, 160, 32));
  const onClose = vi.fn();
  const children = createRawSnippet(() => ({ render: () => "<p>Popover content</p>" }));
  const view = render(Popover, { children, onClose });
  try {
    expect(view.queryByRole("dialog")).toBeNull();
    await view.rerender({ open: true, matchWidth: true, arrow: true });
    await waitFor(() =>
      expect(view.getByRole("dialog")).toHaveStyle({ minWidth: "160px", position: "fixed" }),
    );
    await fireEvent.mouseDown(view.getByText("Popover content"));
    await fireEvent.mouseDown(anchor);
    await fireEvent.keyDown(document, { key: "Enter" });
    expect(onClose).not.toHaveBeenCalled();
    await fireEvent.mouseDown(document.body);
    expect(onClose).toHaveBeenCalledTimes(1);
    await fireEvent.keyDown(document, { key: "Escape" });
    expect(onClose).toHaveBeenCalledTimes(2);
    await view.rerender({ placement: "top", arrow: false, matchWidth: false });
    await tick();
    await view.rerender({ open: false });
    await fireEvent.keyDown(document, { key: "Escape" });
    expect(onClose).toHaveBeenCalledTimes(2);
    view.unmount();
  } finally {
    anchor.remove();
  }
});
