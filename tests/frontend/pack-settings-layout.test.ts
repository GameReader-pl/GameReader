import { beforeEach, expect, test, vi } from "vitest";
import { fireEvent, render, waitFor } from "@testing-library/svelte";
import { tick, createRawSnippet } from "svelte";
import Layout from "../../src/routes/library/[packId]/settings/+layout.svelte";
import { packOverridesStore } from "#lib/stores/pack-overrides.svelte.ts";
import { voicePackDetailsStore } from "#lib/stores/voice-pack-details.svelte.ts";
import { catalogItem } from "./catalog-fixture";
import { linuxCapabilities, usePlatform } from "./platform-fixture";
import { goto } from "$app/navigation";
vi.mock("$app/navigation", () => ({ goto: vi.fn() }));
vi.mock("$app/state", () => ({
  page: {
    params: { packId: "pack" },
    url: new URL("https://app.test/library/pack/settings/sound"),
  },
}));
beforeEach(() => {
  usePlatform();
  vi.spyOn(packOverridesStore, "load").mockResolvedValue();
  vi.spyOn(voicePackDetailsStore, "load").mockResolvedValue();
  vi.spyOn(packOverridesStore, "reset").mockResolvedValue();
  voicePackDetailsStore.item = null;
});
test("pack settings navigation follows installed capabilities, highlights active page and routes actions", async () => {
  const children = createRawSnippet(() => ({ render: () => "<p>Sound preferences</p>" }));
  const view = render(Layout, { children });
  await waitFor(() => expect(packOverridesStore.load).toHaveBeenCalledWith("pack"));
  expect(voicePackDetailsStore.load).toHaveBeenCalledWith("local:pack");
  const navigation = view.getByRole("navigation", { name: "Nawigacja: Ustawienia paczki" });
  expect(navigation).toHaveClass("w-(--player-sidebar-width)");
  expect(view.getAllByRole("link")).toHaveLength(1);
  expect(view.getByRole("link", { name: "Dźwięk" })).toHaveAttribute("aria-current", "page");
  voicePackDetailsStore.item = catalogItem({ has_preset: true, has_plugin: true });
  await tick();
  expect(view.getAllByRole("link")).toHaveLength(6);
  expect(view.getByRole("heading", { level: 1, name: "Dźwięk" })).toBeInTheDocument();
  expect(view.getByText("Test pack")).toBeInTheDocument();
  expect(view.getByText("Sound preferences")).toBeInTheDocument();
  expect(view.queryByRole("button", { name: "Edytuj regiony ROI" })).toBeNull();
  await fireEvent.click(view.getByRole("button", { name: "Paczka" }));
  expect(goto).toHaveBeenLastCalledWith("/session", { state: { voicePackId: "pack" } });
  await fireEvent.click(view.getByRole("button", { name: "Przywróć domyślne" }));
  expect(packOverridesStore.reset).toHaveBeenCalledWith("all");
  voicePackDetailsStore.item = catalogItem({ has_preset: false, has_plugin: true });
  await tick();
  expect(view.queryByRole("link", { name: "Regiony ROI" })).toBeNull();
  expect(view.getByRole("link", { name: "HOOK" })).toBeInTheDocument();
});

test("Linux hides the HOOK section while keeping OCR sections", async () => {
  usePlatform(linuxCapabilities());
  voicePackDetailsStore.item = catalogItem({ has_preset: true, has_plugin: true });
  const children = createRawSnippet(() => ({ render: () => "<p>Sound preferences</p>" }));
  const view = render(Layout, { children });
  await tick();
  expect(view.getByRole("link", { name: "Regiony ROI" })).toBeInTheDocument();
  expect(view.queryByRole("link", { name: "HOOK" })).toBeNull();
});
