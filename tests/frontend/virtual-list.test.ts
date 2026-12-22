import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { fireEvent, render, waitFor } from "@testing-library/svelte";
import Fixture from "./fixtures/virtual-list.svelte";

type JumpList = { scrollToIndex(index: number): void };

beforeEach(() => {
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      disconnect() {}
    },
  );
  // jsdom does no layout: give the viewport a real measured height.
  vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockReturnValue(400);
});
afterEach(() => vi.unstubAllGlobals());

function items(count: number): string[] {
  return Array.from({ length: count }, (_, i) => `item-${i}`);
}

async function renderList(count: number, rowHeight = 40) {
  const registered: (JumpList | null)[] = [];
  const view = render(Fixture, {
    items: items(count),
    rowHeight,
    register: (list: JumpList | null) => registered.push(list),
  });
  const viewport = view.container.querySelector(".overflow-y-auto") as HTMLElement;
  expect(viewport).not.toBeNull();
  // `bind:this` lands in a deferred effect, so the registration may arrive
  // a flush after mount.
  const list = await waitFor(() => {
    const instance = registered.filter(Boolean).at(-1);
    expect(instance).toBeDefined();
    return instance as JumpList;
  });
  return { view, viewport, list };
}

test("renders only the visible window plus overscan, not every item", async () => {
  const { view } = await renderList(200);
  expect(view.container.textContent).toContain("0: item-0");
  expect(view.container.textContent).not.toContain("item-150");
  // 400px viewport at 40px rows + 6 overscan rows on each side.
  expect(view.container.querySelectorAll(".h-full").length).toBeLessThanOrEqual(22);
});

test("scrollToIndex moves the viewport and the window onto the requested row", async () => {
  const { view, viewport, list } = await renderList(200);
  list.scrollToIndex(100);
  expect(viewport.scrollTop).toBe(100 * 40);
  await fireEvent.scroll(viewport);
  expect(view.container.textContent).toContain("100: item-100");
  expect(view.container.textContent).not.toContain("0: item-0");
});

test("scrollToIndex clamps out-of-range requests and no-ops on empty lists", async () => {
  const { viewport, list } = await renderList(50);
  list.scrollToIndex(9999);
  expect(viewport.scrollTop).toBe(49 * 40);
  list.scrollToIndex(-5);
  expect(viewport.scrollTop).toBe(0);

  const { viewport: emptyViewport, list: emptyList } = await renderList(0);
  emptyList.scrollToIndex(3);
  expect(emptyViewport.scrollTop).toBe(0);
});

/**
 * Regression: the spacer used to be an in-flow block whose height was
 * `items.length * rowHeight`. `overflow-y-auto` only creates a scroll
 * container when its own height is definite; with an in-flow child that tall,
 * an auto-height viewport resolves to the full list length instead, and
 * `min-height: min-content` ancestors inherit it — the pack studio's stage
 * grew to ~9.2M px for a 200k-entry pack, the studio body became the scroller,
 * and the list rendered one `window.innerHeight`-clamped window (~34 rows) at
 * the top of the void. The spacer must therefore stay out of flow, and the
 * viewport must be its containing block.
 */
test("keeps the full-length spacer out of flow so it cannot stretch the viewport", async () => {
  const { view } = await renderList(200);
  const viewport = view.container.querySelector(".overflow-y-auto") as HTMLElement;
  const spacer = viewport.firstElementChild as HTMLElement;
  expect(spacer).not.toBeNull();
  // jsdom loads no stylesheet, so assert the classes that carry the invariant:
  // `relative` makes the viewport the spacer's containing block, `absolute`
  // takes the spacer out of flow.
  expect(viewport.classList.contains("relative")).toBe(true);
  expect(spacer.classList.contains("absolute")).toBe(true);
  // The scroll range is still the entire list, not only the rendered window.
  expect(spacer.style.height).toBe(`${200 * 40}px`);
});
