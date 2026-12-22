// @vitest-environment node
import { expect, test } from "vitest";

import type { SignalDiagnostics } from "#lib/bindings.ts";
import {
  labelOutcome,
  scoreLabels,
  suggestThresholds,
} from "#lib/components/preset-editor/mask-tuning.ts";
import type {
  FrameLabel,
  VerifyResult,
} from "#lib/components/preset-editor/preset-editor-state.svelte.ts";

/** A verify row whose mask saw `perSignal` pixels in a 1000-pixel ROI. */
function result(frameId: string, perSignal: number[], pass = true, union?: number): VerifyResult {
  const all = union ?? Math.max(0, ...perSignal);
  const diagnostics: SignalDiagnostics = {
    union: all,
    variants: [],
    excluded: 0,
    total: 1000,
    floor: 0,
    ceilings: perSignal.map(() => null),
    verdict: pass ? { kind: "pass" } : { kind: "below_floor" },
  };
  return {
    frameId,
    originLabel: frameId,
    thumbBlobUrl: "",
    signalBlocked: !pass,
    signalPixelCount: diagnostics.union,
    signalDiagnostics: diagnostics,
    signalPixelCounts: perSignal,
    recognizedCount: 1,
    recognizedText: [],
    rejectedReason: null,
    appearanceRejected: false,
    totalMs: 1,
  };
}

test("outcomes compare the mask's decision with the label", () => {
  expect(labelOutcome(result("a", [10]), "text")).toBe("hit");
  expect(labelOutcome(result("a", [10], false), "text")).toBe("miss");
  expect(labelOutcome(result("a", [10]), "no_text")).toBe("false_alarm");
  expect(labelOutcome(result("a", [10], false), "no_text")).toBe("rejected");
  // Without diagnostics (no mask, or a failed run) the blocked flag decides.
  const bare = { ...result("a", [10], false), signalDiagnostics: null };
  expect(labelOutcome(bare, "text")).toBe("miss");
});

test("the score counts only labelled frames", () => {
  const results = [
    result("hit", [50]),
    result("miss", [5], false),
    result("alarm", [40]),
    result("ok", [0], false),
    result("unlabelled", [40]),
  ];
  const labels: Record<string, FrameLabel> = {
    hit: "text",
    miss: "text",
    alarm: "no_text",
    ok: "no_text",
    gone: "text",
  };
  expect(scoreLabels(results, labels)).toEqual({
    hits: 1,
    misses: 1,
    falseAlarms: 1,
    rejected: 1,
    labelled: 4,
  });
});

test("a separable set gets a floor halfway between the two groups", () => {
  const results = [result("t1", [40]), result("t2", [60]), result("n1", [10]), result("n2", [0])];
  const labels: Record<string, FrameLabel> = {
    t1: "text",
    t2: "text",
    n1: "no_text",
    n2: "no_text",
  };
  const suggestion = suggestThresholds(results, labels, { combinator: "any" });
  expect(suggestion?.floorRatio).toBeCloseTo(0.025);
  expect(suggestion?.ceilings).toEqual([]);
});

test("under all the weakest signal is what the floor must clear", () => {
  const results = [result("t", [30, 200], true, 220), result("n", [10, 900], true, 905)];
  const labels: Record<string, FrameLabel> = { t: "text", n: "no_text" };
  expect(suggestThresholds(results, labels, { combinator: "all" })?.floorRatio).toBeCloseTo(0.02);
  // Under `any` the flooded scene outweighs the subtitle: a ceiling is needed.
  const anySuggestion = suggestThresholds(results, labels, { combinator: "any" });
  expect(anySuggestion?.floorRatio).toBeCloseTo(0.198);
  expect(anySuggestion?.ceilings).toEqual([{ signal: 1, ratio: 0.55 }]);
});

test("no suggestion without both labels, and no floor when a subtitle frame has no match", () => {
  const labels: Record<string, FrameLabel> = { t: "text" };
  expect(suggestThresholds([result("t", [10])], labels, { combinator: "any" })).toBeNull();
  const noDiagnostics = { ...result("n", [1]), signalDiagnostics: null };
  expect(
    suggestThresholds(
      [result("t", [10]), noDiagnostics],
      { t: "text", n: "no_text" },
      { combinator: "any" },
    ),
  ).toBeNull();
  expect(
    suggestThresholds(
      [result("t", [0]), result("n", [5])],
      { t: "text", n: "no_text" },
      { combinator: "any" },
    ),
  ).toEqual({ floorRatio: null, ceilings: [] });
  expect(
    suggestThresholds(
      [result("t", []), result("n", [])],
      { t: "text", n: "no_text" },
      { combinator: "all" },
    ),
  ).toEqual({ floorRatio: null, ceilings: [] });
});
