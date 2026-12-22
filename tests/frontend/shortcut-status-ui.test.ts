import { beforeEach, expect, test, vi } from "vitest";
import { fireEvent, render, waitFor, within } from "@testing-library/svelte";
import Shortcuts from "../../src/routes/settings/shortcuts/+page.svelte";
import { commands, events, type ShortcutStatus } from "#lib/bindings.ts";
import { settingsStore } from "#lib/stores/settings.svelte.ts";
import { shortcutStatusStore } from "#lib/stores/shortcut-status.svelte.ts";
import { allSettings } from "./settings-fixture";
import {
  clearPlatform,
  linuxCapabilities,
  usePlatform,
  windowsCapabilities,
} from "./platform-fixture";
import {
  allRegisteredShortcutStatus,
  shortcutBinding,
  shortcutStatus,
} from "./shortcut-status-fixture";
import { deferred } from "./deferred";

beforeEach(() => {
  shortcutStatusStore.dispose();
  settingsStore.state = allSettings();
  settingsStore.loaded = true;
  settingsStore.error = null;
  usePlatform(windowsCapabilities());
  vi.spyOn(commands, "getPlatformCapabilities").mockResolvedValue(windowsCapabilities());
  vi.spyOn(events.shortcutsStatusChanged, "listen").mockResolvedValue(vi.fn());
  vi.spyOn(commands, "getShortcutStatus").mockResolvedValue(allRegisteredShortcutStatus());
  vi.spyOn(commands, "retryShortcutRegistration").mockResolvedValue(null);
  vi.spyOn(commands, "updateShortcutsSettings").mockImplementation(async (s) => s);
});

test("active status is visible per action and the saved editors stay editable", async () => {
  const view = render(Shortcuts);

  expect(await view.findByText("Skróty globalne są aktywne")).toBeInTheDocument();
  expect(view.getAllByText("Aktywny")).toHaveLength(8);
  expect(view.getByRole("button", { name: "Page Up" })).toBeEnabled();
  expect(view.getByText(/Kanał: sterownik systemowy/)).toBeInTheDocument();
});

test("native shortcuts say that other programs keep the keys", async () => {
  const view = render(Shortcuts);
  expect(
    await view.findByText(/W innych programach te klawisze działają normalnie/),
  ).toBeInTheDocument();
});

test("portal shortcuts make no claim about when the keys are held", async () => {
  usePlatform(linuxCapabilities());
  vi.mocked(commands.getShortcutStatus).mockResolvedValue(
    allRegisteredShortcutStatus({ backend: "portal" }),
  );
  const view = render(Shortcuts);

  expect(await view.findByText("Skróty globalne są aktywne")).toBeInTheDocument();
  expect(view.queryByText(/tylko podczas sesji/)).toBeNull();
});

test("a pending status read stays neutral and never claims active shortcuts", async () => {
  const report = deferred<ShortcutStatus>();
  vi.mocked(commands.getShortcutStatus).mockReturnValueOnce(report.promise);
  const view = render(Shortcuts);

  expect(await view.findByText("Sprawdzanie stanu rejestracji skrótów…")).toBeInTheDocument();
  expect(view.queryByText("Aktywny")).toBeNull();

  report.resolve(allRegisteredShortcutStatus());
  expect(await view.findByText("Skróty globalne są aktywne")).toBeInTheDocument();
});

test("pending portal status does not claim support or erase saved bindings", async () => {
  const pending = shortcutStatus(
    [
      shortcutBinding("ShowSession", "Home", "pending", {
        reason: "waiting for the desktop portal to approve the shortcuts",
      }),
      shortcutBinding("VolumeUp", "PageUp", "pending", {
        reason: "waiting for the desktop portal to approve the shortcuts",
      }),
    ],
    {
      backend: "portal",
      state: "pending",
      reason: "waiting for the desktop portal to approve the shortcuts",
    },
  );
  vi.mocked(commands.getShortcutStatus).mockResolvedValue(pending);
  const view = render(Shortcuts);

  expect(await view.findByText("Rejestrowanie skrótów…")).toBeInTheDocument();
  expect(view.queryByText("Skróty globalne są aktywne")).toBeNull();
  expect(view.getAllByText(/Portal pulpitu czeka na zatwierdzenie skrótów/).length).toBeGreaterThan(
    0,
  );
  expect(view.getByRole("button", { name: "Page Up" })).toBeEnabled();
  expect(settingsStore.state?.shortcuts.bindings[0].accelerator).toBe("PageUp");
});

test("partial registration names the failed row and retries through the backend", async () => {
  const partial = shortcutStatus(
    [
      shortcutBinding("ShowSession", "Home", "registered"),
      shortcutBinding("VolumeUp", "PageUp", "failed", {
        reason: "the desktop portal did not approve this shortcut",
      }),
    ],
    {
      backend: "portal",
      state: "partial",
      reason: "the desktop portal did not bind any of the requested shortcuts",
    },
  );
  vi.mocked(commands.getShortcutStatus).mockResolvedValueOnce(partial);
  const view = render(Shortcuts);

  expect(await view.findByText("Część skrótów nie działa")).toBeInTheDocument();
  const volumeUp = view.getByRole("region", { name: "Głośniej" });
  expect(within(volumeUp).getByText("Nieaktywny")).toBeInTheDocument();
  expect(
    within(volumeUp).getByText("Portal pulpitu nie zatwierdził tego skrótu."),
  ).toBeInTheDocument();

  await fireEvent.click(view.getByRole("button", { name: "Ponów rejestrację" }));
  await waitFor(() => expect(commands.retryShortcutRegistration).toHaveBeenCalledOnce());
  expect(commands.getShortcutStatus).toHaveBeenCalledTimes(2);
});

test("a failed portal attempt explains the rejection and keeps the saved accelerator", async () => {
  const failed = shortcutStatus(
    [
      shortcutBinding("VolumeUp", "PageUp", "failed", {
        reason: "the shortcut request was cancelled in the desktop portal",
      }),
    ],
    {
      backend: "portal",
      state: "failed",
      reason: "the shortcut request was cancelled in the desktop portal",
    },
  );
  vi.mocked(commands.getShortcutStatus).mockResolvedValue(failed);
  const view = render(Shortcuts);

  expect(await view.findByText("Skróty globalne nie są aktywne")).toBeInTheDocument();
  expect(
    view.getAllByText(/Żądanie zostało anulowane lub odrzucone w portalu pulpitu/).length,
  ).toBeGreaterThan(0);
  expect(view.queryByText("Aktywny")).toBeNull();
  expect(view.getByRole("button", { name: "Page Up" })).toBeEnabled();
  expect(view.getByRole("button", { name: "Ponów rejestrację" })).toBeInTheDocument();
});

test("unsupported Wayland portal is a precise limitation, not a false fallback", async () => {
  const unsupported = shortcutStatus(
    [
      shortcutBinding("VolumeUp", "PageUp", "unsupported", {
        reason:
          "this desktop's portal does not implement GlobalShortcuts; GNOME 48+ or KDE Plasma 5.27+ is required for Wayland global shortcuts",
      }),
    ],
    {
      backend: "unsupported",
      state: "unsupported",
      reason:
        "this desktop's portal does not implement GlobalShortcuts; GNOME 48+ or KDE Plasma 5.27+ is required for Wayland global shortcuts",
    },
  );
  vi.mocked(commands.getShortcutStatus).mockResolvedValue(unsupported);
  const view = render(Shortcuts);

  expect(await view.findByText("Skróty globalne są niedostępne w tej sesji")).toBeInTheDocument();
  expect(view.getAllByText(/nie obsługuje interfejsu GlobalShortcuts/).length).toBeGreaterThan(0);
  expect(view.getByText(/Kanał: brak kanału rejestracji/)).toBeInTheDocument();
  expect(view.getByRole("button", { name: "Page Up" })).toBeEnabled();
  expect(view.getByRole("button", { name: "Ponów rejestrację" })).toBeInTheDocument();
});

test("portal triggers that differ from saved accelerators are called out", async () => {
  const status = shortcutStatus(
    [
      shortcutBinding("VolumeUp", "CommandOrControl+Shift+KeyK", "registered", {
        active_trigger: "Ctrl+Shift+K",
      }),
      shortcutBinding("ToggleOverlay", "Alt+D", "registered", {
        active_trigger: "Ctrl+Alt+D",
      }),
    ],
    { backend: "portal", state: "active" },
  );
  vi.mocked(commands.getShortcutStatus).mockResolvedValue(status);
  const view = render(Shortcuts);

  expect(
    await view.findByText("Skróty są zarejestrowane, ale system przypisał inne klawisze"),
  ).toBeInTheDocument();
  const volumeUp = view.getByRole("region", { name: "Głośniej" });
  expect(within(volumeUp).getByText("Aktywny skrót: Ctrl+Shift+K")).toBeInTheDocument();
  expect(within(volumeUp).queryByText(/nie został przyjęty/)).toBeNull();

  const overlay = view.getByRole("region", { name: "Pokaż/ukryj nakładkę" });
  expect(
    within(overlay).getByText(
      "System przypisał inny skrót: Ctrl+Alt+D. Zapisany skrót Alt + D nie został przyjęty.",
    ),
  ).toBeInTheDocument();
});

test("a failed status read never implies support and recovers on refresh", async () => {
  vi.mocked(commands.getShortcutStatus)
    .mockRejectedValueOnce("portal service unavailable")
    .mockResolvedValueOnce(allRegisteredShortcutStatus());
  const view = render(Shortcuts);

  expect(
    await view.findByText("Nie udało się odczytać stanu rejestracji skrótów"),
  ).toBeInTheDocument();
  expect(view.queryByText("Aktywny")).toBeNull();
  expect(view.getByRole("button", { name: "Page Up" })).toBeEnabled();

  await fireEvent.click(view.getByRole("button", { name: "Sprawdź ponownie" }));
  expect(await view.findByText("Skróty globalne są aktywne")).toBeInTheDocument();
});

test("retry command failures stay visible and do not alter saved bindings", async () => {
  const failed = shortcutStatus(
    [shortcutBinding("VolumeUp", "PageUp", "failed", { reason: "denied" })],
    { backend: "portal", state: "failed", reason: "the user denied the portal dialog" },
  );
  vi.mocked(commands.getShortcutStatus).mockResolvedValue(failed);
  vi.mocked(commands.retryShortcutRegistration).mockRejectedValueOnce("database unavailable");
  const view = render(Shortcuts);

  await view.findByText("Skróty globalne nie są aktywne");
  await fireEvent.click(view.getByRole("button", { name: "Ponów rejestrację" }));
  expect(
    await view.findByText("Nie udało się ponowić rejestracji: database unavailable"),
  ).toBeInTheDocument();
  expect(view.getByRole("button", { name: "Page Up" })).toBeEnabled();
  expect(settingsStore.state?.shortcuts.bindings[0].accelerator).toBe("PageUp");
});

test("Linux overlay blockers name the backend reason next to each dependent shortcut", async () => {
  usePlatform(linuxCapabilities());
  vi.mocked(commands.getShortcutStatus).mockResolvedValue(allRegisteredShortcutStatus());
  const view = render(Shortcuts);

  await view.findByText("Skróty globalne są aktywne");
  const notes = view.getAllByRole("note");
  expect(notes).toHaveLength(2);
  for (const note of notes) {
    expect(note).toHaveTextContent(/Ta sesja Wayland nie udostępnia osiągalnego ekranu XWayland/);
    expect(within(note).getByRole("link", { name: "Szczegóły nakładki" })).toHaveAttribute(
      "href",
      "/settings/overlay",
    );
  }
});

test("Windows does not show a Linux overlay blocker", async () => {
  usePlatform(windowsCapabilities());
  const view = render(Shortcuts);

  await view.findByText("Skróty globalne są aktywne");
  expect(view.queryByRole("note")).toBeNull();
  expect(view.queryByText(/XWayland/)).toBeNull();
});

test("a failed platform capability read never invents an overlay blocker", async () => {
  clearPlatform();
  vi.mocked(commands.getPlatformCapabilities).mockRejectedValueOnce("platform probe failed");
  const view = render(Shortcuts);

  expect(
    await view.findByText(/Nie udało się odczytać możliwości tej platformy/),
  ).toBeInTheDocument();
  expect(view.queryByRole("note")).toBeNull();
  expect(view.getByRole("button", { name: "Spróbuj ponownie" })).toBeInTheDocument();
});

test("listener failure keeps a pending snapshot visible and the recovery restores live updates", async () => {
  const pending = shortcutStatus(
    [shortcutBinding("VolumeUp", "PageUp", "pending", { reason: "waiting" })],
    { backend: "portal", state: "pending", reason: "waiting for the desktop portal" },
  );
  vi.mocked(commands.getShortcutStatus).mockResolvedValue(pending);
  const listen = vi.mocked(events.shortcutsStatusChanged).listen;
  listen.mockRejectedValueOnce("event bridge unavailable");
  vi.spyOn(console, "warn").mockImplementation(() => {});

  const view = render(Shortcuts);
  expect(await view.findByText("Rejestrowanie skrótów…")).toBeInTheDocument();
  expect(view.getByText("Nie można nasłuchiwać zmian stanu skrótów")).toBeInTheDocument();

  await fireEvent.click(view.getByRole("button", { name: "Przywróć nasłuchiwanie" }));
  await waitFor(() => expect(listen).toHaveBeenCalledTimes(2));
  expect(view.queryByText("Nie można nasłuchiwać zmian stanu skrótów")).toBeNull();

  vi.mocked(events.shortcutsStatusChanged.listen).mock.calls[1][0]({
    payload: allRegisteredShortcutStatus(),
  } as never);
  expect(await view.findByText("Skróty globalne są aktywne")).toBeInTheDocument();
  expect(settingsStore.state?.shortcuts.bindings[0].accelerator).toBe("PageUp");
});

test("an initial snapshot and listener failure both recover through the visible retry", async () => {
  vi.mocked(commands.getShortcutStatus)
    .mockRejectedValueOnce("portal service unavailable")
    .mockResolvedValueOnce(allRegisteredShortcutStatus());
  const listen = vi.mocked(events.shortcutsStatusChanged).listen;
  listen.mockRejectedValueOnce("event bridge unavailable");
  vi.spyOn(console, "warn").mockImplementation(() => {});

  const view = render(Shortcuts);
  expect(
    await view.findByText("Nie udało się odczytać stanu rejestracji skrótów"),
  ).toBeInTheDocument();
  expect(view.getByText("Nie można nasłuchiwać zmian stanu skrótów")).toBeInTheDocument();

  await fireEvent.click(view.getByRole("button", { name: "Przywróć nasłuchiwanie" }));
  expect(await view.findByText("Skróty globalne są aktywne")).toBeInTheDocument();
  expect(view.queryByText("Nie można nasłuchiwać zmian stanu skrótów")).toBeNull();
  expect(listen).toHaveBeenCalledTimes(2);
});

test("an unprovable portal trigger description shows the reported value without claiming rejection", async () => {
  const status = shortcutStatus(
    [
      shortcutBinding("VolumeUp", "CommandOrControl+Shift+KeyK", "registered", {
        active_trigger: "Strg+Umschalt+K",
      }),
    ],
    { backend: "portal", state: "active" },
  );
  vi.mocked(commands.getShortcutStatus).mockResolvedValue(status);
  const view = render(Shortcuts);

  expect(await view.findByText("Skróty globalne są aktywne")).toBeInTheDocument();
  const volumeUp = view.getByRole("region", { name: "Głośniej" });
  expect(
    within(volumeUp).getByText(
      "Portal zgłasza skrót: Strg+Umschalt+K. Nie można jednoznacznie potwierdzić, czy odpowiada on zapisanemu skrótowi Ctrl + Shift + K.",
    ),
  ).toBeInTheDocument();
  expect(within(volumeUp).queryByText(/nie został przyjęty/)).toBeNull();
});
