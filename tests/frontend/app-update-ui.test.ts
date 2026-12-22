import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import { get } from "svelte/store";
import { commands } from "#lib/bindings.ts";
import type { UpdateChannel } from "#lib/bindings.ts";
import UpdateButton from "#lib/components/app-update/update-button.svelte";
import AppUpdateRow from "#lib/components/settings/app-update-row.svelte";
import { appUpdateStore } from "#lib/stores/app-update.svelte.ts";
import { sessionStore } from "#lib/stores/session.svelte.ts";
import { toasts } from "#lib/stores/toast.svelte.ts";
import { unsavedWork } from "#lib/stores/unsaved-work.svelte.ts";
import { appUpdateStatus } from "./app-update-fixture";

const update = { version: "2.2.0", notes: "Nowości\n<b>bez HTML</b>" };

function show(...status: Parameters<typeof appUpdateStatus>) {
  appUpdateStore.status = appUpdateStatus(...status);
}

beforeEach(() => {
  vi.spyOn(commands, "checkForAppUpdate").mockResolvedValue(undefined);
  vi.spyOn(commands, "downloadAppUpdate").mockResolvedValue(undefined);
  vi.spyOn(commands, "installAppUpdate").mockResolvedValue(undefined);
});

afterEach(() => {
  appUpdateStore.status = null;
  sessionStore.status = "Idle";
  toasts.clear();
});

test("the title bar button appears only when there is an update", async () => {
  render(UpdateButton);
  expect(screen.queryByRole("button")).toBeNull();
  show({ state: "up_to_date" });
  await waitFor(() => expect(screen.queryByRole("button")).toBeNull());
  show({ state: "available", update });
  expect(await screen.findByRole("button", { name: "Dostępna wersja 2.2.0" })).toBeVisible();
});

test("the panel walks from the offer through progress to the installation", async () => {
  show({ state: "available", update });
  render(UpdateButton);
  await fireEvent.click(screen.getByRole("button", { name: "Dostępna wersja 2.2.0" }));
  const panel = screen.getByRole("dialog", { name: "Aktualizacja GameReadera" });
  expect(panel).toHaveTextContent("Używasz wersji 2.1.0");
  expect(panel).toHaveTextContent("<b>bez HTML</b>");
  await fireEvent.click(screen.getByRole("button", { name: "Pobierz" }));
  expect(commands.downloadAppUpdate).toHaveBeenCalledOnce();

  show({ state: "downloading", update, downloaded: 25 * 1024, total: 100 * 1024 });
  const progress = await screen.findByRole("progressbar", { name: "Pobieranie aktualizacji" });
  expect(progress).toHaveAttribute("aria-valuenow", String(25 * 1024));
  expect(screen.getByRole("button", { name: "Pobieranie aktualizacji…" })).toHaveTextContent("25%");
  expect(panel).toHaveTextContent("25.0 KB / 100.0 KB");

  show({ state: "ready_to_install", update });
  await fireEvent.click(
    await screen.findByRole("button", { name: "Zainstaluj i uruchom ponownie" }),
  );
  await waitFor(() => expect(commands.installAppUpdate).toHaveBeenCalledOnce());
});

test("a download of unknown size shows activity instead of a percentage", async () => {
  show({ state: "downloading", update, downloaded: 2048, total: null });
  render(UpdateButton);
  await fireEvent.click(screen.getByRole("button", { name: "Pobieranie aktualizacji…" }));
  expect(screen.getByRole("progressbar")).not.toHaveAttribute("aria-valuenow");
  expect(screen.getByRole("dialog")).toHaveTextContent("2.0 KB");
});

test("the panel closes with Escape", async () => {
  show({ state: "available", update });
  render(UpdateButton);
  await fireEvent.click(screen.getByRole("button"));
  await Promise.resolve();
  await fireEvent.keyDown(document, { key: "Escape" });
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
});

test("installing waits until the session is stopped", async () => {
  sessionStore.status = "Listening";
  show({ state: "ready_to_install", update });
  render(UpdateButton);
  await fireEvent.click(screen.getByRole("button"));
  const install = screen.getByRole("button", { name: "Zainstaluj i uruchom ponownie" });
  expect(install).toBeDisabled();
  expect(install).toHaveAccessibleDescription("Najpierw zatrzymaj sesję.");
  sessionStore.status = "Stopped";
  await waitFor(() => expect(install).toBeEnabled());
});

test("installing waits until editor changes are saved", async () => {
  const release = unsavedWork.hold();
  show({ state: "ready_to_install", update });
  render(AppUpdateRow);
  const install = screen.getByRole("button", { name: "Zainstaluj i uruchom ponownie" });
  expect(install).toHaveAccessibleDescription("Najpierw zapisz lub odrzuć zmiany w edytorze.");
  release();
  await waitFor(() => expect(install).toBeEnabled());
});

test("the settings row checks on request and shows the result", async () => {
  show({ state: "idle" });
  render(AppUpdateRow);
  await fireEvent.click(screen.getByRole("button", { name: "Sprawdź" }));
  expect(commands.checkForAppUpdate).toHaveBeenCalledOnce();

  show({ state: "idle" }, { last_error: { kind: "network", detail: "dns error" } });
  expect(await screen.findByRole("alert")).toHaveTextContent("Brak połączenia");
  show({ state: "downloading", update, downloaded: 1, total: 2 });
  expect(await screen.findByRole("progressbar")).toBeInTheDocument();
});

test("a Store failure offers the Store and reports when it cannot open", async () => {
  const open = vi.spyOn(commands, "openStoreUpdates").mockResolvedValueOnce(null);
  show(
    { state: "available", update },
    { channel: { kind: "store" }, last_error: { kind: "other", detail: "0x80070005" } },
  );
  render(AppUpdateRow);
  const button = screen.getByRole("button", { name: "Otwórz Microsoft Store" });
  await fireEvent.click(button);
  expect(open).toHaveBeenCalledOnce();
  expect(get(toasts)).toHaveLength(0);

  open.mockRejectedValueOnce("no Store");
  await fireEvent.click(button);
  await waitFor(() => expect(get(toasts)[0]?.title).toBe("Nie udało się otworzyć Microsoft Store"));
});

test("an installation that cannot update itself explains it and disables the switch", () => {
  const channel: UpdateChannel = { kind: "unsupported", reason: "an MSI installation" };
  show({ state: "idle" }, { channel });
  render(AppUpdateRow);
  expect(screen.getByRole("switch")).toBeDisabled();
  expect(screen.queryByRole("button", { name: "Sprawdź" })).toBeNull();
  expect(screen.getByText("Ta kopia GameReadera nie aktualizuje się sama")).toBeVisible();
});
