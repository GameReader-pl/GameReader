// What the screenshot test can tell from screenshots at several resolutions:
// whether the game's subtitles grow with the screen or keep their pixel size,
// whether the area's `ui_scale` agrees, and whether the preset only works at
// some resolutions. Pure, so it is tested without the backend.
import type { RoiPreset, UiScale } from "#lib/bindings.ts";
import type { Repair } from "./frame-outcome";
import { UI_SCALE, isAnchored, mapSpecToFramePx, stretchGeometry, uiScaleOf } from "./roi-geometry";

/** One screenshot's test result, reduced to what the diagnosis reads. */
export type ScalingSample = {
  frameId: string;
  width: number;
  height: number;
  /** The author says a subtitle is on it. */
  hasSubtitle: boolean;
  /** The test agreed with the author's answer. */
  ok: boolean;
  /** Answered at all (unanswered screenshots do not count as passing or failing). */
  answered: boolean;
  /** Line heights as shares of the area's crop height, read and removed lines. */
  lineHeightRatios: number[];
};

export type ScalingProblem = {
  text: string;
  repair: Repair;
  /** The screenshot to open with the repair. */
  frameId: string;
  /** The control in Ramka the repair should bring into view. */
  focus?: "ui-scale" | "anchor";
  /** A change the test can make itself, without opening Ramka. */
  fix?: { label: string; uiScale: UiScale };
};

export type ScalingDiagnosis = {
  /** Shown when the screenshots cannot answer the question yet. */
  hint: string | null;
  problems: ScalingProblem[];
};

/** Two heights within this relative distance are "the same". */
const SAME = 0.15;

type Group = {
  key: string;
  width: number;
  height: number;
  samples: ScalingSample[];
};

function groupByResolution(samples: readonly ScalingSample[]): Group[] {
  const groups = new Map<string, Group>();
  for (const sample of samples) {
    const key = `${sample.width}×${sample.height}`;
    const group = groups.get(key) ?? {
      key,
      width: sample.width,
      height: sample.height,
      samples: [],
    };
    group.samples.push(sample);
    groups.set(key, group);
  }
  // Smallest first, so messages read low → high.
  return [...groups.values()].sort((a, b) => a.width * a.height - b.width * b.height);
}

function median(values: readonly number[]): number | null {
  if (values.length === 0) return null;
  const sorted = [...values].sort((a, b) => a - b);
  const mid = Math.floor(sorted.length / 2);
  return sorted.length % 2 === 1 ? sorted[mid] : (sorted[mid - 1] + sorted[mid]) / 2;
}

/** Median subtitle line height in screen pixels for one resolution. */
function subtitleHeightPx(group: Group, roi: RoiPreset): number | null {
  const geometry = roi.geometry ?? stretchGeometry();
  const cropHeight = mapSpecToFramePx(roi.rect, geometry, group.width, group.height).height;
  const heights = group.samples
    .filter((s) => s.hasSubtitle)
    .flatMap((s) => s.lineHeightRatios.map((r) => r * cropHeight));
  return median(heights);
}

/** What the heights say, or `null` when they say nothing clear. */
function observedScale(
  low: { group: Group; px: number },
  high: { group: Group; px: number },
): UiScale | null {
  // How much a growing interface grows between the two: the smaller axis
  // ratio, as `RoiSpec::to_pixels` scales an anchored area.
  const screen = Math.min(high.group.width / low.group.width, high.group.height / low.group.height);
  if (Math.abs(screen - 1) < SAME) return null; // Same scale: no evidence.
  const text = high.px / low.px;
  if (Math.abs(text - 1) < SAME) return UI_SCALE.Fixed;
  if (Math.abs(text / screen - 1) < SAME) return UI_SCALE.WithResolution;
  return null;
}

function scaleProblem(
  roi: RoiPreset,
  low: { group: Group; px: number },
  high: { group: Group; px: number },
): ScalingProblem | null {
  const observed = observedScale(low, high);
  if (observed === null) return null;
  const geometry = roi.geometry ?? stretchGeometry();
  // A stretched area grows with the screen too.
  const configured = uiScaleOf(geometry);
  if (observed === configured) return null;
  const heights = `${Math.round(low.px)} px na ${low.group.key} i ${Math.round(high.px)} px na ${high.group.key}`;
  const frameId = high.group.samples.find((s) => s.hasSubtitle)?.frameId ?? "";
  if (observed === UI_SCALE.Fixed) {
    if (!isAnchored(geometry)) {
      return {
        text: `Napisy mają tę samą wysokość w każdej rozdzielczości (${heights}). Zakotwicz obszar w Ramce, a potem ustaw „Zawsze tyle samo pikseli”.`,
        repair: { section: "area", label: "Zakotwicz w Ramce" },
        frameId,
        focus: "anchor",
      };
    }
    return {
      text: `Napisy mają tę samą wysokość w każdej rozdzielczości (${heights}), a ramka rośnie z rozdzielczością.`,
      repair: { section: "area", label: "Pokaż w Ramce" },
      frameId,
      focus: "ui-scale",
      fix: { label: "Ustaw „Zawsze tyle samo pikseli”", uiScale: UI_SCALE.Fixed },
    };
  }
  return {
    text: `Napisy rosną z rozdzielczością (${heights}), a ramka ma zawsze tyle samo pikseli.`,
    repair: { section: "area", label: "Pokaż w Ramce" },
    frameId,
    focus: "ui-scale",
    fix: { label: "Ustaw „Rosną z rozdzielczością”", uiScale: UI_SCALE.WithResolution },
  };
}

function onlySomeResolutionsWork(groups: readonly Group[]): ScalingProblem | null {
  const answered = groups.filter((g) => g.samples.some((s) => s.answered));
  const failing = answered.filter((g) => g.samples.some((s) => s.answered && !s.ok));
  const working = answered.filter((g) => g.samples.every((s) => !s.answered || s.ok));
  if (failing.length === 0 || working.length === 0) return null;
  const first = failing[0].samples.find((s) => s.answered && !s.ok);
  return {
    text: `Preset działa tylko w części rozdzielczości: dobrze na ${working
      .map((g) => g.key)
      .join(", ")}, z problemami na ${failing.map((g) => g.key).join(", ")}.`,
    repair: { section: "area", label: "Sprawdź Ramkę" },
    frameId: first?.frameId ?? "",
  };
}

/**
 * Reads the test results across resolutions. With screenshots at one
 * resolution only a hint is returned; nothing is reported as a problem.
 */
export function diagnoseScaling(
  samples: readonly ScalingSample[],
  roi: RoiPreset | null,
): ScalingDiagnosis {
  if (!roi || samples.length === 0) return { hint: null, problems: [] };
  const groups = groupByResolution(samples);
  if (groups.length < 2) {
    return {
      hint: "Dodaj zrzut w innej rozdzielczości, aby sprawdzić, czy preset działa także przy niej.",
      problems: [],
    };
  }
  const problems: ScalingProblem[] = [];
  const measured = groups
    .map((group) => ({ group, px: subtitleHeightPx(group, roi) }))
    .filter((m): m is { group: Group; px: number } => m.px !== null && m.px > 0);
  if (measured.length >= 2) {
    const problem = scaleProblem(roi, measured[0], measured[measured.length - 1]);
    if (problem) problems.push(problem);
  }
  const split = onlySomeResolutionsWork(groups);
  if (split) problems.push(split);
  const hint =
    measured.length < 2
      ? "Oznacz napis na zrzutach w dwóch rozdzielczościach, aby sprawdzić skalowanie napisów."
      : null;
  return { hint, problems };
}
