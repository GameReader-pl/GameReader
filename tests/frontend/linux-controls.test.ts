import { beforeEach, expect, test, vi } from "vitest";
import { fireEvent, render, waitFor } from "@testing-library/svelte";
import Details from "#lib/components/library/game-detail-panel.svelte";
import Sound from "../../src/routes/settings/sound/+page.svelte";
import Overlay from "../../src/routes/settings/overlay/+page.svelte";
import { commands, type PlatformCapabilities } from "#lib/bindings.ts";
import { settingsStore } from "#lib/stores/settings.svelte.ts";
import { myLibraryStore } from "#lib/stores/library.svelte.ts";
import { goto } from "$app/navigation";
import { ROUTES } from "#lib/routes.ts";
import { allSettings } from "./settings-fixture";
import { catalogItem } from "./catalog-fixture";
import {
  clearPlatform,
  linuxCapabilities,
  linuxOverlayCapabilities,
  usePlatform,
  windowsCapabilities,
} from "./platform-fixture";
import { deferred } from "./deferred";

vi.mock("$app/navigation", () => ({ goto: vi.fn() }));

beforeEach(() => {
  settingsStore.state = allSettings();
  settingsStore.loaded = true;
  myLibraryStore.items = [];
  myLibraryStore.busy = {};
  myLibraryStore.progress = {};
  vi.spyOn(commands, "getPlatformCapabilities").mockResolvedValue(windowsCapabilities());
  vi.spyOn(commands, "listAudioOutputDevices").mockResolvedValue([]);
  vi.spyOn(commands, "updateSoundSettings").mockImplementation(async (value) => value as never);
  vi.spyOn(commands, "updateOverlaySettings").mockImplementation(async (value) => value as never);
});

test("Linux Library can open a HOOK-only pack in Session without a capability check", async () => {
  usePlatform(linuxCapabilities());
  const view = render(Details, {
    item: catalogItem({ installed: true, has_preset: false, has_plugin: true }),
    store: myLibraryStore,
  });

  expect(view.queryByRole("alert")).toBeNull();
  const open = view.getByRole("button", { name: "Pokaż paczkę w Sesji" });
  expect(view.getAllByRole("button")).toEqual([open]);
  await fireEvent.click(open);
  expect(goto).toHaveBeenCalledWith(ROUTES.session, { state: { voicePackId: "pack" } });
  expect(commands.getPlatformCapabilities).not.toHaveBeenCalled();
});

test("Linux sound settings disable ducking and keep the saved level visible", () => {
  usePlatform(linuxCapabilities());
  const view = render(Sound);

  const ducking = view.getByRole("switch", { name: "Wyciszenie pod lektor" });
  expect(ducking).toBeDisabled();
  expect(ducking).toHaveAttribute("aria-checked", "true");
  expect(view.getByText(/Niedostępne na tej platformie/)).toBeInTheDocument();
  expect(view.queryByText("Poziom wyciszenia")).not.toBeInTheDocument();
  expect(view.getByText(/Zapisany poziom 50%/)).toBeInTheDocument();
  expect(view.getByRole("switch", { name: "Dźwięki interfejsu" })).toBeEnabled();
});

test("Linux overlay settings use the backend reason and disable every control", async () => {
  usePlatform(linuxCapabilities());
  const view = render(Overlay);

  expect(view.getByText("Nakładka nie jest dostępna w tej sesji")).toBeInTheDocument();
  expect(
    view.getByText(/Ta sesja Wayland nie udostępnia osiągalnego ekranu XWayland/),
  ).toBeInTheDocument();
  expect(view.getByText(/Zapisane ustawienia pozostają bez zmian/)).toBeInTheDocument();
  for (const control of view.getAllByRole("switch")) expect(control).toBeDisabled();
  const external = view.getByRole("button", { name: /Zewnętrzna/ });
  expect(external).toBeDisabled();
  await fireEvent.click(external);
  expect(commands.updateOverlaySettings).not.toHaveBeenCalled();

  vi.mocked(commands.getPlatformCapabilities).mockResolvedValue(linuxOverlayCapabilities());
  await fireEvent.click(view.getByRole("button", { name: "Sprawdź ponownie" }));
  await waitFor(() => expect(commands.getPlatformCapabilities).toHaveBeenCalledTimes(1));
  await waitFor(() =>
    expect(view.queryByText("Nakładka nie jest dostępna w tej sesji")).toBeNull(),
  );
  expect(view.getByText("Nakładka wymaga źródła typu monitor")).toBeInTheDocument();
});

test("a pending capability read never claims the overlay is unsupported", async () => {
  clearPlatform();
  const report = deferred<PlatformCapabilities>();
  vi.mocked(commands.getPlatformCapabilities).mockReturnValueOnce(report.promise);
  const view = render(Overlay);

  expect(view.getByText("Sprawdzanie możliwości platformy…")).toBeInTheDocument();
  expect(view.queryByText("Nakładka nie jest dostępna w tej sesji")).toBeNull();
  for (const control of view.getAllByRole("switch")) expect(control).toBeDisabled();

  report.resolve(linuxCapabilities());
  expect(await view.findByText("Nakładka nie jest dostępna w tej sesji")).toBeInTheDocument();
});
