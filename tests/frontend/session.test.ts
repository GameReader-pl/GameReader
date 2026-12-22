import { beforeEach, expect, test, vi } from "vitest";
import { get } from "svelte/store";
import type { LogLine, SessionState } from "#lib/bindings.ts";
import { deferred } from "./deferred";

beforeEach(() => {
  vi.resetModules();
  vi.useFakeTimers();
  localStorage.clear();
});

async function setup() {
  const { commands, events } = await import("#lib/bindings.ts");
  const { sessionStore: store } = await import("#lib/stores/session.svelte.ts");
  const stops = Object.fromEntries(
    Object.entries(events).map(([name, event]) => {
      const stop = vi.fn();
      vi.spyOn(event, "listen").mockResolvedValue(stop);
      return [name, stop];
    }),
  );
  const state = vi.spyOn(commands, "getSessionState").mockResolvedValue(null);
  const read = vi.spyOn(commands, "readSessionLog").mockResolvedValue([]);
  return { store, commands, events, stops, state, read };
}

test("hydrates native session state once and tears down every listener", async () => {
  const { store, state, read, stops } = await setup();
  state.mockResolvedValue({
    status: "Listening",
    voice_pack_id: "pack",
    voice_pack_name: "Pack",
    source: "Ocr",
    session_id: "session",
    log_path: "session.jsonl",
  } as SessionState);
  await store.hydrate();
  await store.hydrate();
  expect(state).toHaveBeenCalledOnce();
  expect(store.status).toBe("Listening");
  expect(store.voicePackName).toBe("Pack");
  expect(read).toHaveBeenCalledWith("session", { tailLines: 5000 });
  await store.dispose();
  expect(stops.sessionStarted).toHaveBeenCalledOnce();
  expect(stops.sessionStatusChanged).toHaveBeenCalledOnce();
  expect(stops.sessionEnded).toHaveBeenCalledOnce();
  expect(stops.subtitleDetected).toHaveBeenCalledOnce();
  expect(stops.clipPlayed).toHaveBeenCalledOnce();
  expect(stops.portalCaptureReleased).toHaveBeenCalledOnce();
  expect(stops.providerError).toHaveBeenCalledOnce();
});

test("events update session state, coalesce log reads and ignore another session's end", async () => {
  const { store, events, read } = await setup();
  await store.hydrate();
  vi.mocked(events.sessionStatusChanged.listen).mock.calls[0][0]({ payload: "Listening" } as never);
  expect(store.status).toBe("Listening");
  vi.mocked(events.sessionStarted.listen).mock.calls[0][0]({
    payload: { session_id: "one", log_path: "one.jsonl" },
  } as never);
  await Promise.resolve();
  expect(store.sessionId).toBe("one");
  expect(store.ended).toBe(false);
  vi.mocked(events.sessionEnded.listen).mock.calls[0][0]({
    payload: { session_id: "other" },
  } as never);
  expect(store.ended).toBe(false);
  vi.mocked(events.subtitleDetected.listen).mock.calls[0][0]({} as never);
  vi.mocked(events.clipPlayed.listen).mock.calls[0][0]({} as never);
  expect(read).toHaveBeenCalledOnce();
  await vi.advanceTimersByTimeAsync(250);
  expect(read).toHaveBeenCalledTimes(2);
  vi.mocked(events.sessionEnded.listen).mock.calls[0][0]({
    payload: { session_id: "one" },
  } as never);
  expect(store.ended).toBe(true);
  await store.dispose();
});

test("a failed refresh preserves captions, retry clears the error, and provider failures persist", async () => {
  const { store, events, read } = await setup();
  const { toasts } = await import("#lib/stores/toast.svelte.ts");
  await store.hydrate();
  const entry: LogLine = {
    ts: "2026-10-04T10:00:00Z",
    level: "INFO",
    target: "gr_transcript",
    message: "subtitle detected",
    fields: { text: "Hello" },
  };
  read.mockResolvedValueOnce([entry]).mockRejectedValueOnce(new Error("missing log"));
  vi.mocked(events.sessionStarted.listen).mock.calls[0][0]({
    payload: { session_id: "one", log_path: "one.jsonl" },
  } as never);
  await vi.advanceTimersByTimeAsync(0);
  await store.reloadLog();
  expect(store.logError).toBe(true);
  expect(store.lines).toEqual([entry]);
  await store.reloadLog();
  expect(store.logError).toBe(false);
  expect(store.lines).toEqual([]);
  vi.mocked(events.providerError.listen).mock.calls[0][0]({
    payload: { message: "Access denied" },
  } as never);
  expect(get(toasts)[0]).toMatchObject({ variant: "destructive", description: "Access denied" });
  expect(store.providerError).toBe("Access denied");
  await store.dispose();
  await vi.advanceTimersByTimeAsync(250);
  expect(read).toHaveBeenCalledTimes(3);
});

test("the session reference and capture context survive a recreated webview", async () => {
  const { store, commands, events } = await setup();
  await store.hydrate();
  vi.spyOn(commands, "startSession").mockImplementation(async () => {
    vi.mocked(events.sessionStarted.listen).mock.calls[0][0]({
      payload: { session_id: "one", log_path: "one.jsonl" },
    } as never);
    return null;
  });
  await store.start(
    { id: "pack", name: "Game pack" },
    "Ocr",
    { kind: "window", hwnd: 1, title: "Game window" },
    null,
  );
  expect(store.captureLabel).toBe("Game window");
  await store.dispose();

  vi.resetModules();
  const recreated = await setup();
  await recreated.store.hydrate();
  expect(recreated.store.ended).toBe(true);
  expect(recreated.store.sessionId).toBe("one");
  expect(recreated.store.captureLabel).toBe("Game window");
  expect(recreated.read).not.toHaveBeenCalled();
  await recreated.store.reloadLog();
  expect(recreated.read).toHaveBeenCalledWith("one", { tailLines: 5000 });
  await recreated.store.dispose();
});

test("a late log response cannot replace a newer session's entries", async () => {
  const { store, events, read } = await setup();
  const stale = deferred<LogLine[]>();
  const oldLine = { ts: "old", level: "INFO", target: "session", message: "old", fields: {} };
  const newLine = { ...oldLine, ts: "new", message: "new" };
  read.mockReturnValueOnce(stale.promise).mockResolvedValueOnce([newLine]);
  await store.hydrate();
  const started = vi.mocked(events.sessionStarted.listen).mock.calls[0][0];
  started({ payload: { session_id: "old", log_path: "old.jsonl" } } as never);
  started({ payload: { session_id: "new", log_path: "new.jsonl" } } as never);
  stale.resolve([oldLine]);
  await vi.advanceTimersByTimeAsync(0);
  expect(store.lines).toEqual([newLine]);
  expect(store.logError).toBe(false);
  await store.dispose();
});

test("a slow log read publishes its entries and queues just one refresh", async () => {
  const { store, events, read } = await setup();
  const first = deferred<LogLine[]>();
  const next = deferred<LogLine[]>();
  const entry = { ts: "first", level: "INFO", target: "session", message: "first", fields: {} };
  read.mockReturnValueOnce(first.promise).mockReturnValueOnce(next.promise);
  await store.hydrate();
  vi.mocked(events.sessionStarted.listen).mock.calls[0][0]({
    payload: { session_id: "one", log_path: "one.jsonl" },
  } as never);
  await store.reloadLog();
  await store.reloadLog();
  expect(read).toHaveBeenCalledOnce();
  first.resolve([entry]);
  await vi.advanceTimersByTimeAsync(0);
  expect(store.lines).toEqual([entry]);
  expect(read).toHaveBeenCalledTimes(2);
  next.resolve([entry]);
  await vi.advanceTimersByTimeAsync(0);
  expect(store.logLoading).toBe(false);
  await store.dispose();
});

test("portal releases keep every exact handle and report cleanup failures", async () => {
  const { store, events } = await setup();
  const { toasts } = await import("#lib/stores/toast.svelte.ts");
  await store.hydrate();

  vi.mocked(events.portalCaptureReleased.listen).mock.calls[0][0]({
    payload: { id: "portal-1", error: null },
  } as never);
  expect(store.portalRelease).toEqual({ id: "portal-1", error: null });
  expect(store.wasPortalTargetReleased("portal-1")).toBe(true);
  expect(store.wasPortalTargetReleased("portal-other")).toBe(false);
  expect(get(toasts)).toEqual([]);

  vi.mocked(events.portalCaptureReleased.listen).mock.calls[0][0]({
    payload: { id: "portal-2", error: "timed out closing the portal" },
  } as never);
  expect(store.portalRelease).toEqual({
    id: "portal-2",
    error: "timed out closing the portal",
  });
  // A burst of terminal outcomes must not hide the earlier handle: the page
  // may still be showing portal-1 when portal-2 arrives.
  expect(store.wasPortalTargetReleased("portal-1")).toBe(true);
  expect(store.wasPortalTargetReleased("portal-2")).toBe(true);
  expect(get(toasts)[0]).toMatchObject({
    variant: "destructive",
    description: expect.stringContaining("timed out closing the portal"),
  });
  expect(get(toasts)[0]?.description).toContain("wybierz źródło ponownie");
  await store.dispose();
});

test("failed hydration is observable and empty session events cannot read an absent log", async () => {
  const { store, events, state, read } = await setup();
  state.mockRejectedValue("offline");
  const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
  await store.hydrate();
  expect(warn).toHaveBeenCalledWith(expect.stringContaining("failed"), "offline");
  expect(store.hydrated).toBe(true);
  vi.mocked(events.subtitleDetected.listen).mock.calls[0][0]({} as never);
  await vi.advanceTimersByTimeAsync(250);
  expect(read).not.toHaveBeenCalled();
  await store.dispose();
});
