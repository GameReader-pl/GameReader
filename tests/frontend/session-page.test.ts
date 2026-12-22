import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { fireEvent, render, waitFor, within } from "@testing-library/svelte";
import Page from "../../src/routes/session/+page.svelte";
import Monitor from "#lib/components/session-wizard/session-monitor.svelte";
import { commands, events, type VoicePack_Serialize } from "#lib/bindings.ts";
import { settingsStore } from "#lib/stores/settings.svelte.ts";
import { sessionStore } from "#lib/stores/session.svelte.ts";
import { overlayStatusStore } from "#lib/stores/overlay-status.svelte.ts";
import { allSettings } from "./settings-fixture";
import { usePlatform } from "./platform-fixture";
import { page } from "$app/state";
import { ROUTES } from "#lib/routes.ts";
import { deferred } from "./deferred";
import { catalogItem } from "./catalog-fixture";
import { afterNavigate, goto, replaceState } from "$app/navigation";
import { open as openFileDialog } from "@tauri-apps/plugin-dialog";
import { openUrl } from "@tauri-apps/plugin-opener";
import type { AfterNavigate } from "$app/navigation";
vi.mock("$app/state", () => ({ page: { state: {} } }));
vi.mock("$app/navigation", () => ({
  afterNavigate: vi.fn(),
  goto: vi.fn(),
  replaceState: vi.fn(),
}));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn() }));
vi.mock("@tauri-apps/plugin-opener", () => ({ openUrl: vi.fn() }));
// The backend's `library-changed` broadcast, captured from the page's listener.
let libraryChanged: (() => void) | null = null;
beforeEach(() => {
  usePlatform();
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      disconnect() {}
    },
  );
  Element.prototype.scrollIntoView = vi.fn();
  overlayStatusStore.dispose();
  settingsStore.state = allSettings();
  settingsStore.loaded = true;
  sessionStore.status = "Idle";
  sessionStore.voicePackId = null;
  sessionStore.voicePackName = null;
  sessionStore.source = null;
  sessionStore.captureLabel = null;
  sessionStore.sessionId = null;
  sessionStore.logPath = null;
  sessionStore.ended = false;
  sessionStore.logError = false;
  sessionStore.providerError = null;
  sessionStore.lines = [];
  sessionStore.portalRelease = null;
  sessionStore.releasedPortalTargets = new Set();
  vi.spyOn(sessionStore, "hydrate").mockResolvedValue();
  page.state = {};
  vi.spyOn(commands, "listVoicePacks").mockResolvedValue([
    { id: "pack", name: "Game pack", preset: {}, plugin: {} } as VoicePack_Serialize,
  ]);
  vi.spyOn(commands, "listMonitors").mockResolvedValue([
    { id: 1, name: "Primary", width: 1920, height: 1080, is_primary: true },
  ]);
  vi.spyOn(commands, "listWindows").mockResolvedValue([
    { hwnd: 5, title: "Game", app_name: "game.exe", pid: 9, geometry: null, minimized: false },
  ]);
  vi.spyOn(commands, "listLibrary").mockResolvedValue([]);
  vi.spyOn(commands, "captureTargetThumbnails").mockResolvedValue({ results: [] });
  vi.spyOn(commands, "getVoicePackLanguages").mockResolvedValue(["en", "pl"]);
  vi.spyOn(commands, "startSession").mockResolvedValue(null);
  vi.spyOn(commands, "stopSession").mockResolvedValue(null);
  vi.spyOn(commands, "devEmitSubtitle").mockResolvedValue(null);
  vi.spyOn(events.artifactDownloadProgress, "listen").mockResolvedValue(vi.fn());
  vi.spyOn(events.overlayStatusChanged, "listen").mockResolvedValue(vi.fn());
  libraryChanged = null;
  vi.spyOn(events.libraryChanged, "listen").mockImplementation(async (handler) => {
    libraryChanged = () => void handler({ event: "library-changed", id: 0, payload: null });
    return () => {};
  });
  vi.spyOn(commands, "getOverlayStatus").mockResolvedValue({
    state: "idle",
    reason: null,
    recovery: null,
  });
});
afterEach(() => vi.unstubAllGlobals());

test("an install that finishes elsewhere while Session is open reloads the pack list", async () => {
  const installed = {
    id: "downloaded",
    name: "Downloaded pack",
    preset: {},
  } as VoicePack_Serialize;
  const view = render(Page);
  await view.findByRole("option", { name: "Game pack" });
  vi.mocked(commands.listVoicePacks).mockResolvedValue([
    { id: "pack", name: "Game pack", preset: {}, plugin: {} } as VoicePack_Serialize,
    installed,
  ]);
  libraryChanged?.();
  expect(await view.findByRole("option", { name: "Downloaded pack" })).toBeInTheDocument();
});

test("Session stops following library changes once it unmounts", async () => {
  const unlisten = vi.fn();
  vi.mocked(events.libraryChanged.listen).mockResolvedValue(unlisten);
  const view = render(Page);
  await view.findByRole("option", { name: "Game pack" });
  view.unmount();
  expect(unlisten).toHaveBeenCalledOnce();
});

test("import lives in the Session sidebar and reloads the list when a pack is imported", async () => {
  const imported = { id: "local", name: "Local pack", preset: {} } as VoicePack_Serialize;
  const view = render(Page);
  await view.findByRole("option", { name: "Game pack" });
  // The menu positions itself from the trigger's box, which jsdom reports as empty.
  vi.spyOn(Element.prototype, "getBoundingClientRect").mockReturnValue(new DOMRect(10, 20, 28, 28));
  await fireEvent.click(view.getByRole("button", { name: "Więcej" }));
  expect(
    view.getByRole("menuitemradio", { name: "Przeglądaj paczki głosowe" }),
  ).toBeInTheDocument();
  const trigger = view.getByRole("menuitemradio", { name: "Importuj paczkę ZIP" });
  vi.mocked(openFileDialog).mockResolvedValue("C:/packs/local.zip");
  vi.mocked(commands.listVoicePacks).mockResolvedValue([imported]);
  // The backend announces the new pack once the import committed.
  vi.spyOn(commands, "importVoicePack").mockImplementation(async () => {
    libraryChanged?.();
    return imported;
  });

  await fireEvent.click(trigger);
  const dialog = within(view.getByRole("dialog", { name: "Importuj paczkę ZIP" }));
  await fireEvent.click(dialog.getByRole("button", { name: "Wybierz plik…" }));
  await fireEvent.click(dialog.getByRole("button", { name: "Importuj" }));
  expect(commands.importVoicePack).toHaveBeenCalledWith("C:/packs/local.zip");
  expect(await view.findByRole("option", { name: "Local pack" })).toBeInTheDocument();
  await waitFor(() =>
    expect(view.queryByRole("dialog", { name: "Importuj paczkę ZIP" })).not.toBeInTheDocument(),
  );
  const facts = within(view.getByRole("region", { name: "O voicepacku" }));
  expect(facts.getAllByRole("term")).toHaveLength(6);
  expect(facts.getByText("Napisy")).toBeInTheDocument();
  expect(view.getAllByText("Napisy")).toHaveLength(1);
});

test("the command palette import URL opens the Session dialog and consumes the query flag", async () => {
  const view = render(Page);
  const callback = vi.mocked(afterNavigate).mock.lastCall?.[0];
  callback?.({ to: { url: new URL("https://app.test/session?import=1") } } as AfterNavigate);
  expect(await view.findByRole("dialog", { name: "Importuj paczkę ZIP" })).toBeInTheDocument();
  expect(replaceState).toHaveBeenCalledWith(new URL("https://app.test/session"), page.state);
});

test("Session selects a newly downloaded pack by repository and entry when its local ID is unknown", async () => {
  page.state = { voicePackEntryKey: "repo:entry" };
  vi.mocked(sessionStore.hydrate).mockImplementation(async () => {
    sessionStore.voicePackId = "other-id";
  });
  vi.mocked(commands.listVoicePacks).mockResolvedValue([
    { id: "other-id", name: "Another pack", preset: {} },
    { id: "downloaded-id", name: "Downloaded pack", preset: {} },
  ] as VoicePack_Serialize[]);
  vi.mocked(commands.listLibrary).mockResolvedValue([
    catalogItem({ repository_id: "another-repo", voice_pack_id: "other-id", installed: true }),
    catalogItem({ voice_pack_id: "downloaded-id", installed: true }),
  ]);
  const view = render(Page);
  expect(await view.findByRole("heading", { name: "Downloaded pack" })).toBeInTheDocument();
  expect(view.getByRole("option", { name: "Downloaded pack" })).toHaveAttribute(
    "aria-selected",
    "true",
  );
  expect(commands.startSession).not.toHaveBeenCalled();
});

test.each(["Ocr", "Hook"] as const)(
  "starts %s from a selected pack, target and preferred subtitle language",
  async (source) => {
    const view = render(Page);
    await fireEvent.click(await view.findByRole("option", { name: "Game pack" }));
    await view.findByText("Polski");
    await fireEvent.click(view.getByRole("button", { name: source === "Ocr" ? "OCR" : "HOOK" }));
    // Start asks for the game window first; picking it starts the session.
    await fireEvent.click(view.getByRole("button", { name: "Uruchom sesję" }));
    expect(commands.startSession).not.toHaveBeenCalled();
    await fireEvent.click(
      await view.findByRole("button", {
        name: source === "Ocr" ? /Ekran główny/ : /Game game.exe/,
      }),
    );
    await waitFor(() => expect(commands.startSession).toHaveBeenCalledOnce());
    expect(commands.startSession).toHaveBeenCalledWith(
      "pack",
      source,
      source === "Ocr" ? { kind: "primary" } : { kind: "window", hwnd: 5, title: "Game" },
      "pl",
    );
  },
);

test("session options sit above the pack facts and never outlive the pack they belong to", async () => {
  vi.mocked(commands.listVoicePacks).mockResolvedValue([
    { id: "pack", name: "Game pack", preset: {}, plugin: {} },
    { id: "plain", name: "Plain pack", preset: {} },
  ] as VoicePack_Serialize[]);
  const plainLanguages = deferred<string[]>();
  vi.mocked(commands.getVoicePackLanguages).mockImplementation((id) =>
    id === "plain" ? plainLanguages.promise : Promise.resolve(["en", "pl"]),
  );
  const view = render(Page);
  await fireEvent.click(await view.findByRole("option", { name: "Game pack" }));
  const options = await view.findByRole("region", { name: "Opcje sesji" });
  const facts = view.getByRole("region", { name: "O voicepacku" });
  expect(options.compareDocumentPosition(facts) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  expect(options.parentElement).not.toHaveClass("grid");

  // The next pack's languages are still loading: the old picker must go now.
  await fireEvent.click(view.getByRole("option", { name: "Plain pack" }));
  expect(view.queryByRole("region", { name: "Opcje sesji" })).not.toBeInTheDocument();

  // Back to the first pack before the slow answer arrives: it is cached, and
  // the late answer for "plain" must not overwrite it.
  await fireEvent.click(view.getByRole("option", { name: "Game pack" }));
  expect(view.getByRole("region", { name: "Opcje sesji" })).toBeInTheDocument();
  plainLanguages.resolve([]);
  await plainLanguages.promise;
  await waitFor(() =>
    expect(view.getByRole("region", { name: "Opcje sesji" })).toBeInTheDocument(),
  );
  expect(commands.getVoicePackLanguages).toHaveBeenCalledTimes(2);
});

test("navigation preselection survives loading and failed starts can be retried", async () => {
  page.state = { voicePackId: "pack", source: "Hook" };
  vi.mocked(commands.getVoicePackLanguages).mockRejectedValue("No languages");
  vi.mocked(commands.startSession).mockRejectedValueOnce("Game closed");
  const view = render(Page);
  await view.findByRole("listbox", { name: "Zainstalowane voicepacki" });
  await fireEvent.click(view.getByRole("button", { name: "Uruchom sesję" }));
  await fireEvent.click(await view.findByRole("button", { name: /Game game.exe/ }));
  expect(await view.findByRole("alert")).toHaveTextContent("Game closed");
  // A retry re-opens the picker with the previous choice; confirming it again starts.
  await fireEvent.click(view.getByRole("button", { name: "Uruchom sesję" }));
  await fireEvent.click(await view.findByRole("button", { name: /Game game.exe/ }));
  await waitFor(() => expect(view.queryByRole("alert")).not.toBeInTheDocument());
  expect(commands.startSession).toHaveBeenLastCalledWith("pack", "Hook", expect.anything(), null);
});

test("empty library links to installation and load failures are visible", async () => {
  vi.mocked(commands.listVoicePacks).mockResolvedValue([]);
  const view = render(Page);
  expect(await view.findByRole("link", { name: /Brak voicepacków/ })).toHaveAttribute(
    "href",
    ROUTES.libraryAvailable,
  );
  view.unmount();
  vi.mocked(commands.listVoicePacks).mockRejectedValue("Database unavailable");
  expect(await render(Page).findByRole("alert")).toHaveTextContent("Database unavailable");
});

test("active sessions replace setup with the monitor and native stop action", async () => {
  sessionStore.status = "Listening";
  sessionStore.voicePackName = "Game pack";
  sessionStore.source = "Ocr";
  sessionStore.captureLabel = "Game window";
  const view = render(Page);
  expect(view.getByRole("heading", { name: "Game pack" })).toBeInTheDocument();
  expect(view.getByText("Game window")).toBeInTheDocument();
  expect(view.getByText("Nasłuchiwanie")).toBeInTheDocument();
  expect(view.queryByRole("button", { name: "Uruchom sesję" })).not.toBeInTheDocument();
  await fireEvent.click(view.getByRole("button", { name: "Zatrzymaj" }));
  expect(commands.stopSession).toHaveBeenCalledOnce();
});

test("developer subtitle injection trims input, clears success and reports native errors", async () => {
  const view = render(Monitor, { status: "Listening", devMode: true });
  const developer = view.getByRole("button", { name: "Tryb deweloperski" });
  const filters = view.getByRole("button", { name: "Filtry dziennika" });
  expect(developer).toHaveTextContent(/^$/);
  expect(developer.nextElementSibling).toBe(filters);
  expect(filters.nextElementSibling).toBe(view.getByRole("button", { name: "Zatrzymaj" }));
  expect(view.queryByRole("dialog", { name: "Tryb deweloperski" })).not.toBeInTheDocument();
  await fireEvent.click(developer);
  const input = view.getByRole("textbox", { name: "Napis testowy" });
  expect(input).toHaveFocus();
  expect(view.getByRole("button", { name: "Wyślij napis" })).toBeDisabled();
  await fireEvent.input(input, { target: { value: " Hello " } });
  await fireEvent.submit(input.closest("form")!);
  expect(commands.devEmitSubtitle).toHaveBeenCalledWith("Hello");
  await waitFor(() => expect(input).toHaveValue(""));
  vi.mocked(commands.devEmitSubtitle).mockRejectedValue("Emit failed");
  await fireEvent.input(input, { target: { value: "Retry me" } });
  await fireEvent.click(view.getByRole("button", { name: "Wyślij napis" }));
  expect(await view.findByRole("alert")).toHaveTextContent("Emit failed");
  expect(input).toHaveValue("Retry me");
  vi.mocked(commands.stopSession).mockRejectedValue("Stop failed");
  await fireEvent.click(view.getByRole("button", { name: "Zatrzymaj" }));
  expect(await view.findByText("Nie udało się zatrzymać sesji. Stop failed")).toBeInTheDocument();
  await view.rerender({ status: { Failed: { reason: "Audio" } } });
  expect(view.getByText("Błąd: Audio")).toBeInTheDocument();
  expect(input).toBeDisabled();
  await view.rerender({ status: "LoadingVoicePack", devMode: false });
  expect(view.getByText("Ładowanie voicepacka…")).toBeInTheDocument();
  expect(view.queryByRole("button", { name: "Tryb deweloperski" })).not.toBeInTheDocument();
  expect(view.queryByRole("dialog", { name: "Tryb deweloperski" })).not.toBeInTheDocument();
  await view.rerender({ status: "InitializingAudio" });
  expect(view.getByText("Inicjalizacja audio…")).toBeInTheDocument();
});

test("header filters work without developer mode and return focus on Escape", async () => {
  const entry = {
    ts: "2026-10-04T10:00:00Z",
    level: "INFO",
    target: "gr_transcript",
  };
  sessionStore.lines = [
    { ...entry, message: "clip played", fields: { text: "Played caption" } },
    { ...entry, message: "subtitle detected", fields: { text: "Unplayed caption" } },
  ];
  const view = render(Monitor, { status: "Listening" });
  const trigger = view.getByRole("button", { name: "Filtry dziennika" });
  expect(trigger.nextElementSibling).toBe(view.getByRole("button", { name: "Zatrzymaj" }));
  const captionsTab = view.getByRole("tab", { name: "Napisy Odtworzone: 1 z 2" });
  expect(captionsTab).toHaveTextContent("1/2");
  await fireEvent.click(trigger);
  const popup = within(view.getByRole("dialog", { name: "Filtry dziennika" }));
  await fireEvent.click(popup.getByRole("switch", { name: "Tylko odtworzone" }));
  expect(view.getByText("Played caption")).toBeInTheDocument();
  expect(view.queryByText("Unplayed caption")).not.toBeInTheDocument();
  await fireEvent.keyDown(document, { key: "Escape" });
  expect(view.queryByRole("dialog", { name: "Filtry dziennika" })).not.toBeInTheDocument();
  expect(view.queryByText("Tylko odtworzone")).not.toBeInTheDocument();
  expect(captionsTab).toHaveAttribute("aria-selected", "true");
  expect(trigger).toHaveFocus();
});

test("stop shows progress while a still-starting session finishes, and ignores repeat clicks", async () => {
  const pending = deferred<null>();
  vi.mocked(commands.stopSession).mockReturnValue(pending.promise);
  const view = render(Monitor, { status: "InitializingAudio", devMode: false });
  await fireEvent.click(view.getByRole("button", { name: "Zatrzymaj" }));
  const busy = view.getByRole("button", { name: "Zatrzymywanie…" });
  expect(busy).toBeDisabled();
  expect(busy).toHaveAttribute("aria-busy", "true");
  await fireEvent.click(busy);
  expect(commands.stopSession).toHaveBeenCalledOnce();
  pending.resolve(null);
  expect(await view.findByRole("button", { name: "Zatrzymaj" })).toBeEnabled();
});

test("the latest session opens read-only from setup and returns focus to its entry point", async () => {
  sessionStore.sessionId = "last-session";
  sessionStore.ended = true;
  sessionStore.voicePackName = "Previous pack";
  vi.spyOn(commands, "readSessionLog").mockResolvedValue([
    {
      ts: "2026-10-04T10:00:00Z",
      level: "INFO",
      target: "gr_transcript",
      message: "clip played",
      fields: { text: "Final line" },
    },
  ]);
  const view = render(Page);
  // The menu positions itself from the trigger's box, which jsdom reports as empty.
  vi.spyOn(Element.prototype, "getBoundingClientRect").mockReturnValue(new DOMRect(10, 20, 28, 28));
  await fireEvent.click(view.getByRole("button", { name: "Więcej" }));
  await fireEvent.click(view.getByRole("menuitemradio", { name: "Ostatnia sesja" }));
  expect(view.getByRole("heading", { name: "Ostatnia sesja" })).toHaveFocus();
  expect(await view.findByText("Final line")).toBeInTheDocument();
  expect(view.queryByRole("button", { name: "Zatrzymaj" })).not.toBeInTheDocument();
  await fireEvent.click(view.getByRole("button", { name: "Wróć do ustawień sesji" }));
  expect(view.getByRole("button", { name: "Więcej" })).toHaveFocus();
});

test("the selected installed pack is updated, configured and removed from the session screen", async () => {
  vi.mocked(commands.listLibrary).mockResolvedValue([
    catalogItem({ name: "Game pack", installed: true, update_available: true }),
  ]);
  const update = vi.spyOn(commands, "updateVoicePackEntry").mockResolvedValue(true);
  const uninstall = vi.spyOn(commands, "uninstallVoicePackEntry").mockResolvedValue(null);
  const view = render(Page);

  const updateButton = await view.findByRole("button", { name: "Aktualizuj" });
  expect(view.getByRole("option", { name: "Game pack" })).toHaveAccessibleDescription(
    "Dostępna aktualizacja do v2.0.0",
  );
  expect(updateButton.previousElementSibling).toBe(
    view.getByRole("button", { name: "Uruchom sesję" }),
  );
  await fireEvent.click(updateButton);
  await waitFor(() => expect(update).toHaveBeenCalledWith("repo", "entry"));
  await waitFor(() => expect(commands.listVoicePacks).toHaveBeenCalledTimes(2));

  await fireEvent.click(view.getByRole("button", { name: "Ustawienia voicepacka" }));
  expect(goto).toHaveBeenLastCalledWith(ROUTES.libraryPackSettings("pack"));

  await fireEvent.click(view.getByRole("button", { name: "Usuń voicepack" }));
  await fireEvent.click(await view.findByRole("button", { name: "Usuń" }));
  await waitFor(() => expect(uninstall).toHaveBeenCalledWith("repo", "entry"));
  await waitFor(() => expect(commands.listVoicePacks).toHaveBeenCalledTimes(3));
});

test("a long pack list offers a filter that narrows the options", async () => {
  vi.mocked(commands.listVoicePacks).mockResolvedValue(
    Array.from({ length: 9 }, (_, i) => ({
      id: `pack-${i}`,
      name: i === 4 ? "Mafia II" : `Game ${i}`,
      preset: {},
      plugin: null,
    })) as VoicePack_Serialize[],
  );
  const view = render(Page);
  const filter = await view.findByRole("searchbox", { name: "Szukaj zainstalowanego voicepacka" });
  expect(view.getAllByRole("option")).toHaveLength(9);
  await fireEvent.input(filter, { target: { value: "mafia" } });
  expect(view.getAllByRole("option")).toHaveLength(1);
  expect(view.getByRole("option", { name: "Mafia II" })).toBeInTheDocument();
  await fireEvent.input(filter, { target: { value: "zzz" } });
  expect(view.queryAllByRole("option")).toHaveLength(0);
  expect(view.getByText("Żaden voicepack nie pasuje do „zzz”.")).toBeInTheDocument();
});

test("installed packs default to alphabetical order and can be sorted by installation", async () => {
  vi.mocked(commands.listVoicePacks).mockResolvedValue([
    { id: "latest", name: "Żubr" },
    { id: "previous", name: "Łowca" },
    { id: "oldest", name: "Las" },
  ] as VoicePack_Serialize[]);
  const view = render(Page);
  const rail = within(await view.findByRole("listbox", { name: "Zainstalowane voicepacki" }));
  const packNames = () =>
    rail.getAllByRole("option").map((pack) => pack.getAttribute("aria-label"));
  const sort = view.getByRole("combobox", { name: "Sortowanie zainstalowanych paczek" });

  expect(packNames()).toEqual(["Las", "Łowca", "Żubr"]);
  expect(rail.getByRole("option", { name: "Las", selected: true })).toBeInTheDocument();

  sort.focus();
  await fireEvent.keyDown(sort, { key: "ArrowDown" });
  const choices = view.getByRole("listbox", { name: "Sortowanie zainstalowanych paczek" });
  expect(
    within(choices).getByRole("option", { name: "Alfabetycznie A–Z", selected: true }),
  ).toBeInTheDocument();
  await fireEvent.keyDown(choices, { key: "ArrowDown" });
  await fireEvent.keyDown(choices, { key: "Enter" });

  expect(packNames()).toEqual(["Żubr", "Łowca", "Las"]);
  expect(rail.getByRole("option", { name: "Las", selected: true })).toBeInTheDocument();
  expect(sort).toHaveFocus();

  await fireEvent.click(sort);
  await fireEvent.click(view.getByRole("option", { name: "Alfabetycznie A–Z" }));
  expect(packNames()).toEqual(["Las", "Łowca", "Żubr"]);
});

test("a last-session pack that is no longer installed falls back to an installed one", async () => {
  vi.mocked(sessionStore.hydrate).mockImplementation(async () => {
    sessionStore.voicePackId = "removed-pack" as typeof sessionStore.voicePackId;
  });
  const view = render(Page);
  await waitFor(() =>
    expect(view.getByRole("option", { name: "Game pack" })).toHaveAttribute(
      "aria-selected",
      "true",
    ),
  );
  expect(view.getByRole("heading", { level: 1, name: "Game pack" })).toBeInTheDocument();
  expect(view.queryByRole("heading", { name: "Wybierz VoicePack" })).not.toBeInTheDocument();
});

test("the selected voicepack's extra requirements are shown on the session screen", async () => {
  vi.mocked(commands.listLibrary).mockResolvedValue([
    catalogItem({
      name: "Game pack",
      installed: true,
      requirements: [
        { name: "INFO", description: "Napisy mają być z tłem i ustawione na 100%.", url: null },
        { name: "Mod", description: "Zainstaluj mod.", url: "https://example.com/mod" },
      ],
    }),
  ]);
  const view = render(Page);
  const section = await view.findByRole("region", { name: "Wymagania dodatkowe" });
  expect(section).toHaveTextContent("Przed uruchomieniem sesji");
  expect(section).not.toHaveTextContent("INFO");
  await fireEvent.click(within(section).getByRole("button", { name: /Przed uruchomieniem sesji/ }));
  expect(section).toHaveTextContent("INFO");
  expect(section).toHaveTextContent("Napisy mają być z tłem i ustawione na 100%.");
  vi.mocked(openUrl).mockResolvedValue();
  await fireEvent.click(within(section).getByRole("button", { name: "Otwórz Mod w przeglądarce" }));
  expect(openUrl).toHaveBeenCalledWith("https://example.com/mod");
});
