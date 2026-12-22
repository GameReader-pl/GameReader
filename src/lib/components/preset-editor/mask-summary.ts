// Names the options of one mask colour that its folded row does not show.
import type { SubtitleSignal } from "#lib/bindings.ts";
import { colorModelOf } from "./color-model";

export function colorOptionsInUse(color: SubtitleSignal): string[] {
  const used: string[] = [];
  const model = colorModelOf(color);
  if (model === "rgb") used.push("R/G/B");
  if (model === "hsv") used.push("HSV");
  if (color.outline) used.push("obrys");
  if (color.max_ratio != null) used.push("maksimum");
  return used;
}
