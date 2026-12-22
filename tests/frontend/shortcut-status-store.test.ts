import { beforeEach, expect, test, vi } from "vitest";
import type { ShortcutStatus } from "#lib/bindings.ts";
import { deferred } from "./deferred";
import {
  allRegisteredShortcutStatus,
  shortcutBinding,
  shortcutStatus,
} from "./shortcut-status-fixture";

beforeEach(() => {
  vi.resetModules();
});

async function setup() {
  const { commands, events } = await import("#lib/bindings.ts");
  const { shortcutStatusStore: store } = await import("#lib/stores/shortcut-status.svelte.ts");
  const unlisten = vi.fn();
  const listen = vi.spyOn(events.shortcutsStatusChanged, "listen").mockResolvedValue(unlisten);
  const get = vi
    .spyOn(commands, "getShortcutStatus")
    .mockResolvedValue(allRegisteredShortcutStatus());
  const retry = vi.spyOn(commands, "retryShortcutRegistration").mockResolvedValue(null);
  return { commands, events, store, listen, unlisten, get, retry };
}

test("hydrates one listener and applies complete event snapshots", async () => {
  const { store, listen, unlisten, get, events } = await setup();

  await store.hydrate();
  expect(listen).toHaveBeenCalledOnce();
  expect(get).toHaveBeenCalledOnce();
  expect(store.status?.state).toBe("active");

  await store.hydrate();
  expect(listen).toHaveBeenCalledOnce();
  expect(get).toHaveBeenCalledTimes(2);

  const pending = shortcutStatus(
    [shortcutBinding("VolumeUp", "PageUp", "pending", { reason: "waiting" })],
    { backend: "portal", state: "pending", reason: "waiting for the desktop portal" },
  );
  vi.mocked(events.shortcutsStatusChanged.listen).mock.calls[0][0]({
    payload: pending,
  } as never);
  expect(store.status).toEqual(pending);

  store.dispose();
  expect(unlisten).toHaveBeenCalledOnce();
  expect(store.status).toBeNull();
});

test("a failed snapshot keeps the last status but never hides the error", async () => {
  const { store, get } = await setup();

  await store.hydrate();
  expect(store.status?.state).toBe("active");

  get.mockRejectedValueOnce("portal service unavailable");
  await store.refresh();
  expect(store.status?.state).toBe("active");
  expect(store.error).toBe("portal service unavailable");
  expect(store.loading).toBe(false);

  get.mockResolvedValueOnce(
    shortcutStatus([shortcutBinding("VolumeUp", "PageUp", "failed", { reason: "denied" })], {
      backend: "portal",
      state: "failed",
      reason: "denied",
    }),
  );
  await store.refresh();
  expect(store.error).toBeNull();
  expect(store.status?.state).toBe("failed");
});

test("a stale snapshot cannot overwrite a newer status event", async () => {
  const { store, get, events } = await setup();
  const snapshot = deferred<ShortcutStatus>();
  get.mockReturnValueOnce(snapshot.promise);

  const hydrating = store.hydrate();
  await vi.waitFor(() => expect(get).toHaveBeenCalledOnce());

  const pending = shortcutStatus([shortcutBinding("VolumeUp", "PageUp", "pending")], {
    backend: "portal",
    state: "pending",
    reason: "waiting",
  });
  vi.mocked(events.shortcutsStatusChanged.listen).mock.calls[0][0]({
    payload: pending,
  } as never);
  snapshot.resolve(
    shortcutStatus([shortcutBinding("VolumeUp", "PageUp", "registered")], {
      state: "active",
    }),
  );
  await hydrating;

  expect(store.status).toEqual(pending);
});

test("retry re-registers, refreshes and surfaces command failures", async () => {
  const { store, get, retry } = await setup();
  await store.hydrate();

  const pending = shortcutStatus([shortcutBinding("VolumeUp", "PageUp", "pending")], {
    backend: "portal",
    state: "pending",
    reason: "waiting",
  });
  get.mockResolvedValueOnce(pending);
  await store.retryRegistration();
  expect(retry).toHaveBeenCalledOnce();
  expect(store.status).toEqual(pending);
  expect(store.retryError).toBeNull();

  retry.mockRejectedValueOnce("database unavailable");
  await store.retryRegistration();
  expect(store.retryError).toBe("database unavailable");
  expect(store.retrying).toBe(false);
});

test("a status event clears a previous read error", async () => {
  const { store, get, events } = await setup();
  await store.hydrate();
  get.mockRejectedValueOnce("portal service unavailable");
  await store.refresh();
  expect(store.error).toBe("portal service unavailable");

  const pending = shortcutStatus([shortcutBinding("VolumeUp", "PageUp", "pending")], {
    backend: "portal",
    state: "pending",
    reason: "waiting",
  });
  vi.mocked(events.shortcutsStatusChanged.listen).mock.calls[0][0]({
    payload: pending,
  } as never);
  expect(store.status).toEqual(pending);
  expect(store.error).toBeNull();
});

test("refresh before hydrate is a no-op", async () => {
  const { store, get, listen } = await setup();
  await store.refresh();
  expect(get).not.toHaveBeenCalled();
  expect(listen).not.toHaveBeenCalled();
});

test("a failed listener is exposed and refresh restores observation before loading", async () => {
  const { store, listen, get, events } = await setup();
  const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
  const pending = shortcutStatus([shortcutBinding("VolumeUp", "PageUp", "pending")], {
    backend: "portal",
    state: "pending",
    reason: "waiting",
  });
  get.mockResolvedValue(pending);
  listen.mockRejectedValueOnce("event bridge unavailable");

  await store.hydrate();
  expect(store.status).toEqual(pending);
  expect(store.observationError).toBe("event bridge unavailable");
  expect(store.observing).toBe(false);

  await store.refresh();
  expect(listen).toHaveBeenCalledTimes(2);
  expect(store.observing).toBe(true);
  expect(store.observationError).toBeNull();
  expect(store.status).toEqual(pending);

  // The recovered subscription is live: a later portal activation updates the
  // same store without a remount or another hydrate call.
  const active = allRegisteredShortcutStatus();
  vi.mocked(events.shortcutsStatusChanged.listen).mock.calls[1][0]({
    payload: active,
  } as never);
  expect(store.status).toEqual(active);
  store.dispose();
  warn.mockRestore();
});

test("initial snapshot and listener failures recover through the same visible retry", async () => {
  const { store, listen, get } = await setup();
  const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
  listen.mockRejectedValueOnce("event bridge unavailable");
  get.mockRejectedValueOnce("portal service unavailable");

  await store.hydrate();
  expect(store.status).toBeNull();
  expect(store.error).toBe("portal service unavailable");
  expect(store.observationError).toBe("event bridge unavailable");

  await store.refresh();
  expect(store.error).toBeNull();
  expect(store.observationError).toBeNull();
  expect(store.observing).toBe(true);
  expect(store.status?.state).toBe("active");
  store.dispose();
  warn.mockRestore();
});

test("a late listener resolution after dispose is torn down immediately", async () => {
  const { store, listen, get } = await setup();
  const lateUnlisten = vi.fn();
  const pending = deferred<() => void>();
  listen.mockReturnValueOnce(pending.promise);

  const hydrating = store.hydrate();
  await vi.waitFor(() => expect(listen).toHaveBeenCalledOnce());
  store.dispose();
  pending.resolve(lateUnlisten);
  await hydrating;

  expect(lateUnlisten).toHaveBeenCalledOnce();
  expect(store.status).toBeNull();
  expect(store.observing).toBe(false);
  expect(get).not.toHaveBeenCalled();
});
