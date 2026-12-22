export type Rgb = [number, number, number];

export type ColorSwatch = {
  rgb: Rgb;
  label: string;
};

/**
 * Ready-made signal colours for the in-app chooser. Subtitle masks are
 * usually white/yellow, but HUD text and stylised captions cover the rest of
 * the palette. The screenshot sampler handles anything not listed here.
 */
export const SIGNAL_SWATCHES: readonly ColorSwatch[] = [
  { rgb: [255, 255, 255], label: "Biały" },
  { rgb: [212, 212, 212], label: "Jasny szary" },
  { rgb: [138, 138, 138], label: "Szary" },
  { rgb: [0, 0, 0], label: "Czarny" },
  { rgb: [255, 255, 0], label: "Żółty" },
  { rgb: [255, 212, 0], label: "Złoty" },
  { rgb: [255, 138, 0], label: "Pomarańczowy" },
  { rgb: [255, 59, 48], label: "Czerwony" },
  { rgb: [52, 199, 89], label: "Zielony" },
  { rgb: [0, 212, 255], label: "Turkusowy" },
  { rgb: [59, 130, 246], label: "Niebieski" },
  { rgb: [217, 70, 239], label: "Różowy" },
];

function clampChannel(channel: number): number {
  return Math.max(0, Math.min(255, Math.round(channel)));
}

/** Formats an RGB tuple the way authors read and type it: `255/255/255`. */
export function formatRgb(color: readonly number[]): string {
  return color.slice(0, 3).map(clampChannel).join("/");
}

/** CSS colour for an RGB tuple (used for swatch backgrounds). */
export function rgbCss(color: readonly number[]): string {
  const [r, g, b] = color.slice(0, 3).map(clampChannel);
  return `rgb(${r} ${g} ${b})`;
}

/**
 * Parses three integer channels in `[0, 255]` separated by `/`, commas or
 * whitespace (`255/255/255`, `255, 255, 255`, `255 255 255`). Returns `null`
 * for anything else — no clamping, so a typo is reported instead of silently
 * becoming a different colour.
 */
export function parseRgb(text: string): Rgb | null {
  const parts = text
    .replaceAll(/[/,\s]/g, " ")
    .split(" ")
    .filter((part) => part !== "");
  if (parts.length !== 3) return null;
  const channels = parts.map((part) => (/^\d{1,3}$/.test(part) ? Number(part) : Number.NaN));
  if (channels.some((channel) => !Number.isInteger(channel) || channel > 255)) return null;
  return channels as Rgb;
}

/** Channel-wise equality of two RGB tuples. */
export function sameRgb(a: readonly number[], b: readonly number[]): boolean {
  return a[0] === b[0] && a[1] === b[1] && a[2] === b[2];
}
