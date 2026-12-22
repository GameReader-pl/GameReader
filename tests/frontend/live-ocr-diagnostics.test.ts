import { describe, expect, test, vi } from "vitest";
import { fireEvent, render } from "@testing-library/svelte";
import { tick } from "svelte";
import Output from "#lib/components/live-ocr/live-ocr-output.svelte";
import HistoryPanel from "#lib/components/live-ocr/live-ocr-history-panel.svelte";
import {
  explainFrame,
  explainLine,
  fixed,
  lineText,
} from "#lib/components/live-ocr/live-ocr-diagnostics.ts";
import { HISTORY_LIMIT, OcrHistory } from "#lib/components/live-ocr/live-ocr-history.svelte.ts";
import { DEFAULT_SETTINGS, LiveOcrState } from "#lib/components/live-ocr/live-ocr-state.svelte.ts";
import {
  commands,
  type FrameDiagnostics,
  type FrameVerdict,
  type LineDiagnostic,
  type LineVerdict,
  type PreviewResult,
  type SignalDiagnostics,
} from "#lib/bindings.ts";

const line = (text: string, verdict: LineVerdict, confidence = 0.9): LineDiagnostic => ({
  text,
  text_unstripped: null,
  confidence,
  bbox: [1, 2, 3, 4],
  verdict,
});

const frame = (verdict: FrameVerdict, lines: LineDiagnostic[] = []): FrameDiagnostics => ({
  verdict,
  lines,
  recognition_replayed: false,
});

const result = (
  diagnostics: FrameDiagnostics,
  emitted: string[] = [],
  extra: Partial<PreviewResult> = {},
): PreviewResult =>
  ({
    recognized: emitted.map((text) => ({ text, confidence: 0.9, bbox: null, appearance: null })),
    recognized_raw: [],
    captured_png: "png",
    timings: {},
    capture_ms: 0,
    total_ms: 0,
    det_crop_pngs: [],
    diagnostics,
    signal_diagnostics: null,
    signal_pixel_counts: [],
    ...extra,
  }) as unknown as PreviewResult;

const context = { presetName: "preset.json", roiName: "dialog", settings: DEFAULT_SETTINGS };

const noContext = { signal: null, perSignal: [], signalConfig: null, replayed: false };

describe("line explanations name the gate, the measurement and the field to fix", () => {
  test.each<[LineVerdict, number | null, RegExp, RegExp | null]>([
    [{ kind: "kept" }, 0.9, /wszystkie filtry/, null],
    [{ kind: "center_line", left: 0.05, right: 0.1 }, 0.9, /5%–10%/, /center_line_filter/],
    [{ kind: "center_line", left: null, right: null }, 0.9, /—–—/, /center_line_filter/],
    [{ kind: "too_short", chars: 1, min: 2 }, 0.9, /1 zn\. < minimum 2/, /Min\. długość/],
    [{ kind: "low_confidence", threshold: 0.85 }, 0.412, /0\.412 < próg 0\.850/, /Próg pewności/],
    [{ kind: "low_confidence", threshold: null }, null, /— < próg —/, /Próg pewności/],
    [{ kind: "speaker_color" }, 0.9, /imienia mówcy/, /speaker_label\.line_color/],
    [{ kind: "line_appearance", miss: "ink" }, 0.9, /tuszu/, /line_appearance\.ink/],
    [{ kind: "line_appearance", miss: "background" }, 0.9, /tło/, /background/],
    [{ kind: "line_appearance", miss: "height" }, 0.9, /wysokość/, /height/],
    [{ kind: "line_appearance", miss: null }, 0.9, /nie wygląda/, /^line_appearance$/],
    [{ kind: "unreadable" }, 0.9, /pusty/, /preprocessing/],
  ])("%j", (verdict, confidence, detail, fix) => {
    const why = explainLine(verdict, confidence);
    expect(why.detail).toMatch(detail);
    if (fix) expect(why.fix).toMatch(fix);
    else expect(why.fix).toBeNull();
  });
});

describe("frame explanations", () => {
  test.each<[FrameVerdict, RegExp, "ok" | "wait" | "drop"]>([
    [{ kind: "signal_mask" }, /Maska sygnału/, "drop"],
    [{ kind: "no_text_detected" }, /nie znalazł/, "drop"],
    [{ kind: "all_crops_filtered" }, /przed odczytem/, "drop"],
    [{ kind: "all_lines_rejected" }, /odrzucone/, "drop"],
    [{ kind: "emitted", count: 1 }, /Wyemitowano napis/, "ok"],
    [{ kind: "emitted", count: 2 }, /Wyemitowano 2/, "ok"],
    [{ kind: "awaiting_confirmation", seen: 1, needed: 2 }, /potwierdzenie/, "wait"],
    [{ kind: "already_emitted" }, /Już/, "wait"],
    [{ kind: "duplicate", window_ms: 2000 }, /Powtórka/, "wait"],
    [{ kind: "no_transition" }, /Brak emisji/, "wait"],
  ])("%j", (verdict, label, tone) => {
    const why = explainFrame(verdict, noContext);
    expect(why.label).toMatch(label);
    expect(why.tone).toBe(tone);
  });

  test("a replayed reading says so and the mask uses the editor's wording", () => {
    expect(
      explainFrame({ kind: "already_emitted" }, { ...noContext, replayed: true }).detail,
    ).toMatch(/poprzedniej klatki/);
    const signal: SignalDiagnostics = {
      union: 10,
      excluded: 0,
      total: 1000,
      floor: 50,
      ceilings: [null],
      variants: [],
      verdict: { kind: "below_floor" },
    };
    const why = explainFrame(
      { kind: "signal_mask" },
      {
        signal,
        perSignal: [10],
        signalConfig: { combinator: "any", min_signal_pixels: 50 },
        replayed: false,
      },
    );
    expect(why.detail).toMatch(/za mało szukanych kolorów/);
    expect(explainFrame({ kind: "signal_mask" }, noContext).detail).toMatch(/za mało pikseli/);
  });

  test("helpers format nulls and stripped speaker labels", () => {
    expect(fixed(null)).toBe("—");
    expect(fixed(0.5, 1)).toBe("0.5");
    expect(lineText({ ...line("Tak.", { kind: "kept" }), text_unstripped: "Jan: Tak." })).toBe(
      "Tak.  ⟵ Jan: Tak.",
    );
    expect(lineText(line("Tak.", { kind: "kept" }))).toBe("Tak.");
  });
});

describe("history", () => {
  test("classifies, collapses consecutive identical decisions and keeps the newest first", () => {
    const history = new OcrHistory();
    const at = (s: number) => Date.UTC(2026, 0, 1, 0, 0, s);
    const rejected = frame({ kind: "all_lines_rejected" }, [
      line("noise", { kind: "low_confidence", threshold: 0.85 }, 0.2),
    ]);
    history.record(result(rejected), context, at(0));
    const merged = history.record(result(rejected, [], { captured_png: "newer" }), context, at(1));
    expect(history.entries).toHaveLength(1);
    expect(merged).toMatchObject({ kind: "discarded", frames: 2, capturedPng: "newer" });
    expect(merged.lastAt).toBe(new Date(at(1)).toISOString());

    history.record(
      result(frame({ kind: "emitted", count: 1 }, [line("Hej", { kind: "kept" })]), ["Hej"]),
      context,
      at(2),
    );
    history.record(result(frame({ kind: "signal_mask" })), context, at(3));
    expect(history.entries.map((e) => e.kind)).toEqual(["empty", "emitted", "discarded"]);

    // A settings change is a new decision even with the same reading.
    history.record(result(frame({ kind: "signal_mask" })), {
      ...context,
      settings: { ...DEFAULT_SETTINGS, confidence_threshold: 0.5 },
    });
    expect(history.entries).toHaveLength(4);
  });

  test("keeps at most the limit and tolerates results without diagnostics", () => {
    const history = new OcrHistory();
    for (let i = 0; i < HISTORY_LIMIT + 5; i++) {
      history.record(result(frame({ kind: "emitted", count: 1 }), [`line ${i}`]), context);
    }
    expect(history.entries).toHaveLength(HISTORY_LIMIT);
    expect(history.entries[0].emitted).toEqual([`line ${HISTORY_LIMIT + 4}`]);
    const bare = history.record({ recognized_raw: [] } as unknown as PreviewResult, context);
    expect(bare.kind).toBe("empty");
  });

  test("exports oldest first, without captures unless asked", () => {
    const history = new OcrHistory();
    history.record(result(frame({ kind: "no_text_detected" })), context);
    history.record(result(frame({ kind: "emitted", count: 1 }), ["Hej"]), context);
    const rows = JSON.parse(history.toJson()) as Record<string, unknown>[];
    expect(rows.map((r) => r.kind)).toEqual(["empty", "emitted"]);
    expect(rows[0]).not.toHaveProperty("capturedPng");
    expect(JSON.parse(history.toJson(true))[0].capturedPng).toBe("png");
    history.clear();
    expect(history.entries).toEqual([]);
  });

  test("the preview state records every successful frame", async () => {
    const history = new OcrHistory();
    const state = new LiveOcrState(history);
    state.preset = { rois: [{ name: "dialog" }] } as never;
    state.roiName = "dialog";
    state.presetName = "preset.json";
    vi.spyOn(commands, "devOcrPreview").mockResolvedValue(
      result(frame({ kind: "emitted", count: 1 }), ["Hej"]),
    );
    await state.runOnce();
    expect(history.entries[0]).toMatchObject({ roiName: "dialog", emitted: ["Hej"] });
    expect(state.currentRoi).toEqual({ name: "dialog" });
    state.roiName = "missing";
    expect(state.currentRoi).toBeNull();
  });
});

test("the output shows the frame verdict and every line's reason", () => {
  const view = render(Output, {
    result: result(
      frame({ kind: "all_lines_rejected" }, [
        line("ab", { kind: "too_short", chars: 2, min: 3 }),
        line("", { kind: "unreadable" }),
      ]),
      [],
      {
        signal_diagnostics: {
          union: 120,
          excluded: 5,
          total: 1000,
          floor: 50,
          ceilings: [],
          variants: [],
          verdict: { kind: "pass" },
        },
      },
    ),
    error: null,
    recognized: [],
    stale: false,
    confidenceThreshold: 0.85,
    ready: true,
    history: new OcrHistory(),
  });
  expect(view.getByTestId("frame-verdict")).toHaveTextContent("Wszystkie linie odrzucone");
  expect(view.getByText(/2 zn\. < minimum 3/)).toBeInTheDocument();
  expect(view.getByText("(pusty odczyt)")).toBeInTheDocument();
  expect(view.getByText(/Maska sygnału: 120 px/)).toBeInTheDocument();
  expect(view.getByText(/wykluczono 5 px/)).toBeInTheDocument();
  expect(view.getByText(/Uruchom podgląd/)).toBeInTheDocument();
});

test("the history panel filters, copies and clears", async () => {
  const history = new OcrHistory();
  history.record(result(frame({ kind: "signal_mask" })), context);
  history.record(
    result(frame({ kind: "all_lines_rejected" }, [line("szum", { kind: "speaker_color" })])),
    context,
  );
  history.record(
    result(frame({ kind: "emitted", count: 1 }, [line("Hej", { kind: "kept" })]), ["Hej"]),
    context,
  );
  history.record(
    result(frame({ kind: "emitted", count: 1 }, [line("Hej", { kind: "kept" })]), ["Hej"]),
    context,
  );
  const writeText = vi.fn().mockResolvedValue(undefined);
  Object.defineProperty(navigator, "clipboard", { value: { writeText }, configurable: true });
  const view = render(HistoryPanel, { history, signalConfig: null });

  expect(view.getByTestId("history-list").children).toHaveLength(2);
  expect(view.getByText("×2")).toBeInTheDocument();
  await fireEvent.click(view.getByRole("button", { name: "Wyemitowane" }));
  expect(view.getByTestId("history-list").children).toHaveLength(1);
  await fireEvent.click(view.getByRole("button", { name: "Odrzucone" }));
  expect(view.getByTitle("szum")).toBeInTheDocument();
  await fireEvent.click(view.getByRole("button", { name: "Wszystko" }));
  await fireEvent.click(view.getByRole("switch", { name: "Klatki bez tekstu" }));
  expect(view.getByTestId("history-list").children).toHaveLength(3);
  expect(view.getByText("(bez tekstu)")).toBeInTheDocument();

  await fireEvent.click(view.getByRole("button", { name: /Kopiuj JSON/ }));
  await tick();
  expect(writeText).toHaveBeenCalledWith(history.toJson());
  expect(await view.findByText("Skopiowano")).toBeInTheDocument();

  writeText.mockRejectedValueOnce(new Error("denied"));
  await fireEvent.click(view.getByRole("button", { name: /Skopiowano|Kopiuj JSON/ }));
  expect(await view.findByRole("alert")).toHaveTextContent("Nie udało się skopiować");

  await fireEvent.click(view.getByRole("button", { name: /Wyczyść/ }));
  expect(view.getByText(/Uruchom podgląd/)).toBeInTheDocument();
  await fireEvent.click(view.getByRole("switch", { name: "Klatki bez tekstu" }));
  history.record(result(frame({ kind: "signal_mask" })), context);
  await tick();
  expect(view.getByText("Żaden wpis nie pasuje do filtra.")).toBeInTheDocument();
});
