import { beforeEach, expect, test, vi } from "vitest";
import { commands, type PlatformCapabilities } from "#lib/bindings.ts";
import { platformStore } from "#lib/stores/platform.svelte.ts";
import { clearPlatform, linuxCapabilities, windowsCapabilities } from "./platform-fixture";
import { deferred } from "./deferred";

beforeEach(() => {
  clearPlatform();
  vi.restoreAllMocks();
});

test("caches the platform report and treats unknown capabilities as unavailable", async () => {
  const report = vi
    .spyOn(commands, "getPlatformCapabilities")
    .mockResolvedValue(linuxCapabilities());
  expect(platformStore.loaded).toBe(false);
  expect(platformStore.hooks).toBe(false);
  expect(platformStore.portal).toBe(false);
  expect(platformStore.directCapture).toBe(false);
  expect(platformStore.ducking).toBe(false);
  expect(platformStore.overlay).toBe(false);
  expect(platformStore.overlayReason).toBeNull();

  await platformStore.load();
  expect(platformStore.loaded).toBe(true);
  expect(platformStore.portal).toBe(true);
  expect(platformStore.directCapture).toBe(false);
  expect(platformStore.hooks).toBe(false);
  expect(platformStore.overlayReason).toContain("XWayland");

  await platformStore.load();
  expect(report).toHaveBeenCalledOnce();
});

test("concurrent loads share one request", async () => {
  const pending = deferred<PlatformCapabilities>();
  const report = vi.spyOn(commands, "getPlatformCapabilities").mockReturnValue(pending.promise);

  const first = platformStore.load();
  const second = platformStore.load();
  expect(report).toHaveBeenCalledOnce();

  pending.resolve(windowsCapabilities());
  await Promise.all([first, second]);
  expect(platformStore.state).toEqual(windowsCapabilities());
});

test("a failed report keeps every gate closed and reload recovers", async () => {
  vi.spyOn(commands, "getPlatformCapabilities")
    .mockRejectedValueOnce("portal service unavailable")
    .mockResolvedValueOnce(linuxCapabilities());

  await platformStore.load();
  expect(platformStore.error).toBe("portal service unavailable");
  expect(platformStore.loaded).toBe(false);
  expect(platformStore.hooks).toBe(false);
  expect(platformStore.portal).toBe(false);
  expect(platformStore.directCapture).toBe(false);
  expect(platformStore.captureDevices).toBe(false);
  expect(platformStore.ducking).toBe(false);
  expect(platformStore.overlay).toBe(false);
  expect(platformStore.overlayReason).toBeNull();

  await platformStore.reload();
  expect(platformStore.error).toBeNull();
  expect(platformStore.loaded).toBe(true);
  expect(platformStore.portal).toBe(true);
  expect(platformStore.hooks).toBe(false);
});
