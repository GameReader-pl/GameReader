// @vitest-environment node
import { expect, test } from "vitest";
import type {
  AppUpdatePhase,
  AppUpdateStatus,
  UpdateChannel,
  UpdateErrorKind,
} from "#lib/bindings.ts";
import { describeUpdate } from "#lib/components/app-update/describe-update.ts";
import { appUpdateStatus } from "./app-update-fixture";

const free = { sessionActive: false, unsavedWork: false };
const update = { version: "2.2.0", notes: null };

function status(
  phase: AppUpdatePhase,
  kind: UpdateErrorKind | null = null,
  channel: UpdateChannel = { kind: "installer" },
): AppUpdateStatus {
  return appUpdateStatus(phase, {
    channel,
    last_error: kind && { kind, detail: "raw diagnostic" },
  });
}

test.each<[AppUpdatePhase, string, string | null]>([
  [{ state: "idle" }, "Jeszcze nie sprawdzano", "check"],
  [{ state: "checking" }, "Sprawdzanie aktualizacji…", null],
  [{ state: "up_to_date" }, "Masz najnowszą wersję", "check"],
  [{ state: "available", update }, "Dostępna wersja 2.2.0", "download"],
  [{ state: "downloading", update, downloaded: 1, total: 4 }, "Pobieranie aktualizacji…", null],
  [{ state: "ready_to_install", update }, "Wersja 2.2.0 jest gotowa do instalacji", "install"],
  [{ state: "installing", update }, "Instalowanie aktualizacji…", null],
])("%o offers the matching next step", (phase, title, action) => {
  const view = describeUpdate(status(phase), free);
  expect(view.title).toBe(title);
  expect(view.action?.kind ?? null).toBe(action);
  expect(view.update).toEqual("update" in phase ? update : null);
});

test("an update without a known version is still offered", () => {
  const unnamed = { ...update, version: null };
  const title = (phase: AppUpdatePhase) => describeUpdate(status(phase), free).title;
  expect(title({ state: "available", update: unnamed })).toBe("Dostępna aktualizacja");
  expect(title({ state: "ready_to_install", update: unnamed })).toBe(
    "Aktualizacja jest gotowa do instalacji",
  );
});

test("a session blocks only the installation", () => {
  const ready = describeUpdate(status({ state: "ready_to_install", update }), {
    ...free,
    sessionActive: true,
  });
  expect(ready.action?.disabledReason).toBe("Najpierw zatrzymaj sesję.");
  const available = describeUpdate(status({ state: "available", update }), {
    ...free,
    sessionActive: true,
  });
  expect(available.action?.disabledReason).toBeNull();
});

test("unsaved editor changes block only the installation", () => {
  const usage = { ...free, unsavedWork: true };
  const ready = describeUpdate(status({ state: "ready_to_install", update }), usage);
  expect(ready.action?.disabledReason).toContain("zapisz lub odrzuć zmiany");
  const available = describeUpdate(status({ state: "available", update }), usage);
  expect(available.action?.disabledReason).toBeNull();
});

test("each channel says what installing will look like", () => {
  const detail = (channel: UpdateChannel) =>
    describeUpdate(status({ state: "ready_to_install", update }, null, channel), free).detail;
  expect(detail({ kind: "installer" })).toContain("Windows poprosi o zgodę");
  expect(detail({ kind: "store" })).toContain("uruchom go ponownie");
});

test("errors are explained in Polish and never show the raw diagnostic", () => {
  for (const kind of [
    "not_published",
    "network",
    "signature",
    "cancelled",
    "session_active",
    "pack_work_active",
    "other",
  ] as const) {
    const { error } = describeUpdate(status({ state: "available", update }, kind), free);
    expect(error).toBeTruthy();
    expect(error).not.toContain("raw diagnostic");
  }
});

test("the Store is offered as a way out only of Store failures retrying may not fix", () => {
  const offers = (kind: UpdateErrorKind, channel: UpdateChannel) =>
    describeUpdate(status({ state: "available", update }, kind, channel), free).offerStore;
  expect(offers("other", { kind: "store" })).toBe(true);
  expect(offers("cancelled", { kind: "store" })).toBe(false);
  expect(offers("other", { kind: "installer" })).toBe(false);
});

test("an installation that cannot update itself offers no action", () => {
  const view = describeUpdate(
    status({ state: "idle" }, null, { kind: "unsupported", reason: "an MSI installation" }),
    free,
  );
  expect(view.action).toBeNull();
  expect(view.title).toContain("nie aktualizuje się sama");
});
