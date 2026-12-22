import { beforeEach, expect, test, vi } from "vitest";
import { deferred } from "./deferred";
import type { Repository } from "#lib/bindings.ts";

async function setup() {
  const { commands, events } = await import("#lib/bindings.ts");
  const { repositoriesStore: store, describeRepoError } = await import(
    "#lib/stores/repositories.svelte.ts"
  );
  vi.spyOn(commands, "listRepositories").mockResolvedValue([]);
  vi.spyOn(commands, "refreshRepository").mockResolvedValue(null);
  vi.spyOn(commands, "refreshAllRepositories").mockResolvedValue(null);
  return { store, commands, events, describeRepoError };
}

beforeEach(() => {
  vi.resetModules();
  vi.useFakeTimers();
});

test("single and all refreshes share the cooldown, even after failure", async () => {
  const { store, commands } = await setup();
  expect(store.canRefresh).toBe(true);
  await store.refresh("one");
  await store.refresh("two");
  await store.refreshAll();
  expect(commands.refreshRepository).toHaveBeenCalledExactlyOnceWith("one");
  expect(commands.refreshAllRepositories).not.toHaveBeenCalled();
  expect(store.refreshCooldownSeconds).toBe(10);
  vi.advanceTimersByTime(9000);
  expect(store.refreshCooldownSeconds).toBe(1);
  vi.advanceTimersByTime(1000);
  vi.mocked(commands.refreshAllRepositories).mockRejectedValue(new Error("offline"));
  await store.refreshAll();
  expect(store.error).toContain("offline");
  expect(store.busy).toBe(false);
  await store.refreshAll();
  expect(commands.refreshAllRepositories).toHaveBeenCalledTimes(1);
  vi.advanceTimersByTime(10_000);
  await store.refresh("retry");
  expect(commands.refreshRepository).toHaveBeenLastCalledWith("retry");
});

test("a slow refresh blocks another request after the cooldown expires", async () => {
  const { store, commands } = await setup();
  const pending = deferred<null>();
  vi.mocked(commands.refreshRepository).mockReturnValue(pending.promise);
  const first = store.refresh("one");
  vi.advanceTimersByTime(10_000);
  expect(store.refreshCooldownSeconds).toBe(0);
  expect(store.canRefresh).toBe(false);
  await store.refreshAll();
  expect(commands.refreshAllRepositories).not.toHaveBeenCalled();
  pending.resolve(null);
  await first;
  expect(store.canRefresh).toBe(true);
  await store.refreshAll();
  expect(commands.refreshAllRepositories).toHaveBeenCalledOnce();
});

test("adding and removing reload the list and expose failures", async () => {
  const { store, commands } = await setup();
  const repository = { id: "one", name: "Main" } as Repository;
  vi.mocked(commands.listRepositories).mockResolvedValue([repository]);
  const add = vi.spyOn(commands, "addRepository").mockResolvedValue(repository);
  const remove = vi.spyOn(commands, "removeRepository").mockResolvedValue(null);
  expect(await store.add("Main", "https://example.com")).toBe(true);
  expect(add).toHaveBeenCalledExactlyOnceWith("Main", "https://example.com");
  expect(store.items).toEqual([repository]);
  expect(store.busy).toBe(false);
  await store.remove("one");
  expect(remove).toHaveBeenCalledExactlyOnceWith("one");
  add.mockRejectedValue("invalid repository URL");
  expect(await store.add("Bad", "http://example.com")).toBe(false);
  expect(store.error).toContain("https://");
  remove.mockRejectedValue(new Error("disk"));
  await store.remove("one");
  expect(store.error).toContain("disk");
  vi.mocked(commands.listRepositories).mockRejectedValue("load failed");
  await store.load();
  expect(store.error).toBe("load failed");
  expect(store.loading).toBe(false);
});

test("background refresh listener subscribes once and cleans up", async () => {
  const { store, commands, events } = await setup();
  const unlisten = vi.fn();
  const listen = vi.spyOn(events.repositoryRefreshed, "listen").mockResolvedValue(unlisten);
  await store.startListener();
  await store.startListener();
  expect(listen).toHaveBeenCalledOnce();
  listen.mock.calls[0][0]({ payload: {} } as never);
  await Promise.resolve();
  expect(commands.listRepositories).toHaveBeenCalledOnce();
  store.stopListener();
  store.stopListener();
  expect(unlisten).toHaveBeenCalledOnce();
});

test("repository error translations preserve unknown diagnostics", async () => {
  const { describeRepoError } = await setup();
  for (const message of [
    "repository with URL exists",
    "invalid repository URL",
    "repository name must be set",
    "repository request failed",
  ]) {
    expect(describeRepoError(message)).not.toBe(message);
  }
  expect(describeRepoError("unknown")).toBe("unknown");
});

test("typed built-in mutation errors are translated instead of leaking [object Object]", async () => {
  const { store, commands, describeRepoError } = await setup();
  const builtIn = {
    code: "built_in",
    message: "the built-in GameReader Official repository cannot be disabled, removed, or edited",
  };
  const translated = describeRepoError(builtIn);
  expect(translated).toContain("wbudowane");
  expect(translated).not.toContain("[object Object]");
  // Legacy string and unknown object diagnostics keep their previous display.
  expect(describeRepoError("repository with URL exists")).not.toBe("repository with URL exists");
  expect(describeRepoError({ other: true })).toBe("[object Object]");

  const remove = vi.spyOn(commands, "removeRepository").mockRejectedValue(builtIn);
  await store.remove("official");
  expect(remove).toHaveBeenCalledWith("official");
  expect(store.error).toBe(translated);

  store.error = null;
  const setEnabled = vi.spyOn(commands, "setRepositoryEnabled").mockRejectedValue(builtIn);
  await store.setEnabled("official", false);
  expect(setEnabled).toHaveBeenCalledWith("official", false);
  expect(store.error).toBe(translated);
});

test("enabling reloads the list and reports failures", async () => {
  const { store, commands } = await setup();
  const repository = { id: "one", name: "Main", enabled: false } as Repository;
  vi.mocked(commands.listRepositories).mockResolvedValue([repository]);
  const setEnabled = vi.spyOn(commands, "setRepositoryEnabled").mockResolvedValue(null);
  await store.setEnabled("one", false);
  expect(setEnabled).toHaveBeenCalledExactlyOnceWith("one", false);
  expect(store.items).toEqual([repository]);
  expect(store.error).toBeNull();
  setEnabled.mockRejectedValue(new Error("missing"));
  await store.setEnabled("one", true);
  expect(store.error).toContain("missing");
});
