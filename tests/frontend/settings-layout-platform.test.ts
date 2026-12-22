import { beforeEach, expect, test, vi } from "vitest";
import { render } from "@testing-library/svelte";
import { createRawSnippet, tick } from "svelte";
import Layout from "../../src/routes/settings/+layout.svelte";
import { linuxCapabilities, usePlatform, windowsCapabilities } from "./platform-fixture";

vi.mock("$app/navigation", () => ({ onNavigate: vi.fn() }));
vi.mock("$app/state", () => ({
  page: { url: new URL("https://app.test/settings/sound") },
}));

beforeEach(() => {
  usePlatform(linuxCapabilities());
});

test("settings navigation hides the overlay section when the platform cannot present it", async () => {
  const children = createRawSnippet(() => ({ render: () => "<p>Page body</p>" }));
  const view = render(Layout, { children });

  expect(view.getByRole("link", { name: "Dźwięk" })).toBeInTheDocument();
  expect(view.queryByRole("link", { name: "Nakładka" })).toBeNull();

  usePlatform(windowsCapabilities());
  await tick();
  expect(view.getByRole("link", { name: "Nakładka" })).toBeInTheDocument();
});
