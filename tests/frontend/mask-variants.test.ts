// @vitest-environment node
import { expect, test } from "vitest";

import type { SignalDiagnostics, SubtitleDetectionConfig } from "#lib/bindings.ts";
import {
  copyVariants,
  hasVariants,
  removeSignalFromVariants,
  seedVariants,
  variantsError,
  withVariantLegacyFloor,
} from "#lib/components/preset-editor/mask-variants.ts";
import { suggestThresholds } from "#lib/components/preset-editor/mask-tuning.ts";
import { rejectReason, termSignalsLabel } from "#lib/components/preset-editor/signal-verdict.ts";
import { signalDetectionError } from "#lib/components/preset-editor/signal-detection-model.ts";
import type { VerifyResult } from "#lib/components/preset-editor/preset-editor-state.svelte.ts";

const white = { color: [255, 255, 255] as [number, number, number], tolerance: 5 };
const black = { color: [0, 0, 0] as [number, number, number], tolerance: 5 };
const orange = { color: [255, 160, 0] as [number, number, number], tolerance: 10 };

/** Black box with white text or black box with orange text. */
const twoStyles: SubtitleDetectionConfig = {
  signals: [black, white, orange],
  combinator: "any",
  min_signal_pixels: 10,
  variants: [
    {
      terms: [
        { signals: [0], min_ratio: 0.3 },
        { signals: [1], min_ratio: 0.01, max_ratio: 0.2 },
      ],
    },
    {
      terms: [
        { signals: [0], min_ratio: 0.3 },
        { signals: [2], min_ratio: 0.02 },
      ],
    },
  ],
};

test("variants are optional and a condition names its colours", () => {
  expect(hasVariants({})).toBe(false);
  expect(hasVariants({ variants: [] })).toBe(false);
  expect(hasVariants(twoStyles)).toBe(true);
  expect(termSignalsLabel({ signals: [1] })).toBe("kolor 2");
  expect(termSignalsLabel({ signals: [1, 2] })).toBe("kolory 2 lub 3");
});

test("copies are deep and keep only set ceilings", () => {
  const copy = copyVariants(twoStyles.variants!);
  copy[0].terms[0].signals.push(2);
  expect(twoStyles.variants![0].terms[0].signals).toEqual([0]);
  expect("max_ratio" in copy[1].terms[1]).toBe(false);
  expect(copy[0].terms[1].max_ratio).toBe(0.2);
});

test("older apps get the permissive any rule at the smallest term floor", () => {
  const saved = withVariantLegacyFloor({ ...twoStyles, combinator: "all", min_ratio: 0.5 });
  expect(saved.combinator).toBe("any");
  expect(saved.min_ratio).toBe(0.01);
  const plain = { ...twoStyles, variants: [] };
  expect(withVariantLegacyFloor(plain)).toBe(plain);
});

test("seeding spells the current mask as one variant with a term per signal", () => {
  expect(seedVariants({ ...twoStyles, min_ratio: 0.02 }, null)).toEqual([
    {
      terms: [
        { signals: [0], min_ratio: 0.02 },
        { signals: [1], min_ratio: 0.02 },
        { signals: [2], min_ratio: 0.02 },
      ],
    },
  ]);
  expect(
    seedVariants({ signals: [white], combinator: "all", min_signal_pixels: 50 }, 1000),
  ).toEqual([{ terms: [{ signals: [0], min_ratio: 0.05 }] }]);
  expect(seedVariants({ signals: [], combinator: "any", min_signal_pixels: 50 }, null)).toEqual([
    { terms: [{ signals: [0], min_ratio: 0.005 }] },
  ]);
});

test("removing a signal shifts indices and drops emptied terms and variants", () => {
  expect(removeSignalFromVariants(twoStyles.variants!, 1)).toEqual([
    { terms: [{ signals: [0], min_ratio: 0.3 }] },
    {
      terms: [
        { signals: [0], min_ratio: 0.3 },
        { signals: [1], min_ratio: 0.02 },
      ],
    },
  ]);
  expect(removeSignalFromVariants([{ terms: [{ signals: [0], min_ratio: 0.1 }] }], 0)).toEqual([]);
});

test("validation mirrors gr-core's variant rules", () => {
  const withTerm = (term: object) => ({
    ...twoStyles,
    variants: [{ terms: [{ signals: [0], min_ratio: 0.1, ...term }] }],
  });
  expect(variantsError(twoStyles)).toBeNull();
  expect(signalDetectionError(twoStyles)).toBeNull();
  expect(variantsError({ ...twoStyles, variants: [] })).toBeNull();
  expect(
    variantsError({
      ...twoStyles,
      variants: Array.from({ length: 9 }, () => twoStyles.variants![0]),
    }),
  ).toBe("najwyżej 8 wariantów");
  expect(variantsError({ ...twoStyles, signals: Array.from({ length: 65 }, () => white) })).toBe(
    "warianty obsługują najwyżej 64 kolory",
  );
  expect(variantsError({ ...twoStyles, variants: [{ terms: [] }] })).toBe(
    "wariant 1 nie ma warunków",
  );
  expect(
    variantsError({
      ...twoStyles,
      variants: [{ terms: Array.from({ length: 9 }, () => ({ signals: [0], min_ratio: 0 })) }],
    }),
  ).toBe("wariant 1 ma więcej niż 8 warunków");
  expect(variantsError(withTerm({ signals: [] }))).toBe(
    "wariant 1, warunek 1: wybierz co najmniej jeden kolor",
  );
  expect(variantsError(withTerm({ signals: [3] }))).toBe(
    "wariant 1, warunek 1: wskazuje nieistniejący kolor",
  );
  expect(variantsError(withTerm({ min_ratio: 1.5 }))).toBe(
    "wariant 1, warunek 1: minimum musi mieścić się w 0–100% obszaru",
  );
  expect(variantsError(withTerm({ max_ratio: 0 }))).toBe(
    "wariant 1, warunek 1: maksimum musi być większe od 0% i najwyżej 100% obszaru",
  );
  expect(variantsError(withTerm({ max_ratio: 0.05 }))).toBe(
    "wariant 1, warunek 1: maksimum jest poniżej minimum",
  );
});

function diagnostics(
  terms: { count: number; floor: number; ceiling?: number }[][],
): SignalDiagnostics {
  const variants = terms.map((v) => {
    const t = v.map((x) => ({ count: x.count, floor: x.floor, ceiling: x.ceiling ?? null }));
    return {
      terms: t,
      holds: t.every((x) => x.count >= x.floor && (x.ceiling === null || x.count <= x.ceiling)),
    };
  });
  return {
    union: 0,
    variants,
    excluded: 0,
    total: 1000,
    floor: 0,
    ceilings: [null, null, null],
    verdict: variants.some((v) => v.holds) ? { kind: "pass" } : { kind: "no_variant" },
  };
}

test("a rejected frame names the variant closest to holding and its failing term", () => {
  const below = diagnostics([
    [
      { count: 100, floor: 300 },
      { count: 0, floor: 10 },
    ],
    [
      { count: 400, floor: 300 },
      { count: 5, floor: 20 },
    ],
  ]);
  expect(rejectReason(below, [], twoStyles)).toBe(
    "żaden wariant nie pasuje — najbliżej był wariant 2: kolor 3 poniżej minimum (0,5% < 2%)",
  );
  const above = diagnostics([[{ count: 300, floor: 10, ceiling: 200 }]]);
  expect(rejectReason(above, [], { combinator: "any", variants: [twoStyles.variants![0]] })).toBe(
    "żaden wariant nie pasuje — kolor 1 powyżej maksimum (30% > 20%)",
  );
  expect(rejectReason(above, [], { combinator: "any" })).toBe(
    "żaden wariant nie pasuje — warunek 1 powyżej maksimum (30% > 20%)",
  );
  expect(rejectReason({ ...above, variants: [] }, [], twoStyles)).toBe("żaden wariant nie pasuje");
  expect(rejectReason(diagnostics([[{ count: 50, floor: 10 }]]), [], twoStyles)).toBeNull();
});

function row(frameId: string, terms: number[][]): VerifyResult {
  const d = diagnostics(terms.map((v) => v.map((count) => ({ count, floor: 0 }))));
  return {
    frameId,
    originLabel: frameId,
    thumbBlobUrl: "",
    signalBlocked: false,
    signalPixelCount: 0,
    signalDiagnostics: d,
    signalPixelCounts: [],
    recognizedCount: 1,
    recognizedText: [],
    rejectedReason: null,
    appearanceRejected: false,
    totalMs: 1,
  };
}

test("tuning suggests a floor per term from the frames of that variant's style", () => {
  const results = [
    row("white", [
      [400, 40],
      [400, 0],
    ]),
    row("orange", [
      [350, 0],
      [350, 60],
    ]),
    row("other", [
      [0, 30],
      [0, 0],
    ]),
    row("sky", [
      [100, 10],
      [100, 20],
    ]),
  ];
  const labels = { white: "text", orange: "text", other: "text", sky: "no_text" } as const;
  const suggestion = suggestThresholds(results, labels, twoStyles);
  expect(suggestion).toMatchObject({ floorRatio: null, ceilings: [] });
  expect(suggestion?.variants?.uncovered).toBe(1);
  const floors = suggestion?.variants?.termFloors ?? [];
  [
    [0.25, 0.025],
    [0.225, 0.04],
  ].forEach((expected, v) =>
    expected.forEach((floor, t) => expect(floors[v][t]).toBeCloseTo(floor, 10)),
  );
  expect(suggestThresholds(results, { white: "text" }, twoStyles)).toBeNull();
  const noStyle = suggestThresholds(
    [row("w", [[0, 5]]), row("n", [[0, 0]])],
    {
      w: "text",
      n: "no_text",
    },
    twoStyles,
  );
  expect(noStyle?.variants?.termFloors).toEqual([[null, null]]);
});
