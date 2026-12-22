import { beforeEach, expect, test, vi } from "vitest";
import { fireEvent, render, waitFor } from "@testing-library/svelte";
import Page from "../../src/routes/developer/index-generator/+page.svelte";
import { commands } from "#lib/bindings.ts";
import { open } from "@tauri-apps/plugin-dialog";
vi.mock("@tauri-apps/plugin-dialog");
beforeEach(() => {
  vi.mocked(open).mockResolvedValue("C:/pack.zip");
  vi.spyOn(commands, "summarizePackZipFile").mockResolvedValue({
    manifest: {
      id: "pack",
      name: "Game pack",
      version: "1.0.0",
      author: "Author",
      tts_engine: "Engine",
      tts_voice: null,
      locale: "pl",
      description: null,
      requirements: [],
    },
    has_preset: true,
    has_plugin: false,
    cover: "images/cover.jpg",
    checksum: "abcd",
    file_size_bytes: 2048,
  });
  Object.defineProperty(navigator, "clipboard", {
    configurable: true,
    value: { writeText: vi.fn().mockResolvedValue(undefined) },
  });
});
test("index generator validates distribution metadata and copies a complete entry from the ZIP manifest", async () => {
  const view = render(Page);
  await fireEvent.click(view.getByRole("button", { name: "Wybierz plik .zip" }));
  await view.findByLabelText("URL pobierania");
  expect(view.getByRole("button", { name: "Kopiuj do schowka" })).toBeDisabled();
  for (const [label, value] of [
    ["URL pobierania", "https://example.com/pack.zip"],
    ["URL okładki", "https://example.com/cover.jpg"],
    ["Minimalna wersja aplikacji", "2.0.0"],
    ["Data publikacji", "2026-09-15"],
  ])
    await fireEvent.input(view.getByLabelText(label), { target: { value } });
  await fireEvent.click(view.getByRole("switch"));
  await fireEvent.click(view.getByRole("button", { name: "Kopiuj do schowka" }));
  const json = JSON.parse(vi.mocked(navigator.clipboard.writeText).mock.calls[0][0]);
  expect(JSON.stringify(json)).toContain("https://example.com/pack.zip");
  expect(JSON.stringify(json)).toContain("abcd");
  expect(JSON.stringify(json)).toContain("Game pack");
  await view.findByRole("button", { name: "Skopiowano" });
  vi.mocked(navigator.clipboard.writeText).mockRejectedValue("Denied");
  await fireEvent.click(view.getByRole("button", { name: "Skopiowano" }));
  await waitFor(() => expect(view.getByRole("alert")).toHaveTextContent("Denied"));
});
test("index generator retries failed ZIP reads and handles cancelled selection", async () => {
  vi.mocked(open).mockResolvedValueOnce(null).mockResolvedValue("C:/pack.zip");
  vi.mocked(commands.summarizePackZipFile).mockRejectedValueOnce("Invalid ZIP");
  const view = render(Page);
  const pick = view.getByRole("button", { name: "Wybierz plik .zip" });
  await fireEvent.click(pick);
  expect(commands.summarizePackZipFile).not.toHaveBeenCalled();
  await fireEvent.click(pick);
  expect(await view.findByRole("alert")).toHaveTextContent("Invalid ZIP");
  await fireEvent.click(view.getByTitle("Odczytaj ponownie"));
  await view.findByLabelText("URL pobierania");
  expect(view.queryByRole("alert")).not.toBeInTheDocument();
});
