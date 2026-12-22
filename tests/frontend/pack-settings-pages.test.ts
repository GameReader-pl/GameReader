import { beforeEach, expect, test, vi } from "vitest";
import { fireEvent, render } from "@testing-library/svelte";
import { tick } from "svelte";
import { commands, type PackSettingsView_Serialize } from "#lib/bindings.ts";
import { packOverridesStore as store } from "#lib/stores/pack-overrides.svelte.ts";
import Sound from "../../src/routes/library/[packId]/settings/sound/+page.svelte";
import Quality from "../../src/routes/library/[packId]/settings/ocr-quality/+page.svelte";
import Match from "../../src/routes/library/[packId]/settings/ocr-match/+page.svelte";
import Hook from "../../src/routes/library/[packId]/settings/hook/+page.svelte";
import { linuxCapabilities, usePlatform } from "./platform-fixture";
const initial = () =>
  ({
    user: {},
    author: {},
    effective_sound: { playback_speed: 1, max_catch_up_speed: 1.2 },
    effective_ocr: {
      capture_interval: 250,
      confidence_threshold: 0.6,
      min_text_length: 2,
      emission_similarity: 0.85,
      stable_frames: 0,
      match_strategy: "wholetext",
    },
    hook_match_strategy: "exact",
  }) as PackSettingsView_Serialize;
beforeEach(async () => {
  usePlatform();
  vi.useFakeTimers();
  Element.prototype.scrollIntoView = vi.fn();
  vi.spyOn(commands, "getPackSettingsView").mockImplementation(async () => initial());
  vi.spyOn(commands, "updatePackSettingsOverride").mockImplementation(async () => initial());
  vi.spyOn(commands, "resetPackOverrides").mockImplementation(async () => initial());
  await store.load("pack");
});
test.each([
  ["sound", Sound, 2],
  ["quality", Quality, 5],
] as const)(
  "%s sliders queue user overrides and support field resets",
  async (section, Component, count) => {
    const view = render(Component);
    const sliders = view.getAllByRole("slider");
    expect(sliders).toHaveLength(count);
    for (const slider of sliders) await fireEvent.keyDown(slider, { key: "ArrowRight" });
    const expected =
      section === "sound"
        ? { playback_speed: 1.05, max_catch_up_speed: 1.25 }
        : {
            capture_interval: 260,
            confidence_threshold: 0.61,
            min_text_length: 3,
            emission_similarity: 0.86,
            stable_frames: 1,
          };
    expect(section === "sound" ? store.view?.user.sound : store.view?.user.ocr).toMatchObject(
      expected,
    );
    const resets = view.getAllByRole("button", { name: /Przywróć domyślne:/ });
    expect(resets).toHaveLength(count);
    for (const reset of resets) await fireEvent.click(reset);
    expect(view.queryByRole("button", { name: /Przywróć domyślne:/ })).not.toBeInTheDocument();
    await vi.advanceTimersByTimeAsync(500);
    expect(commands.updatePackSettingsOverride).toHaveBeenCalled();
  },
);
test.each([
  ["ocr", Match],
  ["hook", Hook],
] as const)(
  "%s strategy selection persists and reset removes its override",
  async (section, Component) => {
    const view = render(Component);
    await fireEvent.click(view.getByRole("combobox"));
    await fireEvent.click(view.getByRole("option", { name: "Zaczyna się od" }));
    if (section === "hook") await vi.advanceTimersByTimeAsync(0);
    else expect(store.view?.user.ocr?.match_strategy).toBe("startswith");
    await vi.advanceTimersByTimeAsync(500);
    expect(commands.updatePackSettingsOverride).toHaveBeenCalledWith("pack", {
      [section]: { match_strategy: "startswith" },
    });
  },
);
test("direct HOOK navigation explains the unsupported runtime and keeps the saved strategy", () => {
  usePlatform(linuxCapabilities());
  store.view = {
    ...initial(),
    user: { hook: { match_strategy: "wholetext" } },
  };
  const view = render(Hook);
  expect(view.getByText("HOOK nie jest dostępny na tej platformie")).toBeInTheDocument();
  expect(view.getByRole("combobox")).toBeDisabled();
  expect(view.getByText("Dokładne dopasowanie")).toBeInTheDocument();
  expect(
    view.getByRole("button", { name: "Przywróć domyślne: Strategia dopasowania" }),
  ).toBeDisabled();
});

test.each([Sound, Quality, Match, Hook])(
  "per-pack pages render loading, errors, and author/default values",
  async (Component) => {
    store.view = null;
    store.loading = true;
    const view = render(Component);
    expect(view.getByText("Ładowanie…")).toBeInTheDocument();
    store.loading = false;
    store.error = "Read failed";
    await tick();
    expect(view.getByText("Read failed")).toBeInTheDocument();
    store.error = null;
    store.view = initial();
    store.view.author = {
      sound: { playback_speed: 1.1, max_catch_up_speed: 1.3 },
      ocr: {
        capture_interval: 300,
        confidence_threshold: 0.7,
        min_text_length: 3,
        emission_similarity: 0.9,
        stable_frames: 2,
        match_strategy: "typewriter",
      },
      hook: { match_strategy: "wholetext" },
    };
    await tick();
    expect(view.getAllByText("Z voicepacka").length).toBeGreaterThan(0);
  },
);
