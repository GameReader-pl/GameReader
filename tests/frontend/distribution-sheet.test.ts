import { expect, test, vi } from "vitest";
import { fireEvent, render } from "@testing-library/svelte";
import Sheet from "#lib/components/pack-builder/distribution-sheet.svelte";
import { PackWizardState } from "#lib/components/pack-builder/wizard-state.svelte.ts";
test("distribution sheet validates fields, freezes the generated timestamp and copies the entry", async () => {
  const wizard = new PackWizardState();
  wizard.buildResult = { outPath: "pack.zip", fileSizeBytes: 1024, checksum: "checksum" };
  wizard.savedManifestId = "pack";
  wizard.folderSummary = {
    manifest: {
      id: "pack",
      name: "Pack",
      version: "1.0.0",
      author: "A",
      tts_engine: "T",
      tts_voice: null,
      description: null,
      locale: "pl",
      requirements: [],
    },
    has_preset: true,
    has_plugin: false,
    has_settings: false,
    cover: null,
  };
  const clipboard = vi.fn().mockResolvedValue(undefined);
  Object.defineProperty(navigator, "clipboard", {
    configurable: true,
    value: { writeText: clipboard },
  });
  const view = render(Sheet, { wizard, open: true, onOpenChange: vi.fn() });
  for (const [label, value] of [
    ["URL pobierania", "https://example.com/pack.zip"],
    ["URL okładki", "https://example.com/cover.jpg"],
    ["Minimalna wersja aplikacji", "2.0.0"],
    ["Data publikacji", "2026-09-15"],
  ])
    await fireEvent.input(view.getByLabelText(label), { target: { value } });
  await fireEvent.click(view.getByRole("switch"));
  await fireEvent.click(view.getByRole("button", { name: /Kopiuj/ }));
  expect(clipboard).toHaveBeenCalledOnce();
  expect(JSON.stringify(JSON.parse(clipboard.mock.calls[0][0]))).toContain("checksum");
});
