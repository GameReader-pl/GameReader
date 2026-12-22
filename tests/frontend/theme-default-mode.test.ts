import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { waitFor } from "@testing-library/svelte";
import { DEFAULT_MODE, MODE_STORAGE_KEY, ensureDefaultMode } from "#lib/theme/default-mode.ts";

function memoryStorage(initial: Record<string, string> = {}) {
  const items = new Map(Object.entries(initial));
  return {
    getItem: (key: string) => items.get(key) ?? null,
    setItem: vi.fn((key: string, value: string) => void items.set(key, value)),
  };
}

test.each([
  ["nothing stored", undefined],
  ["the 'system' value mode-watcher writes on its own", "system"],
  ["an unknown value", "sepia"],
])("defaults to dark when %s", (_case, stored) => {
  const storage = memoryStorage(stored === undefined ? {} : { [MODE_STORAGE_KEY]: stored });
  ensureDefaultMode(storage);
  expect(storage.getItem(MODE_STORAGE_KEY)).toBe(DEFAULT_MODE);
});

test.each(["light", "dark"])("keeps the user's explicit %s choice", (choice) => {
  const storage = memoryStorage({ [MODE_STORAGE_KEY]: choice });
  ensureDefaultMode(storage);
  expect(storage.getItem(MODE_STORAGE_KEY)).toBe(choice);
  expect(storage.setItem).not.toHaveBeenCalled();
});

// End-to-end against the real library: a fresh mode-watcher module graph, an OS
// that prefers light, and the same import order as the root layout.
function stubSystemPrefersLight() {
  vi.stubGlobal(
    "matchMedia",
    vi.fn((query: string) => ({
      matches: query.includes("light"),
      media: query,
      addEventListener: vi.fn(),
      removeEventListener: vi.fn(),
      addListener: vi.fn(),
      removeListener: vi.fn(),
    })),
  );
}

async function mountModeWatcher() {
  // A fresh graph re-evaluates mode-watcher's module-level persisted state,
  // which is what overwrites the default on a real first launch. The renderer
  // comes from the same graph so both share one Svelte runtime.
  vi.resetModules();
  await import("#lib/theme/default-mode.ts");
  const { ModeWatcher } = await import("mode-watcher");
  const { render } = await import("@testing-library/svelte");
  return render(ModeWatcher, { props: { defaultMode: "dark" } });
}

beforeEach(() => {
  localStorage.clear();
  document.documentElement.className = "";
  stubSystemPrefersLight();
});

afterEach(() => {
  vi.unstubAllGlobals();
  localStorage.clear();
});

test("first launch is dark even when the OS prefers light", async () => {
  const view = await mountModeWatcher();
  await waitFor(() => expect(document.documentElement).toHaveClass("dark"));
  expect(localStorage.getItem(MODE_STORAGE_KEY)).toBe("dark");
  view.unmount();
});

test("an install that stored mode-watcher's 'system' value is moved to dark", async () => {
  localStorage.setItem(MODE_STORAGE_KEY, "system");
  const view = await mountModeWatcher();
  await waitFor(() => expect(document.documentElement).toHaveClass("dark"));
  view.unmount();
});

test("a user who switched to light stays light", async () => {
  localStorage.setItem(MODE_STORAGE_KEY, "light");
  const view = await mountModeWatcher();
  await waitFor(() => expect(localStorage.getItem(MODE_STORAGE_KEY)).toBe("light"));
  expect(document.documentElement).not.toHaveClass("dark");
  view.unmount();
});
