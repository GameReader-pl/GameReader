// eslint-disable-next-line @typescript-eslint/ban-ts-comment -- Ported regression fixtures use partial native responses.
// @ts-nocheck
import { expect, test } from "vitest";
import { withStore as withCompiledStore } from "./legacy-store-adapter.js";
const withWizard = (commands, run) =>
  withCompiledStore(
    "/src/lib/components/pack-builder/wizard-state.svelte.ts",
    "PackWizardState",
    commands,
    run,
  );

function defaultCommands(calls) {
  return {
    readPackSummary: () => ({ manifest: null, cover: null }),
    listPackClips: () => [],
    readPackSubtitles: () => [],
    writePackSubtitles: () => {},
    writePackManifest: () => ({ id: "test-pack", name: "Test" }),
    setPackCover: (...args) => {
      calls.push(args);
      return "images/cover.jpg";
    },
  };
}

// A wizard sitting on the cover step (index 5) with an open folder. The step
// walk itself is irrelevant to the cover persistence; only `goTo`'s
// leave-the-cover-step branch is under test here.
function wizardAtCoverStep(PackWizardState) {
  const wizard = new PackWizardState();
  wizard.folderPath = "C:/packs/test";
  wizard.stepIndex = 5;
  wizard.furthestStep = 5;
  return wizard;
}

const CROP = { x: 0, y: 0, width: 460, height: 215 };

test("leaving the cover step persists the staged cover selection", async () => {
  const calls = [];
  await withWizard(defaultCommands(calls), async (PackWizardState) => {
    const wizard = wizardAtCoverStep(PackWizardState);
    wizard.stageCover("C:/img/art.png", "Png", CROP);

    await wizard.goTo("settings");

    expect(calls).toEqual([["C:/packs/test", "C:/img/art.png", "Png", CROP]]);
    expect(wizard.step.id).toBe("settings");
    expect(wizard.pendingCover).toBeNull();
  });
});

test("a failed cover write blocks leaving the cover step", async () => {
  const calls = [];
  const commands = {
    ...defaultCommands(calls),
    setPackCover: () => {
      throw new Error("disk full");
    },
  };
  await withWizard(commands, async (PackWizardState) => {
    const wizard = wizardAtCoverStep(PackWizardState);
    wizard.stageCover("C:/img/art.png", "Jpeg", null);

    await wizard.goTo("settings");

    expect(wizard.step.id).toBe("cover");
    expect(wizard.coverError).toContain("disk full");
  });
});

test("leaving the cover step without a staged selection writes nothing", async () => {
  const calls = [];
  await withWizard(defaultCommands(calls), async (PackWizardState) => {
    const wizard = wizardAtCoverStep(PackWizardState);

    await wizard.goTo("settings");

    expect(calls).toEqual([]);
    expect(wizard.step.id).toBe("settings");
  });
});

test("cancelling the cropper clears the staged selection so step leave writes nothing", async () => {
  const calls = [];
  await withWizard(defaultCommands(calls), async (PackWizardState) => {
    const wizard = wizardAtCoverStep(PackWizardState);
    wizard.stageCover("C:/img/art.png", "Jpeg", null);
    wizard.stageCover(null);

    await wizard.goTo("settings");

    expect(calls).toEqual([]);
    expect(wizard.step.id).toBe("settings");
  });
});

test("an explicit apply is not re-applied on step leave", async () => {
  const calls = [];
  await withWizard(defaultCommands(calls), async (PackWizardState) => {
    const wizard = wizardAtCoverStep(PackWizardState);

    const ok = await wizard.setCover("C:/img/art.png", "Jpeg", CROP);
    expect(ok).toBe(true);
    expect(wizard.pendingCover).toBeNull();

    await wizard.goTo("settings");

    expect(calls).toEqual([["C:/packs/test", "C:/img/art.png", "Jpeg", CROP]]);
  });
});

test("opening a different folder drops the staged selection", async () => {
  const calls = [];
  await withWizard(defaultCommands(calls), async (PackWizardState) => {
    const wizard = new PackWizardState();
    wizard.stageCover("C:/img/art.png", "Jpeg", null);

    await wizard.setFolder("C:/packs/other");

    expect(wizard.pendingCover).toBeNull();
    await wizard.goTo("settings");
    expect(calls).toEqual([]);
  });
});
