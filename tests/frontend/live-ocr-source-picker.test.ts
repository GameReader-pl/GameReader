import { expect, test, vi } from "vitest";
import { render } from "@testing-library/svelte";
import SourcePicker from "#lib/components/live-ocr/live-ocr-source-picker.svelte";
import { commands } from "#lib/bindings.ts";

test("the monitor source starts on the system's main display, not the first listed", async () => {
  vi.spyOn(commands, "listWindows").mockResolvedValue([]);
  vi.spyOn(commands, "listMonitors").mockResolvedValue([
    { id: 7, name: "Side", width: 1280, height: 1024, is_primary: false },
    { id: 9, name: "Main", width: 2560, height: 1440, is_primary: true },
  ]);
  const onTargetChange = vi.fn();
  const view = render(SourcePicker, { onTargetChange });
  expect(await view.findByRole("button", { name: "Monitor 2 (główny)" })).toBeInTheDocument();
  expect(onTargetChange).toHaveBeenLastCalledWith({ kind: "monitor", id: 9 });
});

test("without a main display flag the first monitor is used", async () => {
  vi.spyOn(commands, "listWindows").mockResolvedValue([]);
  vi.spyOn(commands, "listMonitors").mockResolvedValue([
    { id: 3, name: "A", width: 1920, height: 1080, is_primary: false },
    { id: 4, name: "B", width: 1920, height: 1080, is_primary: false },
  ]);
  const onTargetChange = vi.fn();
  const view = render(SourcePicker, { onTargetChange });
  expect(await view.findByRole("button", { name: "Monitor 1" })).toBeInTheDocument();
  expect(onTargetChange).toHaveBeenLastCalledWith({ kind: "monitor", id: 3 });
});
