import { expect, test, vi } from "vitest";
import { fireEvent, render } from "@testing-library/svelte";
import ConfirmDialog from "$lib/components/pack-builder/confirm-dialog.svelte";

test("confirmation runs the action once and closes", async () => {
  const onConfirm = vi.fn();
  const view = render(ConfirmDialog, {
    open: true,
    title: "Usunąć nagranie?",
    description: "Klip zostanie trwale usunięty.",
    confirmLabel: "Usuń klip",
    onConfirm,
  });
  expect(view.getByRole("dialog")).toBeInTheDocument();
  await fireEvent.click(view.getByRole("button", { name: "Usuń klip" }));
  expect(onConfirm).toHaveBeenCalledOnce();
  expect(view.queryByRole("dialog")).not.toBeInTheDocument();
});

test("cancelling closes without running the action", async () => {
  const onConfirm = vi.fn();
  const onOpenChange = vi.fn();
  const view = render(ConfirmDialog, {
    open: true,
    title: "Usunąć okładkę?",
    description: "Plik okładki zostanie usunięty.",
    onOpenChange,
    onConfirm,
  });
  await fireEvent.click(view.getByRole("button", { name: "Anuluj" }));
  expect(onConfirm).not.toHaveBeenCalled();
  expect(onOpenChange).toHaveBeenCalledWith(false);
  expect(view.queryByRole("dialog")).not.toBeInTheDocument();
});

test("a caller-owned open flag can suppress the cancel button", async () => {
  const onConfirm = vi.fn();
  const view = render(ConfirmDialog, {
    open: false,
    title: "Zacząć od nowa?",
    description: "Wyczyścimy formularz.",
    cancelLabel: "",
    onConfirm,
  });
  expect(view.queryByRole("dialog")).not.toBeInTheDocument();
  await view.rerender({
    open: true,
    title: "Zacząć od nowa?",
    description: "Wyczyścimy formularz.",
    cancelLabel: "",
    onConfirm,
  });
  expect(view.queryByRole("button", { name: "Anuluj" })).not.toBeInTheDocument();
  await fireEvent.click(view.getByRole("button", { name: "Potwierdź" }));
  expect(onConfirm).toHaveBeenCalledOnce();
});
