import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { fireEvent, render } from "@testing-library/svelte";
import Layout from "../../src/routes/library/+layout.svelte";
import { discoverStore as library, myLibraryStore as mine } from "#lib/stores/library.svelte.ts";
import { repositoriesStore as repositories } from "#lib/stores/repositories.svelte.ts";
import { commands } from "#lib/bindings.ts";
const pageState = vi.hoisted(() => ({ url: new URL("https://app.test/library/available") }));
vi.mock("$app/state", () => ({ page: pageState }));
beforeEach(() => {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout", "performance"] });
  pageState.url = new URL("https://app.test/library/available");
  vi.spyOn(Element.prototype, "getBoundingClientRect").mockReturnValue(
    new DOMRect(10, 20, 160, 36),
  );
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      disconnect() {}
    },
  );
  for (const store of [library, mine]) {
    store.search = "";
    store.sort = "newest";
    store.repositoryIds.clear();
    store.error = null;
    vi.spyOn(store, "startProgressListener").mockResolvedValue();
    vi.spyOn(store, "stopProgressListener").mockImplementation(() => {});
    vi.spyOn(store, "resetAndQuery").mockResolvedValue();
  }
  repositories.items = [
    { id: "repo", name: "Repository", url: "https://example.com", enabled: true },
    { id: "off", name: "Paused", url: "https://paused.example", enabled: false },
  ] as never;
  vi.spyOn(repositories, "load").mockResolvedValue();
});
afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});
test("sorting menu preserves search and source filters and refreshes the feed", async () => {
  const view = render(Layout);
  library.search = "game";
  library.repositoryIds.add("repo");
  await vi.advanceTimersByTimeAsync(250);
  vi.mocked(library.resetAndQuery).mockClear();
  const trigger = view.getByRole("button", { name: "Sortowanie biblioteki" });
  expect(trigger).toHaveTextContent("Od najnowszych");
  await fireEvent.click(trigger);
  await fireEvent.click(view.getByRole("menuitemradio", { name: "Alfabetycznie A-Z" }));
  await vi.advanceTimersByTimeAsync(250);
  expect(library.sort).toBe("alphabetical");
  expect(library.search).toBe("game");
  expect([...library.repositoryIds]).toEqual(["repo"]);
  expect(library.resetAndQuery).toHaveBeenCalledOnce();
  await fireEvent.click(trigger);
  await fireEvent.click(view.getByRole("menuitemradio", { name: "Od najnowszych" }));
  await vi.advanceTimersByTimeAsync(250);
  expect(library.sort).toBe("newest");
  expect(library.resetAndQuery).toHaveBeenCalledTimes(2);
  expect(mine.resetAndQuery).not.toHaveBeenCalled();
});
test("library search debounces requests and source menu closes after selecting a repository", async () => {
  const view = render(Layout);
  const input = view.getByPlaceholderText("Szukaj voicepacków…");
  vi.mocked(library.resetAndQuery).mockClear();
  await fireEvent.input(input, { target: { value: "ga" } });
  await vi.advanceTimersByTimeAsync(100);
  await fireEvent.input(input, { target: { value: "game" } });
  await vi.advanceTimersByTimeAsync(249);
  expect(library.resetAndQuery).not.toHaveBeenCalled();
  await vi.advanceTimersByTimeAsync(1);
  expect(library.resetAndQuery).toHaveBeenCalledOnce();
  const trigger = view.getByRole("button", { name: "Wszystkie źródła" });
  expect(trigger.getBoundingClientRect().width).toBe(160);
  await fireEvent.click(trigger);
  await vi.advanceTimersByTimeAsync(1);
  expect(view.queryByRole("menuitemradio", { name: "Paused" })).not.toBeInTheDocument();
  await fireEvent.click(view.getByRole("menuitemradio", { name: "Repository" }));
  expect([...library.repositoryIds]).toEqual(["repo"]);
  expect(view.queryByRole("menu")).not.toBeInTheDocument();
  await fireEvent.click(view.getByRole("button", { name: "Repository" }));
  await fireEvent.keyDown(view.getByRole("menuitemradio", { name: "Wszystkie źródła" }), {
    key: "Enter",
  });
  expect(library.repositoryIds.size).toBe(0);
  expect(view.queryByRole("button", { name: /Importuj/ })).not.toBeInTheDocument();
  view.unmount();
  expect(library.stopProgressListener).not.toHaveBeenCalled();
  expect(mine.stopProgressListener).not.toHaveBeenCalled();
});

test("an installed voicepack's settings page shows no catalog toolbar", async () => {
  pageState.url = new URL("https://app.test/library/pack/settings/sound");
  const view = render(Layout);
  expect(view.queryByPlaceholderText("Szukaj voicepacków…")).not.toBeInTheDocument();
  expect(view.queryByRole("button", { name: /Importuj/ })).not.toBeInTheDocument();
  expect(view.queryByRole("button", { name: "Odśwież bibliotekę" })).not.toBeInTheDocument();
  view.unmount();
});

test("the icon refreshes the catalog through the shared repository cooldown", async () => {
  const refresh = vi.spyOn(commands, "refreshAllRepositories").mockResolvedValue(null);
  const refreshSource = vi.spyOn(commands, "refreshRepository").mockResolvedValue(null);
  const view = render(Layout);
  vi.mocked(library.resetAndQuery).mockClear();
  const button = view.getByRole("button", { name: "Odśwież bibliotekę" });
  expect(button).toBeEnabled();
  expect(button).toHaveTextContent("");
  expect(view.queryByText("0/0")).not.toBeInTheDocument();

  await fireEvent.click(button);
  await vi.advanceTimersByTimeAsync(0);
  expect(refresh).toHaveBeenCalledOnce();
  expect(library.resetAndQuery).toHaveBeenCalledOnce();
  expect(button).toBeDisabled();
  expect(button).toHaveAccessibleDescription("Odśwież za 10 s");
  await repositories.refresh("repo");
  expect(refreshSource).not.toHaveBeenCalled();

  await vi.advanceTimersByTimeAsync(10_000);
  expect(button).toBeEnabled();
  await repositories.refresh("repo");
  expect(refreshSource).toHaveBeenCalledOnce();
  expect(button).toBeDisabled();
  await vi.advanceTimersByTimeAsync(10_000);
});

test("clearing a pending search requests the unfiltered catalog once", async () => {
  const view = render(Layout);
  const input = view.getByPlaceholderText("Szukaj voicepacków…");
  vi.mocked(library.resetAndQuery).mockClear();
  await fireEvent.input(input, { target: { value: "game" } });
  await vi.advanceTimersByTimeAsync(100);
  library.resetFilters();
  await vi.advanceTimersByTimeAsync(300);
  expect(input).toHaveValue("");
  expect(library.resetAndQuery).toHaveBeenCalledOnce();
});
