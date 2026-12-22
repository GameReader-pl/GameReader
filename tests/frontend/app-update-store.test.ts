import { beforeEach, expect, test, vi } from "vitest";
import type { AppUpdateStatus } from "#lib/bindings.ts";
import { appUpdateStatus } from "./app-update-fixture";
import { deferred } from "./deferred";

const idle = appUpdateStatus({ state: "idle" });
const upToDate = appUpdateStatus({ state: "up_to_date" });

beforeEach(() => {
  vi.resetModules();
});

async function setup() {
  const { commands, events } = await import("#lib/bindings.ts");
  const { settingsStore } = await import("#lib/stores/settings.svelte.ts");
  const { appUpdateStore: store } = await import("#lib/stores/app-update.svelte.ts");
  vi.spyOn(commands, "logEvent").mockResolvedValue(undefined);
  const listen = vi.spyOn(events.appUpdateStatusChanged, "listen").mockResolvedValue(vi.fn());
  const get = vi.spyOn(commands, "getAppUpdateStatus").mockResolvedValue(idle);
  const emit = (payload: AppUpdateStatus) => listen.mock.calls[0][0]({ payload } as never);
  return { commands, settingsStore, store, listen, get, emit };
}

test("hydrates once and follows complete events", async () => {
  const { store, listen, get, emit } = await setup();
  await Promise.all([store.hydrate(), store.hydrate()]);
  expect(listen).toHaveBeenCalledOnce();
  expect(get).toHaveBeenCalledOnce();
  expect(store.status).toEqual(idle);

  emit(upToDate);
  expect(store.status).toEqual(upToDate);
});

test("a slow snapshot cannot overwrite a newer event", async () => {
  const { store, get, emit } = await setup();
  const snapshot = deferred<AppUpdateStatus>();
  get.mockReturnValueOnce(snapshot.promise);
  const hydrating = store.hydrate();
  await vi.waitFor(() => expect(get).toHaveBeenCalledOnce());

  emit(upToDate);
  snapshot.resolve(idle);
  await hydrating;
  expect(store.status).toEqual(upToDate);
});

test("a failed hydration is logged and can be repeated", async () => {
  const { commands, store, get } = await setup();
  get.mockRejectedValueOnce("backend unavailable");
  await store.hydrate();
  expect(store.status).toBeNull();
  expect(commands.logEvent).toHaveBeenCalledOnce();

  await store.hydrate();
  expect(store.status).toEqual(idle);
});

test("runs one requested operation at a time", async () => {
  const { commands, store } = await setup();
  const running = deferred<void>();
  const check = vi.spyOn(commands, "checkForAppUpdate").mockReturnValue(running.promise);
  const download = vi.spyOn(commands, "downloadAppUpdate").mockResolvedValue(undefined);

  const checking = store.check();
  expect(store.busy).toBe(true);
  await store.download();
  expect(download).not.toHaveBeenCalled();

  running.resolve();
  await checking;
  expect(check).toHaveBeenCalledOnce();
  expect(store.busy).toBe(false);
  await store.download();
  expect(download).toHaveBeenCalledOnce();
});

test("saves pending settings before the installer closes the app", async () => {
  const { commands, settingsStore, store } = await setup();
  const order: string[] = [];
  const saving = deferred<void>();
  vi.spyOn(settingsStore, "flushAll").mockImplementation(async () => {
    await saving.promise;
    order.push("saved");
  });
  vi.spyOn(commands, "installAppUpdate").mockImplementation(async () => {
    order.push("install");
  });

  const installing = store.install();
  saving.resolve();
  await installing;
  expect(order).toEqual(["saved", "install"]);
});

test("a rejected command is logged and leaves the store usable", async () => {
  const { commands, store } = await setup();
  vi.spyOn(commands, "checkForAppUpdate").mockRejectedValue("IPC closed");
  await store.check();
  expect(commands.logEvent).toHaveBeenCalledOnce();
  expect(store.busy).toBe(false);
});
