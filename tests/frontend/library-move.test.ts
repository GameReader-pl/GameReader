import { beforeEach, expect, test, vi } from "vitest";
import { fireEvent, render, waitFor } from "@testing-library/svelte";
import { tick } from "svelte";
import Page from "../../src/routes/settings/library/+page.svelte";
import Dialog from "#lib/components/settings/move-library-dialog.svelte";
import { commands, events, type LibraryMovePreview } from "#lib/bindings.ts";
import { settingsStore } from "#lib/stores/settings.svelte.ts";
import { sessionStore } from "#lib/stores/session.svelte.ts";
import { open } from "@tauri-apps/plugin-dialog";
import { allSettings } from "./settings-fixture";
vi.mock("@tauri-apps/plugin-dialog");
const preview: LibraryMovePreview = {
  current_path: "C:/library",
  new_path: "D:/library",
  data_size_bytes: 1024,
  available_space_bytes: 100000,
  file_count: 2,
  session_active: false,
  is_nested: false,
  is_same_path: false,
  has_enough_space: true,
  destination_has_data: false,
};
beforeEach(() => {
  settingsStore.state = allSettings();
  settingsStore.loaded = true;
  sessionStore.status = "Idle";
  vi.spyOn(sessionStore, "hydrate").mockResolvedValue();
  vi.spyOn(commands, "getLibraryPath").mockResolvedValue("C:/library");
  vi.spyOn(commands, "previewLibraryMove").mockResolvedValue(preview);
  vi.spyOn(events.libraryMoveProgress, "listen").mockResolvedValue(vi.fn());
  vi.spyOn(commands, "setLibraryPath").mockResolvedValue({ library_path: "D:/library" });
  vi.mocked(open).mockResolvedValue("D:/library");
});
test("library move previews before changing settings and disposes its progress subscription", async () => {
  const view = render(Page);
  await waitFor(() => expect(view.getByRole("textbox")).toHaveValue("C:/library"));
  await fireEvent.click(view.getByRole("button", { name: /Zmień/ }));
  await view.findByRole("dialog");
  expect(commands.setLibraryPath).not.toHaveBeenCalled();
  await fireEvent.click(view.getByRole("button", { name: "Anuluj" }));
  expect(commands.setLibraryPath).not.toHaveBeenCalled();
  await fireEvent.click(view.getByRole("button", { name: /Zmień/ }));
  await fireEvent.click(await view.findByRole("button", { name: "Zmień i przenieś" }));
  await waitFor(() => expect(view.queryByRole("dialog")).not.toBeInTheDocument());
  expect(commands.setLibraryPath).toHaveBeenCalledWith("D:/library");
  expect(view.getByRole("textbox")).toHaveValue("D:/library");
  const unlisten = await vi.mocked(events.libraryMoveProgress.listen).mock.results[0].value;
  expect(unlisten).toHaveBeenCalledOnce();
  sessionStore.status = "Listening";
  await tick();
  expect(view.getByRole("button", { name: /Zmień/ })).toBeDisabled();
});
test.each([{ session_active: true }, { is_nested: true }, { has_enough_space: false }])(
  "move dialog prevents an invalid destination: %j",
  async (invalid) => {
    const view = render(Dialog, {
      open: true,
      preview: { ...preview, ...invalid },
      onConfirm: vi.fn(),
      onClose: vi.fn(),
    });
    expect(view.getByRole("alert")).toBeInTheDocument();
    expect(view.getByRole("button", { name: "Zmień i przenieś" })).toBeDisabled();
  },
);
test("move dialog warns about merges and shows bounded progress while busy", async () => {
  const view = render(Dialog, {
    open: true,
    preview: { ...preview, destination_has_data: true },
    busy: true,
    progress: { copiedBytes: 200, totalBytes: 100 },
    onConfirm: vi.fn(),
    onClose: vi.fn(),
  });
  expect(view.getByRole("alert")).toHaveTextContent("nadpisane");
  expect(view.getByRole("progressbar")).toHaveAttribute("aria-valuenow", "100");
  expect(view.getByRole("button", { name: "Anuluj" })).toBeDisabled();
  await view.rerender({ progress: null });
  expect(view.getByRole("progressbar")).not.toHaveAttribute("aria-valuenow");
});
