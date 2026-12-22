import { beforeEach, expect, test, vi } from "vitest";
import type { OverlayOperationalStatus } from "#lib/bindings.ts";
import { deferred } from "./deferred";

const idle = (): OverlayOperationalStatus => ({
  state: "idle",
  reason: null,
  recovery: null,
});
const visible = (): OverlayOperationalStatus => ({
  state: "visible",
  reason: null,
  recovery: null,
});
const failed = (
  reason: string,
  recovery: "retry" | "select_monitor_source" = "retry",
): OverlayOperationalStatus => ({ state: "failed", reason, recovery });

beforeEach(() => {
  vi.resetModules();
});

async function setup() {
  const { commands, events } = await import("#lib/bindings.ts");
  const { overlayStatusStore: store } = await import("#lib/stores/overlay-status.svelte.ts");
  const unlisten = vi.fn();
  const listen = vi.spyOn(events.overlayStatusChanged, "listen").mockResolvedValue(unlisten);
  const get = vi.spyOn(commands, "getOverlayStatus").mockResolvedValue(idle());
  const toggle = vi.spyOn(commands, "toggleOverlay").mockResolvedValue(true);
  return { commands, events, store, listen, unlisten, get, toggle };
}

test("hydrates one listener, loads the retained snapshot and applies complete events", async () => {
  const { store, listen, unlisten, get, events } = await setup();

  await store.hydrate();
  expect(listen).toHaveBeenCalledOnce();
  expect(get).toHaveBeenCalledOnce();
  expect(store.status?.state).toBe("idle");

  await store.hydrate();
  expect(listen).toHaveBeenCalledOnce();
  expect(get).toHaveBeenCalledTimes(2);

  const failure = failed("could not create the overlay renderer: no GL context");
  vi.mocked(events.overlayStatusChanged.listen).mock.calls[0][0]({
    payload: failure,
  } as never);
  expect(store.status).toEqual(failure);

  store.dispose();
  expect(unlisten).toHaveBeenCalledOnce();
  expect(store.status).toBeNull();
});

test("a stale snapshot cannot overwrite a newer status event", async () => {
  const { store, get, events } = await setup();
  const snapshot = deferred<OverlayOperationalStatus>();
  get.mockReturnValueOnce(snapshot.promise);

  const hydrating = store.hydrate();
  await vi.waitFor(() => expect(get).toHaveBeenCalledOnce());

  const failure = failed("choose a monitor source for overlay geometry", "select_monitor_source");
  vi.mocked(events.overlayStatusChanged.listen).mock.calls[0][0]({
    payload: failure,
  } as never);
  snapshot.resolve(visible());
  await hydrating;

  expect(store.status).toEqual(failure);
});

test("a failed listener is exposed and refresh restores observation and snapshot", async () => {
  const { store, listen, get, events } = await setup();
  const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
  const failure = failed("overlay event loop is not running: channel closed");
  get.mockResolvedValue(failure);
  listen.mockRejectedValueOnce("event bridge unavailable");

  await store.hydrate();
  expect(store.status).toEqual(failure);
  expect(store.observationError).toBe("event bridge unavailable");
  expect(store.observing).toBe(false);

  await store.refresh();
  expect(listen).toHaveBeenCalledTimes(2);
  expect(store.observing).toBe(true);
  expect(store.observationError).toBeNull();
  expect(store.status).toEqual(failure);

  vi.mocked(events.overlayStatusChanged.listen).mock.calls[1][0]({
    payload: visible(),
  } as never);
  expect(store.status).toEqual(visible());
  store.dispose();
  warn.mockRestore();
});

test("an initial snapshot and listener failure recover through refresh", async () => {
  const { store, listen, get } = await setup();
  const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
  listen.mockRejectedValueOnce("event bridge unavailable");
  get.mockRejectedValueOnce("overlay status unavailable").mockResolvedValueOnce(visible());

  await store.hydrate();
  expect(store.status).toBeNull();
  expect(store.error).toBe("overlay status unavailable");
  expect(store.observationError).toBe("event bridge unavailable");

  await store.refresh();
  expect(store.error).toBeNull();
  expect(store.observationError).toBeNull();
  expect(store.status).toEqual(visible());
  store.dispose();
  warn.mockRestore();
});

test("retry toggles the overlay, refreshes the snapshot and surfaces command failures", async () => {
  const { store, toggle, get } = await setup();
  await store.hydrate();

  const failure = failed("could not activate the overlay GL context");
  store.status = failure;
  get.mockResolvedValueOnce(visible());
  await store.retry();
  expect(toggle).toHaveBeenCalledOnce();
  expect(store.status).toEqual(visible());
  expect(store.retryError).toBeNull();

  store.status = failure;
  toggle.mockRejectedValueOnce("overlay window unavailable");
  await store.retry();
  expect(store.status).toEqual(failure);
  expect(store.retryError).toBe("overlay window unavailable");
  expect(store.retrying).toBe(false);
});

test("dispose tears down a listener that resolves after the page left", async () => {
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
