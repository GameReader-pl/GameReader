import { beforeEach, expect, test, vi } from "vitest";
import { get } from "svelte/store";

beforeEach(() => vi.resetModules());

test("recent items persist, deduplicate by kind and id, and cap at twelve", async () => {
  const { recent } = await import("#lib/stores/recent.svelte.ts");
  expect(get(recent)).toEqual([]);
  for (let i = 0; i < 15; i++)
    recent.push({ kind: "voice-pack", id: String(i), name: `Pack ${i}` });
  expect(get(recent)).toHaveLength(12);
  recent.push({ kind: "voice-pack", id: "14", name: "Renamed" });
  expect(get(recent)[0].name).toBe("Renamed");
  expect(get(recent)).toHaveLength(12);
  recent.push({ kind: "preset", id: "14", name: "Preset" });
  expect(get(recent)[1].name).toBe("Renamed");
  expect(JSON.parse(localStorage.getItem("gamereader:recent")!)).toEqual(get(recent));
  recent.clear();
  expect(get(recent)).toEqual([]);
  expect(localStorage.getItem("gamereader:recent")).toBe("[]");
});

test.each(["invalid", "{}", "null", "[null, false, 1]"])(
  "recent storage tolerates %s",
  async (raw) => {
    localStorage.setItem("gamereader:recent", raw);
    const { recent } = await import("#lib/stores/recent.svelte.ts");
    expect(get(recent)).toEqual([]);
  },
);

test("recent items restore persisted data and tolerate storage write failures", async () => {
  const saved = { kind: "voice-pack", id: "one", name: "One", at: 1 };
  localStorage.setItem("gamereader:recent", JSON.stringify([saved]));
  const { recent } = await import("#lib/stores/recent.svelte.ts");
  expect(get(recent)).toEqual([saved]);
  vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
    throw new Error("quota");
  });
  expect(() => recent.push({ kind: "plugin", id: "two", name: "Two" })).not.toThrow();
  expect(get(recent)).toHaveLength(2);
});

test("toast variants expire, while persistent toasts require dismissal", async () => {
  vi.useFakeTimers();
  const { toasts, info, success, warning, destructive } = await import(
    "#lib/stores/toast.svelte.ts"
  );
  const ids = [
    info("Info", "Details"),
    success("Success"),
    warning("Warning"),
    destructive("Error"),
  ];
  const persistent = toasts.push({ title: "Persistent", variant: "info", duration: 0 });
  expect(get(toasts).map((t) => t.variant)).toEqual([
    "info",
    "success",
    "warning",
    "destructive",
    "info",
  ]);
  toasts.dismiss(ids[0]);
  expect(get(toasts)).toHaveLength(4);
  vi.advanceTimersByTime(4000);
  expect(get(toasts).map((t) => t.id)).toEqual([persistent]);
  toasts.clear();
  expect(get(toasts)).toEqual([]);
});

test("onboarding requests are consumed once and modal counts cannot become negative", async () => {
  const { onboardingStore } = await import("#lib/stores/onboarding.svelte.ts");
  expect(onboardingStore.requested).toBe(false);
  onboardingStore.show();
  expect(onboardingStore.requested).toBe(true);
  expect(onboardingStore.consume()).toBe(true);
  expect(onboardingStore.consume()).toBe(false);
  const { bumpModal, modalOpenCount, commandPaletteOpen } = await import(
    "#lib/stores/ui-overlay.svelte.ts"
  );
  expect(get(commandPaletteOpen)).toBe(false);
  bumpModal(2);
  bumpModal(-1);
  expect(get(modalOpenCount)).toBe(1);
  bumpModal(-2);
  expect(get(modalOpenCount)).toBe(0);
});
