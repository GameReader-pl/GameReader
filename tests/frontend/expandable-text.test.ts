import { fireEvent, render } from "@testing-library/svelte";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import ExpandableText from "#lib/components/library/expandable-text.svelte";

const LINE_HEIGHT = 20;
let lines = 1;
let resize: () => void = () => {};

// jsdom has no layout: the text's height is stated in lines instead.
beforeEach(() => {
  vi.stubGlobal(
    "ResizeObserver",
    class {
      constructor(callback: () => void) {
        resize = callback;
      }
      observe() {}
      disconnect() {}
    },
  );
  vi.spyOn(Element.prototype, "scrollHeight", "get").mockImplementation(() => lines * LINE_HEIGHT);
  const computed = window.getComputedStyle.bind(window);
  vi.spyOn(window, "getComputedStyle").mockImplementation((element, pseudo) => {
    const style = computed(element, pseudo);
    Object.defineProperty(style, "lineHeight", { value: `${LINE_HEIGHT}px`, configurable: true });
    return style;
  });
});

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

test("a text of up to four lines is shown whole without a toggle", () => {
  lines = 4;
  const view = render(ExpandableText, { text: "Opis" });

  expect(view.getByText("Opis")).not.toHaveClass("line-clamp-3");
  expect(view.queryByRole("button")).not.toBeInTheDocument();
});

test("a long text expands and collapses", async () => {
  lines = 5;
  const view = render(ExpandableText, { text: "Opis" });
  const toggle = await view.findByRole("button", { name: "Pokaż więcej" });

  expect(view.getByText("Opis")).toHaveClass("line-clamp-3");
  expect(toggle).toHaveAttribute("aria-expanded", "false");

  await fireEvent.click(toggle);
  expect(view.getByText("Opis")).not.toHaveClass("line-clamp-3");
  expect(view.getByRole("button", { name: "Pokaż mniej" })).toHaveAttribute(
    "aria-expanded",
    "true",
  );

  await fireEvent.click(toggle);
  expect(view.getByText("Opis")).toHaveClass("line-clamp-3");
});

test("the toggle follows the available width", async () => {
  lines = 3;
  const view = render(ExpandableText, { text: "Opis" });
  expect(view.queryByRole("button")).not.toBeInTheDocument();

  lines = 6;
  resize();
  expect(await view.findByRole("button", { name: "Pokaż więcej" })).toBeInTheDocument();

  lines = 3;
  resize();
  await vi.waitFor(() => expect(view.queryByRole("button")).not.toBeInTheDocument());
});
