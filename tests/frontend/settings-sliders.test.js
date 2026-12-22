// eslint-disable-next-line @typescript-eslint/ban-ts-comment -- Ported regression fixtures use partial native responses.
// @ts-nocheck
import { expect, test } from "vitest";
import { withStore as withCompiledStore } from "./legacy-store-adapter.js";
const withSettings = (commands, run) =>
  withCompiledStore("/src/lib/stores/settings.svelte.ts", "settingsStore", commands, run);

function deferred() {
  let resolve;
  const promise = new Promise((done) => {
    resolve = done;
  });
  return { promise, resolve };
}

for (const [section, field, command, queue] of [
  ["sound", "volume", "updateSoundSettings", "queueSound"],
  ["system", "ui_scale_percent", "updateSystemSettings", "updateSystem"],
]) {
  test(`${section} drag preview updates display without queuing a save`, async () => {
    const writes = [];
    await withSettings(
      {
        getAllSettings: () => ({ [section]: { [field]: 100 } }),
        [command]: (settings) => {
          writes.push(settings);
          return settings;
        },
      },
      async (store) => {
        await store.load();
        store[section === "sound" ? "previewSound" : "previewSystem"]({ [field]: 125 });
        expect(store.state[section][field]).toBe(125);
        store.flushAll();
        await Promise.resolve();
        expect(writes).toEqual([]);
      },
    );
  });

  test(`${section} slider keeps its newest value while an older save completes`, async () => {
    const firstStarted = deferred();
    const firstSaved = deferred();
    const secondStarted = deferred();
    const secondSaved = deferred();
    const requests = [];
    await withSettings(
      {
        getAllSettings: () => ({ [section]: { [field]: 100 } }),
        [command]: (settings) => {
          requests.push(settings);
          if (requests.length === 1) {
            firstStarted.resolve();
            return firstSaved.promise;
          }
          secondStarted.resolve();
          return secondSaved.promise;
        },
      },
      async (store) => {
        await store.load();
        store[queue]({ [field]: 110 });
        store.flushAll();
        await firstStarted.promise;
        store[queue]({ [field]: 125 });
        store.flushAll();
        firstSaved.resolve({ [field]: 110 });
        await secondStarted.promise;
        try {
          expect(store.state[section][field]).toBe(125);
          expect(requests).toEqual([{ [field]: 110 }, { [field]: 125 }]);
        } finally {
          secondSaved.resolve({ [field]: 125 });
        }
      },
    );
  });
}

test("immediate sound change follows a pending slider save", async () => {
  const requests = [];
  await withSettings(
    {
      getAllSettings: () => ({ sound: { volume: 100 } }),
      updateSoundSettings: (settings) => {
        requests.push(settings);
        return settings;
      },
    },
    async (store) => {
      await store.load();
      store.queueSound({ volume: 110 });
      await store.updateSound({ volume: 125 });
      expect(requests).toEqual([{ volume: 110 }, { volume: 125 }]);
      expect(store.state.sound.volume).toBe(125);
    },
  );
});
