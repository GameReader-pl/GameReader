import { afterEach, describe, expect, test, vi } from "vitest";
import { fireEvent, render, within } from "@testing-library/svelte";
import { tick } from "svelte";
import LogViewer from "#lib/components/session-log/log-viewer.svelte";
import {
  buildTranscript,
  matchesQuery,
  readingDiffers,
  TRANSCRIPT_TARGET,
} from "#lib/components/session-log/transcript.ts";
import { levelTone, stableKeys, timeOnly } from "#lib/components/session-log/log-format.ts";
import { commands, type LogLine } from "#lib/bindings.ts";

afterEach(() => {
  vi.unstubAllGlobals();
  vi.useRealTimers();
});

let clock = 0;
function line(partial: Partial<LogLine>): LogLine {
  clock += 1;
  return {
    ts: `2026-10-04T10:00:${String(clock % 60).padStart(2, "0")}Z`,
    level: "INFO",
    target: "gr_session::game_session",
    message: "message",
    fields: {},
    ...partial,
  };
}

const detected = (text: string, confidence = "0.97") =>
  line({
    target: TRANSCRIPT_TARGET,
    message: "subtitle detected",
    fields: { text, confidence, roi: "dialog" },
  });
const played = (text: string, fields: LogLine["fields"] = {}) =>
  line({
    target: TRANSCRIPT_TARGET,
    message: "clip played",
    fields: { text, subtitle_id: "a1", ...fields },
  });

describe("buildTranscript", () => {
  test("pairs a clip with the reading that triggered it", () => {
    const entries = buildTranscript([
      line({ message: "session started" }),
      detected("Hello there"),
      played("Hello there."),
      detected("Unknown HUD text"),
    ]);
    expect(entries).toHaveLength(2);
    expect(entries[0]).toMatchObject({
      detected: "Hello there",
      played: "Hello there.",
      roi: "dialog",
      confidence: 0.97,
    });
    expect(entries[1]).toMatchObject({ detected: "Unknown HUD text", played: null });
  });

  test("collapses a typewriter caption into its latest reading", () => {
    const entries = buildTranscript([
      detected("Wel"),
      detected("Welcome"),
      detected("Welcome, son"),
    ]);
    expect(entries).toHaveLength(1);
    expect(entries[0].detected).toBe("Welcome, son");
  });

  test("assigns native or legacy playback timings to just the corresponding clip", () => {
    const perf = (e2e_ms: string) =>
      line({ message: "session pump perf", level: "DEBUG", fields: { e2e_ms } });
    const entries = buildTranscript([
      detected("First"),
      perf("123.12"),
      line({ message: "unrelated event" }),
      played("First", { speed: "1.25" }),
      played("Second"),
      perf("0"),
      played("Untimed hook clip"),
      perf("50"),
      detected("New detection"),
      played("New detection", { e2e_ms: "0" }),
      played("Invalid", { e2e_ms: "-2", speed: "" }),
    ]);
    expect(entries.map((entry) => entry.playback)).toEqual([
      { e2eMs: 123.12, speed: 1.25 },
      { e2eMs: null, speed: null },
      { e2eMs: null, speed: null },
      { e2eMs: 0, speed: null },
      { e2eMs: null, speed: null },
    ]);
  });

  test("keeps a repeated line once its clip played, and clips without a reading", () => {
    const entries = buildTranscript([
      detected("Yes"),
      played("Yes."),
      detected("Yes"),
      played("Second clip"),
      played("Split reply"),
    ]);
    expect(entries.map((e) => [e.detected, e.played])).toEqual([
      ["Yes", "Yes."],
      ["Yes", "Second clip"],
      ["", "Split reply"],
    ]);
  });

  test("tolerates missing or malformed fields", () => {
    const [entry] = buildTranscript([
      line({
        target: TRANSCRIPT_TARGET,
        message: "subtitle detected",
        fields: { confidence: "x" },
      }),
    ]);
    expect(entry).toMatchObject({ detected: "", confidence: null, roi: null });
    expect(buildTranscript([line({ target: TRANSCRIPT_TARGET, message: "other" })])).toEqual([]);
  });

  test("flags readings that differ from the pack text beyond punctuation", () => {
    const [same, differs] = buildTranscript([
      detected("hello, THERE"),
      played("Hello there!"),
      detected("He1lo"),
      played("Hello"),
    ]);
    expect(readingDiffers(same)).toBe(false);
    expect(readingDiffers(differs)).toBe(true);
  });
});

test("format helpers", () => {
  expect(timeOnly("")).toBe("");
  expect(timeOnly("not a time")).toBe("not a time");
  expect(levelTone("CUSTOM").label).toBe("CUSTOM");
  expect(levelTone("WARN").label).toBe("Uwaga");
  expect(
    stableKeys([
      { ts: "t", message: "m" },
      { ts: "t", message: "m" },
    ]),
  ).toEqual(["t|m", "t|m#1"]);
  expect(matchesQuery([null, "Abc"], " b ")).toBe(true);
  expect(matchesQuery(["Abc"], "")).toBe(true);
  expect(matchesQuery([null], "x")).toBe(false);
});

const props = { lines: [] as LogLine[], sessionId: null, logPath: null, ended: false };
const unfiltered = { playedOnly: false, problemsOnly: false, showVerbose: false };

test("the transcript tab is the default and explains what will appear", async () => {
  const view = render(LogViewer, props);
  expect(view.getByRole("tab", { name: /Napisy/ })).toHaveAttribute("aria-selected", "true");
  expect(view.getByText("Czekam na pierwszy napis…")).toBeInTheDocument();
  await view.rerender({ ended: true });
  expect(view.getByText("W tej sesji nie wykryto napisów.")).toBeInTheDocument();
});

test("detected subtitles are shown with their playback outcome and searchable", async () => {
  const view = render(LogViewer, {
    ...props,
    lines: [
      detected("He1lo there", "0.8"),
      played("Hello there.", { e2e_ms: "132.45", speed: "1.25" }),
      detected("HUD 100", "1"),
    ],
  });
  const list = view.getByRole("list", { name: "Wykryte napisy" });
  const [first, second] = within(list).getAllByRole("listitem");
  expect(within(first).getByText("Hello there.")).toBeInTheDocument();
  expect(within(first).getByText("Odtworzono")).toBeInTheDocument();
  expect(within(first).getByText(/He1lo there/)).toBeInTheDocument();
  expect(within(first).queryByText("80% pewności")).not.toBeInTheDocument();
  await fireEvent.click(within(first).getByRole("button", { name: "Szczegóły odtwarzania" }));
  expect(within(first).getByText("80% pewności")).toBeInTheDocument();
  expect(within(first).getByText("132,45 ms")).toBeInTheDocument();
  expect(within(first).getByText("1,25×")).toBeInTheDocument();
  expect(within(second).getByText("HUD 100")).toBeInTheDocument();
  expect(within(second).getByText("Bez nowego klipu")).toBeInTheDocument();
  expect(within(second).queryByText(/pewności/)).not.toBeInTheDocument();

  const captionsTab = view.getByRole("tab", { name: "Napisy Odtworzone: 1 z 2" });
  expect(captionsTab).toHaveTextContent("1/2");
  await view.rerender({ filters: { ...unfiltered, playedOnly: true } });
  expect(captionsTab).toHaveAccessibleName("Napisy Odtworzone: 1 z 2");
  expect(view.queryByText("Tylko odtworzone")).not.toBeInTheDocument();
  expect(within(list).getAllByRole("listitem")).toEqual([first]);
  expect(captionsTab).toHaveAttribute("aria-selected", "true");
  await view.rerender({ filters: unfiltered });
  const search = view.getByRole("searchbox", { name: "Szukaj w logu sesji" });
  await fireEvent.input(search, { target: { value: "hud" } });
  expect(within(list).getAllByRole("listitem")).toHaveLength(1);
  expect(captionsTab).toHaveTextContent("1/2");
  await fireEvent.input(search, { target: { value: "nothing" } });
  expect(view.getByText("Brak wyników dla „nothing”.")).toBeInTheDocument();
  await fireEvent.click(view.getByRole("button", { name: "Wyczyść wyszukiwanie" }));
  expect(search).toHaveValue("");
});

test("the events tab filters problems and technical detail and expands fields", async () => {
  const lines = [
    line({ level: "ERROR", message: "capture failed", fields: { message: "dup", error: "busy" } }),
    line({ level: "WARN", message: "tier demoted" }),
    line({ level: "INFO", message: "session started" }),
    line({ level: "DEBUG", message: "perf" }),
    line({ level: "TRACE", message: "tick" }),
  ];
  const view = render(LogViewer, { ...props, lines });
  const transcriptTab = view.getByRole("tab", { name: /Napisy/ });
  await fireEvent.keyDown(transcriptTab, { key: "ArrowRight" });
  const eventsTab = view.getByRole("tab", { name: /Zdarzenia 3\/5 Ostrzeżenia i błędy: 2/ });
  expect(eventsTab).toHaveAttribute("aria-selected", "true");
  expect(eventsTab).toHaveFocus();
  expect(transcriptTab).toHaveAttribute("tabindex", "-1");
  const events = () => within(view.getByRole("list", { name: "Zdarzenia sesji" }));
  expect(events().getAllByRole("listitem")).toHaveLength(3);

  await view.rerender({ filters: { ...unfiltered, showVerbose: true } });
  expect(events().getAllByRole("listitem")).toHaveLength(5);
  await view.rerender({ filters: { ...unfiltered, showVerbose: true, problemsOnly: true } });
  expect(events().getAllByRole("listitem")).toHaveLength(2);

  const row = events().getByRole("button", { name: /capture failed/ });
  expect(row).toHaveAttribute("aria-expanded", "false");
  await fireEvent.click(row);
  expect(row).toHaveAttribute("aria-expanded", "true");
  expect(view.getByText("busy")).toBeInTheDocument();
  expect(view.queryByText("dup")).not.toBeInTheDocument();
  await fireEvent.click(row);
  expect(view.queryByText("busy")).not.toBeInTheDocument();
  expect(events().getByRole("button", { name: /tier demoted/ })).toBeDisabled();

  await fireEvent.input(view.getByRole("searchbox"), { target: { value: "zzz" } });
  expect(view.getByText("Brak wyników dla „zzz”.")).toBeInTheDocument();
  await fireEvent.input(view.getByRole("searchbox"), { target: { value: "" } });
  await view.rerender({ lines: lines.slice(3), filters: { ...unfiltered, problemsOnly: true } });
  expect(view.getByText("Brak wpisów dla wybranych filtrów.")).toBeInTheDocument();
  await view.rerender({ lines: [] });
  expect(view.getByText("Oczekiwanie na logi…")).toBeInTheDocument();
});

test("new entries do not yank a reader scrolled up, and the jump button returns", async () => {
  const mostRecent = detected("Current");
  const view = render(LogViewer, { ...props, lines: [detected("One"), mostRecent] });
  const panel = view.getByRole("tabpanel");
  // Let the post-mount pin-to-bottom finish before the user scrolls up.
  await new Promise((resolve) => setTimeout(resolve));
  Object.defineProperty(panel, "scrollHeight", { configurable: true, value: 1000 });
  Object.defineProperty(panel, "clientHeight", { configurable: true, value: 200 });
  panel.scrollTop = 100;
  await fireEvent.scroll(panel);
  expect(view.getByRole("status")).toHaveTextContent("Przewijanie wstrzymane");
  const jump = view.getByRole("button", { name: "Przejdź do najnowszych" });
  expect(view.queryByText(/Nowe wpisy/)).not.toBeInTheDocument();

  const added = detected("Two");
  await view.rerender({ lines: [mostRecent, added] });
  expect(await view.findByText("Nowe wpisy: 1")).toBeInTheDocument();
  expect(panel.scrollTop).toBe(100);
  const search = view.getByRole("searchbox");
  await fireEvent.input(search, { target: { value: "current" } });
  await fireEvent.input(search, { target: { value: "" } });
  expect(view.queryByText(/Nowe wpisy/)).not.toBeInTheDocument();
  await fireEvent.click(jump);
  await tick();
  expect(panel.scrollTop).toBe(1000);
  expect(view.getByRole("status")).toHaveTextContent("Na żywo");

  panel.scrollTop = 0;
  await fireEvent.scroll(panel);
  panel.scrollTop = 790;
  await fireEvent.scroll(panel);
  await view.rerender({ lines: [added, detected("Three")] });
  expect(view.queryByText(/Nowe wpisy/)).not.toBeInTheDocument();
});

test("log file actions disclose the path and report clipboard and opening errors", async () => {
  const writeText = vi.fn().mockResolvedValue(undefined);
  vi.stubGlobal("navigator", { clipboard: { writeText } });
  const open = vi.spyOn(commands, "openSessionLogInExplorer").mockResolvedValue(null);
  const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
  const view = render(LogViewer, props);
  expect(view.queryByRole("button", { name: "Plik dziennika" })).not.toBeInTheDocument();
  expect(open).not.toHaveBeenCalled();

  await view.rerender({ sessionId: "session-1", logPath: "C:/logs/session.jsonl", ended: true });
  expect(view.getByText("Zakończona")).toBeInTheDocument();
  expect(view.queryByText("C:/logs/session.jsonl")).not.toBeInTheDocument();
  const trigger = view.getByRole("button", { name: "Plik dziennika" });
  await fireEvent.click(trigger);
  await fireEvent.click(view.getByRole("button", { name: "Kopiuj ścieżkę" }));
  expect(writeText).toHaveBeenCalledWith("C:/logs/session.jsonl");
  expect(view.getByText("Skopiowano ścieżkę.")).toBeInTheDocument();
  await fireEvent.click(view.getByRole("button", { name: "Otwórz plik" }));
  expect(open).toHaveBeenCalledWith("session-1");
  expect(trigger).toHaveFocus();

  open.mockRejectedValueOnce("missing file");
  writeText.mockRejectedValueOnce("denied");
  await fireEvent.click(trigger);
  await fireEvent.click(view.getByRole("button", { name: "Otwórz plik" }));
  expect(view.getByText(/Nie udało się otworzyć pliku dziennika/)).toBeInTheDocument();
  await fireEvent.click(view.getByRole("button", { name: "Kopiuj ścieżkę" }));
  expect(view.getByText(/Nie udało się skopiować ścieżki/)).toBeInTheDocument();
  expect(warn).toHaveBeenCalledWith("open session log failed", "missing file");
  expect(warn).toHaveBeenCalledWith("clipboard write failed", "denied");
});

test("a read failure stays visible across tabs and allows retry", async () => {
  const onRetry = vi.fn();
  const view = render(LogViewer, { ...props, readFailed: true, onRetry });
  expect(view.getByText("Nie udało się odczytać dziennika.")).toBeInTheDocument();
  expect(view.queryByText("Czekam na pierwszy napis…")).not.toBeInTheDocument();
  await fireEvent.click(view.getByRole("tab", { name: /Zdarzenia/ }));
  expect(view.getByText("Nie udało się odczytać dziennika.")).toBeInTheDocument();
  await fireEvent.click(view.getByRole("button", { name: "Spróbuj ponownie" }));
  expect(onRetry).toHaveBeenCalledOnce();
});
