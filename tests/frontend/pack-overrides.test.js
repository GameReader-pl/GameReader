// eslint-disable-next-line @typescript-eslint/ban-ts-comment -- Ported regression fixtures use partial native responses.
// @ts-nocheck
import { expect, test } from "vitest";
import { withStore as withCompiledStore } from "./legacy-store-adapter.js";
const withStore = (commands, run) =>
  withCompiledStore(
    "/src/lib/stores/pack-overrides.svelte.ts",
    "packOverridesStore",
    commands,
    run,
  );

function deferred() {
  let resolve;
  const promise = new Promise((done) => {
    resolve = done;
  });
  return { promise, resolve };
}

const view = (name) => ({ user: {}, effective_preset: { rois: [{ name }] } });

test("sound and OCR controls update immediately before any save", async () => {
  const calls = [];
  const initial = {
    ...view("pack"),
    effective_ocr: { backoff_after_quiet_ticks: 12, adaptive_capture: true },
    effective_sound: { playback_speed: 1, max_catch_up_speed: 1.2 },
  };
  await withStore(
    {
      getPackSettingsView: () => initial,
      updatePackSettingsOverride: (_id, settings) => {
        calls.push(settings);
        return initial;
      },
      resetPackOverrides: () => initial,
    },
    async (store) => {
      await store.load("pack");
      try {
        store.queueOcr({ backoff_after_quiet_ticks: 48, adaptive_capture: false });
        store.queueSound({ playback_speed: 1.5 });
        expect(store.view.effective_ocr.backoff_after_quiet_ticks).toBe(48);
        expect(store.view.effective_ocr.adaptive_capture).toBe(false);
        expect(store.view.effective_sound.playback_speed).toBe(1.5);
        expect(store.view.effective_sound.max_catch_up_speed).toBe(1.2);
        expect(calls).toEqual([]);
      } finally {
        await store.reset("all");
      }
    },
  );
});

test("an older save response cannot rewind the slider while dragging continues", async () => {
  const started = deferred();
  const saved = deferred();
  const secondStarted = deferred();
  const secondSaved = deferred();
  const initial = { ...view("pack"), effective_ocr: { backoff_after_quiet_ticks: 12 } };
  let calls = 0;
  await withStore(
    {
      getPackSettingsView: () => initial,
      updatePackSettingsOverride: () => {
        if (++calls === 1) {
          started.resolve();
          return saved.promise;
        }
        secondStarted.resolve();
        return secondSaved.promise;
      },
    },
    async (store) => {
      await store.load("pack");
      store.queueOcr({ backoff_after_quiet_ticks: 30 });
      store.flush();
      await started.promise;
      store.queueOcr({ backoff_after_quiet_ticks: 60 });
      store.flush();
      saved.resolve({ ...initial, effective_ocr: { backoff_after_quiet_ticks: 30 } });
      await secondStarted.promise;
      try {
        expect(store.view.effective_ocr.backoff_after_quiet_ticks).toBe(60);
      } finally {
        secondSaved.resolve({ ...initial, effective_ocr: { backoff_after_quiet_ticks: 60 } });
      }
      await store.load("pack");
    },
  );
});

test("resetting ROI preserves a pending sound edit and writes it before reset", async () => {
  const calls = [];
  await withStore(
    {
      getPackSettingsView: () => view("old"),
      updatePackSettingsOverride: (_id, settings) => {
        calls.push(settings);
        return view("saved");
      },
      resetPackOverrides: (_id, section) => {
        calls.push(section);
        return view("zip");
      },
    },
    async (store) => {
      await store.load("pack");
      store.queueSound({ playback_speed: 1.5 });
      await store.reset("preset");
      expect(calls).toEqual([{ sound: { playback_speed: 1.5 } }, "preset"]);
    },
  );
});

test("reset still runs after an in-flight save fails", async () => {
  await withStore(
    {
      getPackSettingsView: () => view("old"),
      updatePackSettingsOverride: () => Promise.reject(new Error("save failed")),
      resetPackOverrides: () => view("zip"),
    },
    async (store) => {
      await store.load("pack");
      store.queueSound({ playback_speed: 1.5 });
      store.flush();
      await store.reset("all");
      expect(store.view.effective_preset.rois[0].name).toBe("zip");
    },
  );
});

test("reopening ROI after reset clears the previous editor seed until fresh data arrives", async () => {
  const fresh = deferred();
  let calls = 0;
  await withStore(
    { getPackSettingsView: () => (++calls === 1 ? view("old") : fresh.promise) },
    async (store) => {
      await store.load("pack");
      const loading = store.load("pack");
      expect(store.view).toBe(null);
      fresh.resolve(view("from-current-zip"));
      await loading;
      expect(store.view.effective_preset.rois[0].name).toBe("from-current-zip");
    },
  );
});

test("late load for a previous install cannot replace the new install view", async () => {
  const old = deferred();
  await withStore(
    { getPackSettingsView: (id) => (id === "old" ? old.promise : view("new")) },
    async (store) => {
      const loadingOld = store.load("old");
      await store.load("new");
      old.resolve(view("old"));
      await loadingOld;
      expect(store.view.effective_preset.rois[0].name).toBe("new");
    },
  );
});

test("reset waits for an in-flight save and leaves package defaults last", async () => {
  const saved = deferred();
  const started = deferred();
  const calls = [];
  await withStore(
    {
      getPackSettingsView: () => view("old"),
      updatePackSettingsOverride: () => {
        calls.push("save");
        started.resolve();
        return saved.promise;
      },
      resetPackOverrides: () => {
        calls.push("reset");
        return view("zip");
      },
    },
    async (store) => {
      await store.load("pack");
      store.queueSound({ playback_speed: 1.5 });
      store.flush();
      await started.promise;
      const reset = store.reset("all");
      expect(calls).toEqual(["save"]);
      saved.resolve(view("stale save response"));
      await reset;
      expect(calls).toEqual(["save", "reset"]);
      expect(store.view.effective_preset.rois[0].name).toBe("zip");
    },
  );
});
