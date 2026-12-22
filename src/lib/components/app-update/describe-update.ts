import type { AppUpdateStatus, UpdateChannel, UpdateErrorKind, UpdateInfo } from "#lib/bindings.ts";

export type UpdateActionKind = "check" | "download" | "install";

/** What the user is doing that an installation would interrupt. */
export interface AppUsage {
  sessionActive: boolean;
  unsavedWork: boolean;
}

export interface UpdateView {
  /** Whether this installation can update itself. */
  supported: boolean;
  /** Version that is running now. */
  currentVersion: string;
  /** One-line statement of where the update stands. */
  title: string;
  /** What the user should know before acting. */
  detail: string | null;
  /** Failure of the last requested operation. */
  error: string | null;
  /** Download progress; `total` is null when the size is unknown. */
  progress: { downloaded: number; total: number | null } | null;
  /** The next step, or null while something runs or nothing can be done. */
  action: { kind: UpdateActionKind; label: string; disabledReason: string | null } | null;
  /** Update on offer. The title bar shows its button only when there is one. */
  update: UpdateInfo | null;
  /** Whether the Store itself is worth offering as a way out of a failure. */
  offerStore: boolean;
}

const ERRORS: Record<UpdateErrorKind, string> = {
  not_published: "Nie znaleziono opublikowanej wersji. Spróbuj ponownie później.",
  network: "Brak połączenia z serwerem aktualizacji. Sprawdź internet i spróbuj ponownie.",
  signature: "Pobrany plik nie ma prawidłowego podpisu GameReadera, więc nie można go użyć.",
  cancelled: "Anulowano. Możesz spróbować ponownie.",
  session_active: "Najpierw zatrzymaj sesję.",
  pack_work_active: "Trwa praca na plikach paczek. Spróbuj ponownie, gdy się skończy.",
  other: "Aktualizacja się nie powiodła. Spróbuj ponownie.",
};

/** Turns the backend status into what every update surface shows. */
export function describeUpdate(status: AppUpdateStatus, usage: AppUsage): UpdateView {
  const { channel, phase, last_error: lastError } = status;
  const failure = lastError?.kind;
  const view: UpdateView = {
    supported: channel.kind !== "unsupported",
    currentVersion: status.current_version,
    title: "",
    detail: null,
    error: failure ? ERRORS[failure] : null,
    progress: null,
    action: null,
    update: "update" in phase ? phase.update : null,
    offerStore: channel.kind === "store" && (failure === "other" || failure === "not_published"),
  };
  if (channel.kind === "unsupported") {
    return {
      ...view,
      title: "Ta kopia GameReadera nie aktualizuje się sama",
      detail: "Nową wersję zainstaluj w ten sam sposób, co obecną.",
    };
  }

  switch (phase.state) {
    case "idle":
      return { ...view, title: "Jeszcze nie sprawdzano", action: check() };
    case "checking":
      return { ...view, title: "Sprawdzanie aktualizacji…" };
    case "up_to_date":
      return { ...view, title: "Masz najnowszą wersję", action: check() };
    case "available":
      return {
        ...view,
        title: phase.update.version
          ? `Dostępna wersja ${phase.update.version}`
          : "Dostępna aktualizacja",
        action: { kind: "download", label: "Pobierz", disabledReason: null },
      };
    case "downloading":
      return {
        ...view,
        title: "Pobieranie aktualizacji…",
        progress: { downloaded: phase.downloaded, total: phase.total },
      };
    case "ready_to_install":
      return {
        ...view,
        title: phase.update.version
          ? `Wersja ${phase.update.version} jest gotowa do instalacji`
          : "Aktualizacja jest gotowa do instalacji",
        detail: installNotice(channel),
        action: {
          kind: "install",
          label: "Zainstaluj i uruchom ponownie",
          disabledReason: installBlocker(usage),
        },
      };
    case "installing":
      return { ...view, title: "Instalowanie aktualizacji…", detail: installNotice(channel) };
  }
}

function check(): UpdateView["action"] {
  return { kind: "check", label: "Sprawdź", disabledReason: null };
}

function installBlocker({ sessionActive, unsavedWork }: AppUsage): string | null {
  if (sessionActive) return ERRORS.session_active;
  return unsavedWork ? "Najpierw zapisz lub odrzuć zmiany w edytorze." : null;
}

function installNotice(channel: UpdateChannel): string {
  return channel.kind === "store"
    ? "GameReader zamknie się na czas instalacji. Jeśli nie otworzy się sam, uruchom go ponownie."
    : "GameReader się zamknie, a Windows poprosi o zgodę na instalację.";
}
