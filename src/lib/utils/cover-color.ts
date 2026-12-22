/** An sRGB colour as 0–255 channels. */
export type Rgb = { r: number; g: number; b: number };

/**
 * Picks the colour that best represents a cover image, for tinting the page
 * around it (the "ambient" effect launchers use).
 *
 * Pixels are averaged with a weight that favours saturated, mid-bright pixels,
 * so a vivid subject wins over large black/white/grey areas (letterboxing,
 * logos, sky). The result is then nudged to a usable tint: never near-black and
 * never washed out. Pure over raw RGBA so it is testable without a canvas.
 */
export function dominantColor(rgba: Uint8ClampedArray): Rgb | null {
  let r = 0;
  let g = 0;
  let b = 0;
  let total = 0;
  for (let i = 0; i + 3 < rgba.length; i += 4) {
    const alpha = rgba[i + 3] / 255;
    if (alpha < 0.5) continue;
    const pr = rgba[i];
    const pg = rgba[i + 1];
    const pb = rgba[i + 2];
    const max = Math.max(pr, pg, pb);
    const min = Math.min(pr, pg, pb);
    const saturation = max === 0 ? 0 : (max - min) / max;
    const lightness = (max + min) / 510;
    // Favour colourful pixels that are neither near-black nor near-white.
    const weight = 0.05 + saturation * saturation * (1 - Math.abs(lightness - 0.5) * 2);
    r += pr * weight;
    g += pg * weight;
    b += pb * weight;
    total += weight;
  }
  if (total === 0) return null;
  return normalizeTint({ r: r / total, g: g / total, b: b / total });
}

/** Lifts very dark averages and caps very bright ones so the tint stays visible but calm. */
function normalizeTint({ r, g, b }: Rgb): Rgb {
  const max = Math.max(r, g, b, 1);
  const target = Math.min(Math.max(max, 140), 220);
  const scale = target / max;
  return {
    r: Math.round(Math.min(255, r * scale)),
    g: Math.round(Math.min(255, g * scale)),
    b: Math.round(Math.min(255, b * scale)),
  };
}

/**
 * Loads `src` and returns its dominant colour, or `null` when the image cannot
 * be read (no canvas, decode failure, or a cross-origin image without CORS).
 * Samples a 24×24 downscale: enough for an average, cheap on every selection.
 */
export async function coverColor(src: string): Promise<Rgb | null> {
  if (!src) return null;
  try {
    const image = new Image();
    image.crossOrigin = "anonymous";
    image.decoding = "async";
    image.src = src;
    await image.decode();
    const canvas = document.createElement("canvas");
    canvas.width = 24;
    canvas.height = 24;
    const context = canvas.getContext("2d", { willReadFrequently: true });
    if (!context) return null;
    context.drawImage(image, 0, 0, canvas.width, canvas.height);
    return dominantColor(context.getImageData(0, 0, canvas.width, canvas.height).data);
  } catch {
    return null;
  }
}

/**
 * The ambient tint as an inline style: the cover colour fades from the top of
 * the surface into its normal background, so only the area behind the cover
 * and title is coloured and body text keeps the regular contrast.
 */
export function ambientStyle(rgb: Rgb | null): string | undefined {
  if (!rgb) return undefined;
  const c = `${rgb.r} ${rgb.g} ${rgb.b}`;
  return `background-image: linear-gradient(to bottom, rgb(${c} / 0.3), rgb(${c} / 0.08) 18rem, transparent 30rem);`;
}
