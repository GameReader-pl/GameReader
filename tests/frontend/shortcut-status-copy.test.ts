import { expect, test } from "vitest";
import {
  comparePortalTrigger,
  normalizeAccelerator,
  portalTriggerDiffers,
  shortcutBackendLabel,
  shortcutBindingStateLabel,
  shortcutScopeNote,
  translateOverlayReason,
  translateShortcutReason,
} from "#lib/utils/shortcut-status.ts";

test("normalizes Tauri accelerators and portal trigger descriptions", () => {
  expect(normalizeAccelerator("CommandOrControl+Shift+KeyK")).toBe(
    normalizeAccelerator("Ctrl+Shift+K"),
  );
  expect(normalizeAccelerator("PageUp")).toBe(normalizeAccelerator("Page Up"));
  expect(normalizeAccelerator("PageUp")).toBe(normalizeAccelerator("Page_Up"));
  expect(normalizeAccelerator("PageUp")).toBe(normalizeAccelerator("Prior"));
  expect(normalizeAccelerator("PageDown")).toBe(normalizeAccelerator("Next"));
  expect(normalizeAccelerator("Ctrl+Equal")).toBe(normalizeAccelerator("Ctrl+="));
  expect(normalizeAccelerator("Numpad5")).toBe(normalizeAccelerator("Num 5"));
  expect(normalizeAccelerator("Numpad5")).toBe(normalizeAccelerator("KP_5"));
  expect(normalizeAccelerator("AudioVolumeUp")).toBe(normalizeAccelerator("Volume Up"));
  expect(normalizeAccelerator("Alt+D")).toBe(normalizeAccelerator("Alt+D"));
  expect(normalizeAccelerator("Meta+K")).toBe(normalizeAccelerator("Super+K"));
  expect(normalizeAccelerator("Ctrl+K")).not.toBe(normalizeAccelerator("Ctrl+Alt+K"));
});

test("compares portal triggers without inventing a rejection for equivalent labels", () => {
  expect(portalTriggerDiffers("CommandOrControl+Shift+KeyK", "Ctrl+Shift+K")).toBe(false);
  expect(comparePortalTrigger("CommandOrControl+Shift+KeyK", "Ctrl+Shift+K")).toBe("same");
  expect(portalTriggerDiffers("Alt+D", "Ctrl+Alt+D")).toBe(true);
  expect(comparePortalTrigger("Alt+D", "Ctrl+Alt+D")).toBe("different");
  expect(portalTriggerDiffers("Alt+D", null)).toBe(false);
  expect(portalTriggerDiffers("Alt+D", "")).toBe(false);
});

test("unrecognized portal formatting is unprovable, not a rejection claim", () => {
  expect(comparePortalTrigger("Alt+D", "Umschalt+Alt+D")).toBe("unprovable");
  expect(portalTriggerDiffers("Alt+D", "Umschalt+Alt+D")).toBe(false);
  expect(comparePortalTrigger("Alt+D", "Dead_Circumflex")).toBe("unprovable");
  expect(portalTriggerDiffers("Alt+D", "Dead_Circumflex")).toBe(false);
  expect(comparePortalTrigger("Ctrl+Equal", "Ctrl++")).toBe("unprovable");
});

test("translates known shortcut reasons and preserves unknown backend detail", () => {
  expect(
    translateShortcutReason("waiting for the desktop portal to approve the shortcuts"),
  ).toContain("Portal pulpitu czeka na zatwierdzenie skrótów");
  expect(
    translateShortcutReason(
      "this desktop's portal does not implement GlobalShortcuts; GNOME 48+ is required",
    ),
  ).toContain("nie obsługuje interfejsu GlobalShortcuts");
  expect(translateShortcutReason("the desktop portal did not approve this shortcut")).toBe(
    "Portal pulpitu nie zatwierdził tego skrótu.",
  );
  expect(translateShortcutReason("unexpected portal failure")).toBe(
    "Backend zgłosił problem: unexpected portal failure",
  );
  expect(translateShortcutReason(null)).toBeNull();
});

test("translates known overlay limitations and preserves unknown backend detail", () => {
  expect(
    translateOverlayReason(
      "this Wayland session has no reachable XWayland display; the Flatpak sandbox must grant the X11 socket (`--socket=x11`)",
    ),
  ).toContain("nie udostępnia osiągalnego ekranu XWayland");
  expect(
    translateOverlayReason(
      "this X11 session has no compositing manager; the overlay needs per-pixel transparency",
    ),
  ).toContain("nie ma menedżera kompozycji");
  expect(translateOverlayReason("choose a monitor source for overlay geometry")).toContain(
    "tylko nad źródłem typu monitor",
  );
  expect(
    translateOverlayReason(
      "the desktop portal does not expose a global position for a selected window; choose a monitor source for the external overlay",
    ),
  ).toContain("tylko nad źródłem typu monitor");
  expect(
    translateOverlayReason(
      "the desktop portal reports 1280x720 at (0, 0) in compositor coordinates, but no X11 monitor matches that rectangle",
    ),
  ).toContain("Nie można bezpiecznie odwzorować geometrii");
  expect(translateOverlayReason("could not create the overlay renderer: no GL context")).toContain(
    "Nie udało się uruchomić lub zaktualizować okna nakładki",
  );
  expect(translateOverlayReason("unexpected compositor error")).toBe(
    "Backend zgłosił ograniczenie: unexpected compositor error",
  );
  expect(translateOverlayReason(null)).toBeNull();
});

test("provides Polish labels for backend and binding states", () => {
  expect(shortcutBackendLabel("native")).toBe("sterownik systemowy");
  expect(shortcutBackendLabel("portal")).toBe("portal XDG GlobalShortcuts");
  expect(shortcutBackendLabel("unsupported")).toBe("brak kanału rejestracji");
  expect(shortcutBindingStateLabel("registered")).toBe("Aktywny");
  expect(shortcutBindingStateLabel("pending")).toBe("Oczekuje");
  expect(shortcutBindingStateLabel("failed")).toBe("Nieaktywny");
  expect(shortcutBindingStateLabel("unsupported")).toBe("Niedostępny");
});

test("describes the shortcut scope only for the native backend", () => {
  expect(shortcutScopeNote("native", true)).toContain("gdy używasz gry lub GameReadera");
  expect(shortcutScopeNote("native", false)).toBe(
    "Skróty działają tylko podczas sesji. Poza sesją te klawisze działają normalnie.",
  );
  expect(shortcutScopeNote("portal", false)).toBeNull();
  expect(shortcutScopeNote(null, true)).toBeNull();
});
