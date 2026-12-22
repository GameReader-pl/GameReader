import { expect, test } from "vitest";
import {
  diagnoseScaling,
  type ScalingSample,
} from "#lib/components/preset-editor/resolution-scaling.ts";
import { anchoredGeometry, stretchGeometry } from "#lib/components/preset-editor/roi-geometry.ts";
import type { RoiGeometry, RoiPreset, UiScale } from "#lib/bindings.ts";

// The area is authored on 1920×1080: 960×108 px, bottom centre. Anchored and
// growing with the screen it is 1280×144 px on 2560×1440; with a fixed-size
// interface it stays 960×108 px. Line heights below are whole screen pixels
// divided by those crop heights, so each case states the pixel height it
// stands for.
const RECT = { x: 0.25, y: 0.85, width: 0.5, height: 0.1 };
const REFERENCE = { width: 1920, height: 1080 };

const roi = (geometry: RoiGeometry): RoiPreset =>
  ({ name: "napisy", rect: RECT, geometry }) as unknown as RoiPreset;
const anchored = (uiScale?: UiScale) => roi(anchoredGeometry(REFERENCE, "bottom_center", uiScale));

function shot(
  frameId: string,
  [width, height]: [number, number],
  linePx: number[],
  cropHeight: number,
  patch: Partial<ScalingSample> = {},
): ScalingSample {
  return {
    frameId,
    width,
    height,
    hasSubtitle: true,
    ok: true,
    answered: true,
    lineHeightRatios: linePx.map((px) => px / cropHeight),
    ...patch,
  };
}

const P1080: [number, number] = [1920, 1080];
const P1440: [number, number] = [2560, 1440];

test("subtitles that grow with the screen agree with the default: no problem", () => {
  // 24 px at 1080p, 32 px at 1440p: the same ×4/3 as the screen.
  const samples = [shot("a", P1080, [24, 24], 108), shot("b", P1440, [32, 32], 144)];
  expect(diagnoseScaling(samples, anchored())).toEqual({ hint: null, problems: [] });
  expect(diagnoseScaling(samples, anchored("with_resolution"))).toEqual({
    hint: null,
    problems: [],
  });
});

test("subtitles with the same pixel height under the default point to Ramka", () => {
  // 24 px at both resolutions: the game's interface does not grow.
  const samples = [shot("a", P1080, [24], 108), shot("b", P1440, [24], 144)];
  const { hint, problems } = diagnoseScaling(samples, anchored());
  expect(hint).toBeNull();
  expect(problems).toHaveLength(1);
  expect(problems[0]).toEqual({
    text: "Napisy mają tę samą wysokość w każdej rozdzielczości (24 px na 1920×1080 i 24 px na 2560×1440), a ramka rośnie z rozdzielczością.",
    repair: { section: "area", label: "Pokaż w Ramce" },
    frameId: "b",
    focus: "ui-scale",
    fix: { label: "Ustaw „Zawsze tyle samo pikseli”", uiScale: "fixed" },
  });
});

test("the same pixel heights with a fixed-size interface set: no problem", () => {
  // Fixed keeps the crop at 108 px, so 24 px is the same share at both.
  const samples = [shot("a", P1080, [24], 108), shot("b", P1440, [24], 108)];
  expect(diagnoseScaling(samples, anchored("fixed")).problems).toEqual([]);
});

test("growing subtitles with a fixed-size interface set ask for the default back", () => {
  const samples = [shot("a", P1080, [24], 108), shot("b", P1440, [32], 108)];
  const [problem] = diagnoseScaling(samples, anchored("fixed")).problems;
  expect(problem.text).toBe(
    "Napisy rosną z rozdzielczością (24 px na 1920×1080 i 32 px na 2560×1440), a ramka ma zawsze tyle samo pikseli.",
  );
  expect(problem.repair).toEqual({ section: "area", label: "Pokaż w Ramce" });
  expect(problem.fix).toEqual({
    label: "Ustaw „Rosną z rozdzielczością”",
    uiScale: "with_resolution",
  });
});

test("a stretched area with fixed-size subtitles is told to anchor first", () => {
  const samples = [shot("a", P1080, [24], 108), shot("b", P1440, [24], 144)];
  const [problem] = diagnoseScaling(samples, roi(stretchGeometry())).problems;
  expect(problem.text).toContain(
    "Zakotwicz obszar w Ramce, a potem ustaw „Zawsze tyle samo pikseli”.",
  );
  // A stretched area cannot take the fix yet, so the test only points at it.
  expect(problem.fix).toBeUndefined();
  expect(problem).toMatchObject({ focus: "anchor", repair: { label: "Zakotwicz w Ramce" } });
});

test("heights that fit neither model and resolutions of one scale give no verdict", () => {
  // ×1.5 against a ×4/3 screen: neither fixed nor growing.
  const unclear = [shot("a", P1080, [20], 108), shot("b", P1440, [30], 144)];
  expect(diagnoseScaling(unclear, anchored()).problems).toEqual([]);
  // 16:9 and 21:9 at the same height: an anchored area keeps its scale, so
  // equal heights are no evidence of a fixed interface.
  const sameScale = [shot("a", P1080, [24], 108), shot("b", [2560, 1080], [24], 108)];
  expect(diagnoseScaling(sameScale, anchored()).problems).toEqual([]);
});

test("the median ignores one misread line", () => {
  // One 60 px outlier at 1440p does not hide that the rest stayed at 24 px.
  const samples = [shot("a", P1080, [24, 24, 24], 108), shot("b", P1440, [24, 24, 60], 144)];
  expect(diagnoseScaling(samples, anchored()).problems).toHaveLength(1);
});

test("a preset that only works at some resolutions is reported", () => {
  const samples = [
    shot("a", P1080, [24], 108),
    shot("b", P1440, [32], 144, { ok: false }),
    shot("c", P1440, [32], 144),
  ];
  const { problems } = diagnoseScaling(samples, anchored());
  expect(problems).toEqual([
    {
      text: "Preset działa tylko w części rozdzielczości: dobrze na 1920×1080, z problemami na 2560×1440.",
      repair: { section: "area", label: "Sprawdź Ramkę" },
      frameId: "b",
    },
  ]);
});

test("failing at every resolution or unanswered screenshots are not a resolution split", () => {
  const everywhere = [
    shot("a", P1080, [24], 108, { ok: false }),
    shot("b", P1440, [32], 144, { ok: false }),
  ];
  expect(diagnoseScaling(everywhere, anchored()).problems).toEqual([]);
  const unanswered = [
    shot("a", P1080, [24], 108),
    shot("b", P1440, [32], 144, { ok: false, answered: false }),
  ];
  expect(diagnoseScaling(unanswered, anchored()).problems).toEqual([]);
});

test("one resolution gives only the hint, never a problem", () => {
  const samples = [shot("a", P1080, [24], 108, { ok: false }), shot("b", P1080, [40], 108)];
  expect(diagnoseScaling(samples, anchored())).toEqual({
    hint: "Dodaj zrzut w innej rozdzielczości, aby sprawdzić, czy preset działa także przy niej.",
    problems: [],
  });
});

test("without marked subtitles at two resolutions the scaling cannot be read", () => {
  const samples = [
    shot("a", P1080, [24], 108),
    shot("b", P1440, [24], 144, { hasSubtitle: false }),
  ];
  expect(diagnoseScaling(samples, anchored())).toEqual({
    hint: "Oznacz napis na zrzutach w dwóch rozdzielczościach, aby sprawdzić skalowanie napisów.",
    problems: [],
  });
});

test("nothing to say without an area or screenshots", () => {
  expect(diagnoseScaling([], anchored())).toEqual({ hint: null, problems: [] });
  expect(diagnoseScaling([shot("a", P1080, [24], 108)], null)).toEqual({
    hint: null,
    problems: [],
  });
});
