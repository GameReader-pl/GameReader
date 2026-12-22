import { beforeEach, expect, test, vi } from "vitest";
import { fireEvent, render } from "@testing-library/svelte";
import Dialog from "#lib/components/library/import-dialog.svelte";
import { commands } from "#lib/bindings.ts";
import { open } from "@tauri-apps/plugin-dialog";
import { get } from "svelte/store";
import { toasts } from "#lib/stores/toast.svelte.ts";
import { deferred } from "./deferred";
vi.mock("@tauri-apps/plugin-dialog");
beforeEach(() => vi.useFakeTimers());
test("import requires a file, prevents duplicate submission, and closes on success", async () => {
  const pending = deferred<Awaited<ReturnType<typeof commands.importVoicePack>>>();
  const imported = vi.spyOn(commands, "importVoicePack").mockReturnValue(pending.promise);
  vi.mocked(open).mockResolvedValue("C:/pack.zip");
  const onClose = vi.fn(),
    onImported = vi.fn();
  const view = render(Dialog, { open: true, onClose, onImported });
  expect(view.getByRole("dialog", { name: "Importuj paczkę ZIP" })).toHaveAccessibleDescription(
    "Wybierz plik z paczką głosową.",
  );
  expect(view.getByRole("button", { name: "Importuj" })).toBeDisabled();
  await fireEvent.click(view.getByRole("button", { name: "Wybierz plik…" }));
  await fireEvent.click(view.getByRole("button", { name: "Wyczyść wybrany plik" }));
  expect(view.getByRole("button", { name: "Importuj" })).toBeDisabled();
  await fireEvent.click(view.getByRole("button", { name: "Wybierz plik…" }));
  await fireEvent.click(view.getByRole("button", { name: "Importuj" }));
  expect(imported).toHaveBeenCalledExactlyOnceWith("C:/pack.zip");
  expect(view.getByRole("button", { name: "Zmień" })).toBeDisabled();
  pending.resolve({ id: "pack", name: "Pack" } as never);
  await vi.advanceTimersByTimeAsync(0);
  expect(onImported).toHaveBeenCalledWith("voicePack");
  expect(onClose).toHaveBeenCalledOnce();
  expect(get(toasts).at(-1)).toMatchObject({
    title: "Zaimportowano paczkę głosową",
    description: "Pack",
    variant: "success",
  });
});
test("native import failures retain the selected file for retry", async () => {
  vi.mocked(open).mockResolvedValue("pack.zip");
  vi.spyOn(commands, "importVoicePack").mockRejectedValue("Corrupt archive");
  const log = vi.spyOn(console, "error").mockImplementation(() => {});
  const onClose = vi.fn();
  const view = render(Dialog, { open: true, onClose });
  await fireEvent.click(view.getByRole("button", { name: "Wybierz plik…" }));
  await fireEvent.click(view.getByRole("button", { name: "Importuj" }));
  await vi.advanceTimersByTimeAsync(0);
  expect(onClose).not.toHaveBeenCalled();
  expect(view.getAllByRole("alert").some((el) => el.textContent?.includes("Corrupt archive"))).toBe(
    true,
  );
  expect(log).toHaveBeenCalled();
  expect(view.getByRole("button", { name: "Importuj" })).toBeEnabled();
});
