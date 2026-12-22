import { beforeEach, expect, test, vi } from "vitest";
import { fireEvent, render } from "@testing-library/svelte";
import Select from "./fixtures/select.svelte";

beforeEach(() => {
  Element.prototype.scrollIntoView = vi.fn();
});

test("single select opens, marks selection, skips disabled options and closes on selection", async () => {
  const changed = vi.fn();
  const view = render(Select, { value: "pl", onValueChange: changed });
  const trigger = view.getByRole("combobox");
  vi.spyOn(trigger, "getBoundingClientRect").mockReturnValue(new DOMRect(10, 20, 100, 30));
  expect(trigger).toHaveAttribute("aria-expanded", "false");
  await fireEvent.click(trigger);
  expect(trigger).toHaveAttribute("aria-expanded", "true");
  const list = view.getByRole("listbox");
  expect(list.style.top).toBe("54px");
  expect(view.getByRole("option", { name: "Polish" })).toHaveAttribute("aria-selected", "true");
  await fireEvent.click(view.getByRole("option", { name: "Unavailable" }));
  expect(changed).not.toHaveBeenCalled();
  await fireEvent.mouseEnter(view.getByRole("option", { name: "English" }));
  await fireEvent.click(view.getByRole("option", { name: "English" }));
  expect(changed).toHaveBeenCalledExactlyOnceWith("en");
  expect(view.queryByRole("listbox")).not.toBeInTheDocument();
});

test.each([
  ["End", "en"],
  ["Home", "pl"],
  ["ArrowUp", "en"],
  ["e", "en"],
])("select keyboard %s chooses %s", async (key, expected) => {
  const changed = vi.fn();
  const view = render(Select, { onValueChange: changed });
  await fireEvent.click(view.getByRole("combobox"));
  const list = view.getByRole("listbox");
  await fireEvent.keyDown(list, { key });
  await fireEvent.keyDown(list, { key: "Enter" });
  expect(changed).toHaveBeenLastCalledWith(expected);
});

test("multiple select toggles values without closing", async () => {
  const changed = vi.fn();
  const view = render(Select, { type: "multiple", value: ["pl"], onValueChange: changed });
  await fireEvent.click(view.getByRole("combobox"));
  await fireEvent.click(view.getByRole("option", { name: "English" }));
  expect(changed).toHaveBeenLastCalledWith(["pl", "en"]);
  expect(view.getByRole("listbox")).toBeInTheDocument();
  await fireEvent.click(view.getByRole("option", { name: "Polish" }));
  expect(changed).toHaveBeenLastCalledWith(["en"]);
  await fireEvent.keyDown(view.getByRole("listbox"), { key: "Escape" });
  expect(view.queryByRole("listbox")).not.toBeInTheDocument();
  expect(view.getByRole("combobox")).toHaveFocus();
});

test("outside click and Tab dismiss the popup without selecting", async () => {
  const changed = vi.fn();
  const view = render(Select, { onValueChange: changed });
  await fireEvent.click(view.getByRole("combobox"));
  await fireEvent.mouseDown(document.body);
  expect(view.queryByRole("listbox")).not.toBeInTheDocument();
  await fireEvent.click(view.getByRole("combobox"));
  await fireEvent.keyDown(view.getByRole("listbox"), { key: "Tab" });
  expect(view.queryByRole("listbox")).not.toBeInTheDocument();
  expect(changed).not.toHaveBeenCalled();
});

test.each(["ArrowDown", "ArrowUp", "Enter", " "])(
  "select trigger opens with %s and ignores unrelated keys",
  async (key) => {
    const changed = vi.fn();
    const view = render(Select, { onValueChange: changed });
    const trigger = view.getByRole("combobox");
    await fireEvent.keyDown(trigger, { key: "F2" });
    expect(view.queryByRole("listbox")).toBeNull();
    await fireEvent.keyDown(trigger, { key });
    expect(view.getByRole("listbox")).toBeInTheDocument();
    await fireEvent.keyDown(view.getByRole("listbox"), { key: "ArrowDown" });
    await fireEvent.keyDown(view.getByRole("listbox"), { key: " " });
    expect(changed).toHaveBeenCalledOnce();
    expect(view.queryByRole("listbox")).toBeNull();
  },
);
