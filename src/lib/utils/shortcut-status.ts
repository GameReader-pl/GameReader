import type { ShortcutBackend, ShortcutBindingState } from "#lib/bindings.ts";

const modifierAliases: Record<string, string> = {
  commandorcontrol: "ctrl",
  cmdorctrl: "ctrl",
  control: "ctrl",
  ctrl: "ctrl",
  alt: "alt",
  option: "alt",
  shift: "shift",
  meta: "meta",
  super: "meta",
  command: "meta",
  cmd: "meta",
  win: "meta",
};

const keyAliases: Record<string, string> = {
  equal: "=",
  minus: "-",
  plus: "+",
  comma: ",",
  period: ".",
  slash: "/",
  backslash: "\\",
  semicolon: ";",
  quote: "'",
  backquote: "`",
  bracketleft: "[",
  bracketright: "]",
  space: "space",
  pageup: "pageup",
  pagedown: "pagedown",
  prior: "pageup",
  next: "pagedown",
  arrowup: "up",
  arrowdown: "down",
  arrowleft: "left",
  arrowright: "right",
  escape: "escape",
  esc: "escape",
  enter: "enter",
  return: "enter",
  tab: "tab",
  backspace: "backspace",
  delete: "delete",
  insert: "insert",
  ins: "insert",
  home: "home",
  end: "end",
  volumeup: "volumeup",
  volumedown: "volumedown",
  mute: "mute",
  printscreen: "printscreen",
  print: "printscreen",
  pause: "pause",
  capslock: "capslock",
  numlock: "numlock",
  scrolllock: "scrolllock",
  menu: "apps",
  contextmenu: "apps",
};

const shortcutReasonPatterns: ReadonlyArray<readonly [RegExp, string]> = [
  [
    /waiting for the desktop portal to (approve|register)/i,
    "Portal pulpitu czeka na zatwierdzenie skrótów. Zaakceptuj okno systemowe, jeśli się pojawi.",
  ],
  [
    /contacting the desktop portal/i,
    "Trwa łączenie z portalem pulpitu w sprawie skrótów globalnych.",
  ],
  [/did not approve this shortcut/i, "Portal pulpitu nie zatwierdził tego skrótu."],
  [
    /did not bind any of the requested shortcuts/i,
    "Portal pulpitu nie przypisał żadnego z żądanych skrótów.",
  ],
  [
    /changed some shortcut bindings/i,
    "Portal pulpitu zmienił przypisania skrótów. Sprawdź aktywny skrót przy każdej akcji.",
  ],
  [
    /request was cancelled|cancelled in the desktop portal/i,
    "Żądanie zostało anulowane lub odrzucone w portalu pulpitu. Zapisane skróty pozostały bez zmian; możesz ponowić rejestrację.",
  ],
  [
    /does not implement GlobalShortcuts/i,
    "Ten portal pulpitu nie obsługuje interfejsu GlobalShortcuts. Na Waylandzie wymagany jest portal GNOME 48+ lub KDE Plasma 5.27+ (albo zgodny zamiennik).",
  ],
  [
    /could not start the portal shortcut runtime/i,
    "Nie udało się uruchomić obsługi skrótów przez portal pulpitu.",
  ],
  [
    /could not register global shortcuts/i,
    "Portal pulpitu nie mógł zarejestrować skrótów globalnych.",
  ],
  [
    /stopped delivering shortcut (activations|releases|changes)|shortcut session stream ended|closed the shortcut session/i,
    "Połączenie z portalem skrótów zostało przerwane. Skróty nie są aktywne do czasu ponownej rejestracji.",
  ],
  [
    /portal shortcut worker stopped unexpectedly/i,
    "Usługa skrótów portalu nieoczekiwanie się zatrzymała.",
  ],
  [
    /could not identify the desktop portal shortcut session/i,
    "Nie udało się zidentyfikować sesji skrótów w portalu pulpitu.",
  ],
  [
    /no global shortcut could be registered/i,
    "Żaden skrót globalny nie mógł zostać zarejestrowany. Inne aplikacje mogą zajmować wszystkie przypisane kombinacje.",
  ],
  [
    /no .*X11.*Wayland|no graphical session/i,
    "Brak sesji graficznej X11 lub Wayland; skróty globalne nie mogą zostać zarejestrowane.",
  ],
  [
    /already (in use|registered)|already taken|hotkey.*(in use|taken)/i,
    "Skrót jest już zajęty przez inną aplikację.",
  ],
  [
    /failed to register|registration failed|could not register/i,
    "System nie mógł zarejestrować tego skrótu.",
  ],
];

const overlayReasonPatterns: ReadonlyArray<readonly [RegExp, string]> = [
  [
    /could not (create|build|activate) the overlay|could not create an OpenGL context|failed to (create|activate|build).*overlay|overlay event loop is not running|overlay thread (did not acknowledge|stopped)/i,
    "Nie udało się uruchomić lub zaktualizować okna nakładki. Spróbuj ponownie; jeśli błąd wraca, sprawdź sterownik grafiki i kompozytor obsługujący przezroczyste okno X11.",
  ],
  [
    /no X11 monitor matches|did not report any monitor geometry|scaled or mixed-DPI|compositor coordinates/i,
    "Nie można bezpiecznie odwzorować geometrii źródła portalu na układ monitorów X11. Wybierz monitor w układzie o jednej skali albo uruchom natywną sesję X11.",
  ],
  [
    /only supports portal capture sources/i,
    "Nakładka obsługuje tylko źródła przechwytywania z portalu pulpitu.",
  ],
  [
    /no compositing manager/i,
    "Ta sesja X11 nie ma menedżera kompozycji. Nakładka wymaga przezroczystości pikseli, więc nie może zostać wyświetlona.",
  ],
  [
    /no reachable XWayland display|--socket=x11/i,
    "Ta sesja Wayland nie udostępnia osiągalnego ekranu XWayland. Nakładka działa przez okno X11; w Flatpakie wymagane jest uprawnienie --socket=x11.",
  ],
  [
    /no X11 or Wayland/i,
    "Brak sesji graficznej X11 lub Wayland, więc nie można utworzyć nakładki.",
  ],
  [
    /choose a monitor source|monitor.*geometry|global position|virtual portal source/i,
    "Nakładka może być wyświetlona tylko nad źródłem typu monitor. Wybierz monitor zamiast okna lub źródła wirtualnego.",
  ],
  [
    /only implemented on Linux X11/i,
    "Nakładka zewnętrzna nie jest zaimplementowana na tej platformie.",
  ],
  [
    /not implemented on this platform|not available on this platform/i,
    "Nakładka zewnętrzna nie jest dostępna na tej platformie.",
  ],
];

/**
 * Whether two shortcut descriptions are provably equivalent, provably
 * different, or cannot be compared from the text the backend reported.
 *
 * `active_trigger` is the desktop portal's user-readable
 * `trigger_description`, not a canonical accelerator. It may be localized or
 * use keysym names the frontend does not know. Only a full parse of both sides
 * can prove a mismatch; unrecognized formatting stays `unprovable` so the UI
 * never claims the configured key was rejected solely from formatting.
 */
export type PortalTriggerComparison = "same" | "different" | "unprovable";

function canonicalToken(token: string): string | null {
  const compact = token.toLowerCase().replace(/[\s_]+/g, "");
  if (!compact) return null;
  const modifier = modifierAliases[compact];
  if (modifier) return modifier;
  const key = keyAliases[compact];
  if (key) return key;
  if (/^key[a-z]$/.test(compact)) return compact.slice(3);
  if (/^digit[0-9]$/.test(compact)) return compact.slice(5);
  if (/^numpad[0-9]+$/.test(compact)) return `num${compact.slice(6)}`;
  if (/^kp[0-9]+$/.test(compact)) return `num${compact.slice(2)}`;
  if (/^num[0-9]+$/.test(compact)) return compact;
  if (/^audio(volumeup|volumedown|mute)$/.test(compact)) {
    return compact.slice("audio".length);
  }
  if (/^f(?:[1-9]|1[0-9]|2[0-4])$/.test(compact)) return compact;
  if (/^[a-z0-9]$/.test(compact)) return compact;
  if (/^[=+\-.,/\\;'`[\]<>?]$/.test(compact)) return compact;
  return null;
}

function parseAccelerator(value: string): { normalized: string; complete: boolean } | null {
  const rawTokens = value.split("+");
  const tokens = rawTokens.map((token) => token.trim()).filter(Boolean);
  if (tokens.length === 0) return null;

  // An empty segment means the description used a literal plus as the key
  // (`Ctrl++`) or otherwise lost a token to formatting. That is not enough to
  // claim a mismatch, so keep it unprovable rather than comparing `Ctrl`.
  let complete = rawTokens.every((token) => token.trim() !== "");
  const normalized = tokens
    .map((token) => {
      const canonical = canonicalToken(token);
      if (canonical === null) {
        complete = false;
        return token.toLowerCase().replace(/[\s_]+/g, "");
      }
      return canonical;
    })
    .sort()
    .join("+");
  return { normalized, complete };
}

/**
 * Normalizes a Tauri accelerator or a portal trigger description so the two
 * can be compared. The portal describes the trigger in user-facing XKB terms
 * (`Ctrl+Shift+K`), while settings store Tauri terms
 * (`CommandOrControl+Shift+KeyK`). Unknown tokens are preserved lower-cased;
 * use {@link comparePortalTrigger} before claiming an actual mismatch.
 */
export function normalizeAccelerator(value: string): string {
  return parseAccelerator(value)?.normalized ?? "";
}

/** Classifies a portal trigger against the saved accelerator. */
export function comparePortalTrigger(
  accelerator: string,
  activeTrigger: string | null,
): PortalTriggerComparison {
  if (!activeTrigger) return "unprovable";
  const saved = parseAccelerator(accelerator);
  const reported = parseAccelerator(activeTrigger);
  if (!saved || !reported || !saved.complete || !reported.complete) return "unprovable";
  return saved.normalized === reported.normalized ? "same" : "different";
}

/** Whether the portal provably reports a different trigger than configured. */
export function portalTriggerDiffers(accelerator: string, activeTrigger: string | null): boolean {
  return comparePortalTrigger(accelerator, activeTrigger) === "different";
}

/**
 * Returns Polish user-facing copy for a backend shortcut failure reason.
 *
 * The backend currently publishes English diagnostic sentences. Known cases
 * get an actionable Polish translation; an unknown reason keeps its original
 * text behind a Polish framing instead of being hidden.
 */
export function translateShortcutReason(reason: string | null | undefined): string | null {
  if (!reason) return null;
  for (const [pattern, copy] of shortcutReasonPatterns) {
    if (pattern.test(reason)) return copy;
  }
  return `Backend zgłosił problem: ${reason}`;
}

/** Returns Polish user-facing copy for a backend overlay unavailability reason. */
export function translateOverlayReason(reason: string | null | undefined): string | null {
  if (!reason) return null;
  for (const [pattern, copy] of overlayReasonPatterns) {
    if (pattern.test(reason)) return copy;
  }
  return `Backend zgłosił ograniczenie: ${reason}`;
}

export function shortcutBackendLabel(backend: ShortcutBackend): string {
  switch (backend) {
    case "native":
      return "sterownik systemowy";
    case "portal":
      return "portal XDG GlobalShortcuts";
    case "unsupported":
      return "brak kanału rejestracji";
  }
}

/**
 * Says when the native backend holds the keys. The portal backend has no such
 * scope, because the desktop owns its bindings.
 *
 * @param seesForeground whether the platform can tell which window is in front
 */
export function shortcutScopeNote(
  backend: ShortcutBackend | null | undefined,
  seesForeground: boolean,
): string | null {
  if (backend !== "native") return null;
  return seesForeground
    ? "Skróty działają tylko podczas sesji, gdy używasz gry lub GameReadera. W innych programach te klawisze działają normalnie. Jeśli przechwytujesz cały ekran, skróty działają we wszystkich oknach na tym ekranie, a przy karcie przechwytywania wszędzie."
    : "Skróty działają tylko podczas sesji. Poza sesją te klawisze działają normalnie.";
}

export function shortcutBindingStateLabel(state: ShortcutBindingState): string {
  switch (state) {
    case "registered":
      return "Aktywny";
    case "pending":
      return "Oczekuje";
    case "failed":
      return "Nieaktywny";
    case "unsupported":
      return "Niedostępny";
  }
}
