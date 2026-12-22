import { beforeEach, expect, test, vi } from "vitest";
import { fireEvent, render } from "@testing-library/svelte";
import { tick } from "svelte";
import { commands, type PackSettingsView_Serialize } from "#lib/bindings.ts";
import { packOverridesStore } from "#lib/stores/pack-overrides.svelte.ts";
import PerformancePage from "../../src/routes/library/[packId]/settings/ocr-performance/+page.svelte";

const initial = () =>
  ({
    user: {},
    author: {},
    effective_ocr: { backoff_after_quiet_ticks: 12 },
    effective_sound: {},
  }) as PackSettingsView_Serialize;

beforeEach(async () => {
  vi.useFakeTimers();
  vi.spyOn(commands, "getPackSettingsView").mockImplementation(async () => initial());
  vi.spyOn(commands, "updatePackSettingsOverride").mockImplementation(async () => initial());
  vi.spyOn(commands, "resetPackOverrides").mockImplementation(async () => initial());
  await packOverridesStore.load("pack");
});

test("quiet-frame page previews the real slider before persisting on release", async () => {
  const view = render(PerformancePage);
  const slider = view.getAllByRole("slider")[0];
  const track = view.getAllByRole("presentation")[0];
  vi.spyOn(track, "getBoundingClientRect").mockReturnValue(new DOMRect(0, 0, 599, 5));
  await fireEvent.pointerDown(slider, { clientX: 29 });
  await fireEvent.pointerMove(window, { clientX: 59 });
  expect(view.getByText("60 klatek")).toBeInTheDocument();
  expect(slider).toHaveAttribute("aria-valuenow", "60");
  packOverridesStore.flush();
  await vi.advanceTimersByTimeAsync(1000);
  expect(commands.updatePackSettingsOverride).not.toHaveBeenCalled();
  await fireEvent.pointerUp(window);
  await vi.advanceTimersByTimeAsync(500);
  expect(commands.updatePackSettingsOverride).toHaveBeenCalledExactlyOnceWith("pack", {
    ocr: { backoff_after_quiet_ticks: 60 },
  });
});

test("performance switches hide dependent controls and queue the setting", async () => {
  const view = render(PerformancePage);
  expect(view.getAllByRole("slider")).toHaveLength(3);
  await fireEvent.click(view.getAllByRole("switch")[0]);
  expect(view.queryByText("Liczba cichych klatek")).not.toBeInTheDocument();
  expect(packOverridesStore.view?.user.ocr?.adaptive_capture).toBe(false);
  await fireEvent.click(view.getAllByRole("switch")[1]);
  expect(view.queryByRole("slider")).not.toBeInTheDocument();
  expect(packOverridesStore.view?.user.ocr?.hold_skip_detection).toBe(false);
  await packOverridesStore.reset("all");
});

test("performance page renders loading and failed requests", async () => {
  packOverridesStore.view = null;
  packOverridesStore.loading = true;
  const view = render(PerformancePage);
  expect(view.getByText("Ładowanie…")).toBeInTheDocument();
  packOverridesStore.loading = false;
  packOverridesStore.error = "offline";
  await tick();
  expect(view.getByText("offline")).toBeInTheDocument();
});
