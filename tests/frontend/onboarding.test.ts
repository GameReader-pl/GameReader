import { beforeEach, expect, test, vi } from "vitest";
import { fireEvent, render, within } from "@testing-library/svelte";
import { tick } from "svelte";
import Wizard from "#lib/components/onboarding-wizard.svelte";
import Palette from "#lib/components/launcher/command-palette.svelte";
import { onboardingStore } from "#lib/stores/onboarding.svelte.ts";
import { commandPaletteOpen } from "#lib/stores/ui-overlay.svelte.ts";

vi.mock("$app/navigation", () => ({ goto: vi.fn() }));

const DONE_KEY = "gamereader.onboarding.done";
const LEGAL_KEY = "gamereader.onboarding.legal";

beforeEach(() => {
  onboardingStore.consume();
  commandPaletteOpen.set(false);
});

/** jsdom has no layout, so expose the dialog descendants as visible to the trap. */
function markVisible(dialog: HTMLElement) {
  for (const el of dialog.querySelectorAll<HTMLElement>("*")) {
    Object.defineProperty(el, "offsetParent", { value: dialog, configurable: true });
  }
}

async function acceptLegal(view: { container: HTMLElement }) {
  const screen = within(view.container);
  const accept = screen.getByRole("button", { name: "Akceptuję i uruchamiam" });
  expect(accept).toBeDisabled();
  const checkbox = screen.getByRole("checkbox");
  expect(checkbox).toBeDisabled();
  const scroll = screen.getByText("DOKUMENTACJA PRAWNO-TECHNICZNA").parentElement!;
  Object.defineProperties(scroll, {
    scrollHeight: { value: 1000 },
    clientHeight: { value: 200 },
  });
  scroll.scrollTop = 800;
  await fireEvent.scroll(scroll);
  expect(checkbox).toBeEnabled();
  await fireEvent.click(checkbox);
  await fireEvent.click(accept);
}

test("first-run consent unlocks the illustrated three-step guide and persists completion", async () => {
  const view = render(Wizard);
  const legalHeading = view.getByRole("heading", { name: "Oświadczenie prawne" });
  expect(legalHeading).toBeInTheDocument();
  // SvelteKit's route reset would otherwise move focus to <body> after mount.
  expect((legalHeading as HTMLHeadingElement).autofocus).toBe(true);
  await tick();
  expect(document.activeElement).toBe(legalHeading);
  await fireEvent.keyDown(view.getByRole("dialog"), { key: "Escape" });
  expect(view.getByRole("dialog")).toBeInTheDocument();
  await acceptLegal(view);

  expect(localStorage.getItem(LEGAL_KEY)).toBe("1");
  expect(localStorage.getItem(DONE_KEY)).toBeNull();
  expect(view.getByRole("heading", { name: "Witaj w GameReader" })).toBeInTheDocument();
  expect(view.getByRole("region", { name: "Poradnik krok po kroku" })).toBeInTheDocument();
  expect(view.getByText("Krok 1 z 4")).toBeInTheDocument();
  expect(view.getByRole("heading", { name: "Otwórz Bibliotekę" })).toBeInTheDocument();

  // The old sound, close-behaviour and repository setup steps are gone.
  expect(view.queryByRole("slider")).not.toBeInTheDocument();
  expect(view.queryByRole("heading", { name: "Dźwięk" })).not.toBeInTheDocument();
  expect(view.queryByRole("heading", { name: "Zachowanie" })).not.toBeInTheDocument();
  expect(view.queryByRole("heading", { name: "Repozytorium" })).not.toBeInTheDocument();

  await tick();
  expect(document.activeElement).toBe(view.getByRole("heading", { name: "Witaj w GameReader" }));

  // Step through the illustrated guide, including one step back.
  await fireEvent.click(view.getByRole("button", { name: "Dalej" }));
  expect(view.getByRole("heading", { name: "Pobierz lektora" })).toBeInTheDocument();
  expect(
    view.getByText(
      /W zakładce Sesja otwórz menu ⋯ nad listą paczek i wybierz „Importuj paczkę ZIP”/,
    ),
  ).toBeInTheDocument();
  await fireEvent.click(view.getByRole("button", { name: "Wstecz" }));
  expect(view.getByRole("heading", { name: "Otwórz Bibliotekę" })).toBeInTheDocument();
  for (const title of ["Pobierz lektora", "Wybierz go w Sesji", "Wskaż okno gry i graj"]) {
    await fireEvent.click(view.getByRole("button", { name: "Dalej" }));
    expect(view.getByRole("heading", { name: title })).toBeInTheDocument();
  }
  await fireEvent.click(view.getByRole("button", { name: "Dalej" }));
  expect(view.getByRole("heading", { name: "Wszystko gotowe" })).toBeInTheDocument();
  expect(view.getByRole("img", { name: "Naklejka dzielnego gracza" })).toBeInTheDocument();
  await fireEvent.click(view.getByRole("button", { name: "Wstecz" }));
  expect(view.getByRole("heading", { name: "Wskaż okno gry i graj" })).toBeInTheDocument();
  await fireEvent.click(view.getByRole("button", { name: "Dalej" }));

  const library = view.getByRole("link", { name: /Otwórz Bibliotekę/ });
  expect(library).toHaveAttribute("href", "/library");
  library.addEventListener("click", (event) => event.preventDefault(), { once: true });
  await fireEvent.click(library);

  expect(localStorage.getItem(DONE_KEY)).toBe("1");
  expect(localStorage.getItem(LEGAL_KEY)).toBe("1");
  expect(view.queryByRole("heading")).not.toBeInTheDocument();
});

test("accepted legal consent survives an interrupted first run without marking it complete", async () => {
  const first = render(Wizard);
  await acceptLegal(first);
  expect(localStorage.getItem(LEGAL_KEY)).toBe("1");
  expect(localStorage.getItem(DONE_KEY)).toBeNull();
  first.unmount();

  const second = render(Wizard);
  expect(second.getByRole("heading", { name: "Witaj w GameReader" })).toBeInTheDocument();
  expect(second.queryByRole("heading", { name: "Oświadczenie prawne" })).not.toBeInTheDocument();
  expect(localStorage.getItem(DONE_KEY)).toBeNull();
});

test("completed setup stays hidden and declining first-run consent closes the window", async () => {
  localStorage.setItem(DONE_KEY, "1");
  const hidden = render(Wizard);
  expect(hidden.queryByRole("heading")).not.toBeInTheDocument();
  hidden.unmount();

  localStorage.clear();
  const close = vi.spyOn(window, "close").mockImplementation(() => {});
  const view = render(Wizard);
  await fireEvent.click(view.getByRole("button", { name: "Nie akceptuję — zamykam" }));
  expect(close).toHaveBeenCalledOnce();
  expect(localStorage.getItem(LEGAL_KEY)).toBeNull();
  expect(localStorage.getItem(DONE_KEY)).toBeNull();
});

test("replay opens the guide without the legal step and never changes consent data", async () => {
  localStorage.setItem(DONE_KEY, "1");
  localStorage.setItem(LEGAL_KEY, "1");
  const storedDone = localStorage.getItem(DONE_KEY);
  const storedLegal = localStorage.getItem(LEGAL_KEY);

  const view = render(Wizard);
  expect(view.queryByRole("heading")).not.toBeInTheDocument();
  onboardingStore.show();
  await tick();
  await tick();

  expect(view.getByRole("heading", { name: "Witaj w GameReader" })).toBeInTheDocument();
  expect(view.queryByRole("heading", { name: "Oświadczenie prawne" })).not.toBeInTheDocument();
  expect(view.getByText("Powtórka przewodnika")).toBeInTheDocument();

  await fireEvent.keyDown(view.getByRole("dialog"), { key: "Escape" });
  expect(view.queryByRole("dialog")).not.toBeInTheDocument();
  expect(localStorage.getItem(DONE_KEY)).toBe(storedDone);
  expect(localStorage.getItem(LEGAL_KEY)).toBe(storedLegal);

  onboardingStore.show();
  await tick();
  for (let i = 0; i < 4; i += 1) {
    await fireEvent.click(view.getByRole("button", { name: "Dalej" }));
  }
  await fireEvent.click(view.getByRole("button", { name: "Zamknij" }));
  expect(view.queryByRole("dialog")).not.toBeInTheDocument();
  expect(localStorage.getItem(DONE_KEY)).toBe(storedDone);
  expect(localStorage.getItem(LEGAL_KEY)).toBe(storedLegal);
});

test("replay requests never displace an unfinished first run", async () => {
  const view = render(Wizard);
  expect(view.getByRole("heading", { name: "Oświadczenie prawne" })).toBeInTheDocument();

  onboardingStore.show();
  await tick();
  expect(view.getByRole("heading", { name: "Oświadczenie prawne" })).toBeInTheDocument();
  expect(view.queryByText("Powtórka przewodnika")).not.toBeInTheDocument();

  await acceptLegal(view);
  expect(view.getByRole("heading", { name: "Witaj w GameReader" })).toBeInTheDocument();
  onboardingStore.show();
  await tick();
  expect(view.getByRole("heading", { name: "Witaj w GameReader" })).toBeInTheDocument();
  expect(view.queryByText("Powtórka przewodnika")).not.toBeInTheDocument();
  expect(localStorage.getItem(DONE_KEY)).toBeNull();
});

test("the onboarding modal owns the shortcut layer and keeps focus inside", async () => {
  const wizard = render(Wizard);
  const palette = render(Palette);
  const dialog = wizard.getByRole("dialog");
  await tick();

  expect(dialog.contains(document.activeElement)).toBe(true);
  await fireEvent.keyDown(document, { key: "k", ctrlKey: true });
  expect(palette.queryByRole("dialog", { name: "Paleta poleceń" })).not.toBeInTheDocument();
  expect(dialog.contains(document.activeElement)).toBe(true);

  await fireEvent.keyDown(document, { key: "k", metaKey: true });
  expect(palette.queryByRole("dialog", { name: "Paleta poleceń" })).not.toBeInTheDocument();
  expect(dialog.contains(document.activeElement)).toBe(true);

  // Releasing the modal returns shortcut ownership to the shell.
  wizard.unmount();
  await tick();
  await fireEvent.keyDown(document, { key: "k", ctrlKey: true });
  expect(palette.getByRole("dialog", { name: "Paleta poleceń" })).toBeInTheDocument();
});

test("Tab and Shift+Tab stay inside the legal consent dialog", async () => {
  const view = render(Wizard);
  const dialog = view.getByRole("dialog");
  await tick();
  markVisible(dialog);

  const scroll = view.getByRole("region", { name: "Treść oświadczenia prawno-technicznego" });
  const decline = view.getByRole("button", { name: "Nie akceptuję — zamykam" });
  scroll.focus();
  await fireEvent.keyDown(scroll, { key: "Tab", shiftKey: true });
  expect(document.activeElement).toBe(decline);
  await fireEvent.keyDown(decline, { key: "Tab" });
  expect(document.activeElement).toBe(scroll);
});

test("standalone replay traps Tab and restores the triggering element", async () => {
  localStorage.setItem(DONE_KEY, "1");
  localStorage.setItem(LEGAL_KEY, "1");
  const trigger = document.createElement("button");
  trigger.textContent = "Otwórz przewodnik";
  document.body.append(trigger);
  trigger.focus();

  const view = render(Wizard);
  expect(view.queryByRole("dialog")).not.toBeInTheDocument();
  onboardingStore.show();
  await tick();
  await tick();
  const dialog = view.getByRole("dialog");
  markVisible(dialog);

  const close = view.getByRole("button", { name: "Zamknij przewodnik" });
  const next = view.getByRole("button", { name: "Dalej" });
  close.focus();
  await fireEvent.keyDown(close, { key: "Tab", shiftKey: true });
  expect(document.activeElement).toBe(next);
  await fireEvent.keyDown(next, { key: "Tab" });
  expect(document.activeElement).toBe(close);

  await fireEvent.keyDown(dialog, { key: "Escape" });
  await tick();
  expect(view.queryByRole("dialog")).not.toBeInTheDocument();
  expect(document.activeElement).toBe(trigger);
  trigger.remove();
});
