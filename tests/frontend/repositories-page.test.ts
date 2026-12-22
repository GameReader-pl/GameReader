import { beforeEach, expect, test, vi } from "vitest";
import { fireEvent, render, waitFor } from "@testing-library/svelte";
import Page from "../../src/routes/settings/repositories/+page.svelte";
import { commands, events } from "#lib/bindings.ts";
import { repositoriesStore as store } from "#lib/stores/repositories.svelte.ts";
beforeEach(() => {
  store.items = [];
  store.error = null;
  store.loading = false;
  store.busy = false;
  vi.spyOn(commands, "listRepositories").mockResolvedValue([]);
  vi.spyOn(events.repositoryRefreshed, "listen").mockResolvedValue(vi.fn());
});
test("repository form validates HTTPS, preserves failed attempts and closes after adding", async () => {
  const add = vi.spyOn(store, "add").mockResolvedValueOnce(false).mockResolvedValue(true);
  const view = render(Page);
  await view.findByText("Brak repozytoriów");
  expect(view.getByRole("button", { name: "Odśwież wszystkie" })).toBeDisabled();
  await fireEvent.click(view.getByRole("button", { name: "Dodaj repozytorium" }));
  expect(view.getByRole("button", { name: "Dodaj" })).toBeDisabled();
  await fireEvent.input(view.getByLabelText("Nazwa"), { target: { value: " Repo " } });
  await fireEvent.input(view.getByLabelText("Adres URL"), { target: { value: "http://bad" } });
  expect(view.getByText("Adres musi zaczynać się od https://")).toBeInTheDocument();
  await fireEvent.input(view.getByLabelText("Adres URL"), {
    target: { value: " https://example.com " },
  });
  await fireEvent.click(view.getByRole("button", { name: "Dodaj" }));
  expect(add).toHaveBeenCalledWith("Repo", "https://example.com");
  expect(view.getByRole("dialog")).toBeInTheDocument();
  await fireEvent.click(view.getByRole("button", { name: "Dodaj" }));
  await waitFor(() => expect(view.queryByRole("dialog")).not.toBeInTheDocument());
});
test("repository cards expose refresh and remove actions and relative dates", async () => {
  vi.spyOn(store, "load").mockResolvedValue();
  store.items = [
    {
      id: "repo",
      name: "Repository",
      url: "https://example.com",
      last_refreshed_at: null,
      enabled: true,
    } as never,
  ];
  const refresh = vi.spyOn(store, "refresh").mockResolvedValue();
  const refreshAll = vi.spyOn(store, "refreshAll").mockResolvedValue();
  const remove = vi.spyOn(store, "remove").mockResolvedValue();
  const view = render(Page);
  expect(view.getByRole("heading", { name: "Repository" })).toBeInTheDocument();
  await fireEvent.click(view.getByRole("button", { name: "Odśwież" }));
  expect(refresh).toHaveBeenCalledWith("repo");
  await fireEvent.click(view.getByRole("button", { name: "Odśwież wszystkie" }));
  expect(refreshAll).toHaveBeenCalledOnce();
  await fireEvent.click(view.getByRole("button", { name: "Usuń" }));
  expect(remove).toHaveBeenCalledWith("repo");
});

test("built-in repository is locked in Polish and stays refreshable", async () => {
  vi.spyOn(store, "load").mockResolvedValue();
  store.items = [
    {
      id: "official",
      name: "GameReader Official",
      url: "https://voicepack.gamereader.pl",
      built_in: true,
      // The UI must trust built_in over a stale enabled flag: a built-in
      // repository has no disable control and is never treated as paused.
      enabled: false,
      last_refreshed_at: null,
    } as never,
  ];
  const refresh = vi.spyOn(store, "refresh").mockResolvedValue();
  const remove = vi.spyOn(store, "remove").mockResolvedValue();
  const setEnabled = vi.spyOn(store, "setEnabled").mockResolvedValue();

  const view = render(Page);
  expect(view.getByRole("heading", { name: /GameReader Official/ })).toBeInTheDocument();
  expect(view.getByText("Wbudowane")).toBeInTheDocument();
  expect(view.getByText(/Oficjalne źródło GameReader/)).toBeInTheDocument();
  expect(view.getByText("Zawsze włączone")).toBeInTheDocument();
  expect(view.queryByRole("switch")).not.toBeInTheDocument();
  expect(view.queryByRole("button", { name: "Usuń" })).not.toBeInTheDocument();
  expect(view.queryByRole("button", { name: "Edytuj" })).not.toBeInTheDocument();
  expect(view.queryByText("Wyłączone")).not.toBeInTheDocument();

  const refreshButton = view.getByRole("button", { name: "Odśwież" });
  expect(refreshButton).toBeEnabled();
  await fireEvent.click(refreshButton);
  expect(refresh).toHaveBeenCalledWith("official");
  expect(remove).not.toHaveBeenCalled();
  expect(setEnabled).not.toHaveBeenCalled();
});

test("repository cards toggle availability and disabled ones cannot be refreshed", async () => {
  vi.spyOn(store, "load").mockResolvedValue();
  store.items = [
    { id: "on", name: "Active", url: "https://a.example", last_refreshed_at: null, enabled: true },
    {
      id: "off",
      name: "Paused",
      url: "https://b.example",
      last_refreshed_at: null,
      enabled: false,
    },
  ] as never;
  const setEnabled = vi.spyOn(store, "setEnabled").mockResolvedValue();
  const view = render(Page);
  expect(view.getByText("Wyłączone", { selector: "span" })).toBeInTheDocument();
  expect(view.getAllByRole("button", { name: "Odśwież" })[1]).toBeDisabled();
  await fireEvent.click(view.getByRole("switch", { name: "Włącz repozytorium Active" }));
  expect(setEnabled).toHaveBeenLastCalledWith("on", false);
  await fireEvent.click(view.getByRole("switch", { name: "Włącz repozytorium Paused" }));
  expect(setEnabled).toHaveBeenLastCalledWith("off", true);
});
