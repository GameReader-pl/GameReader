export interface CardGradient {
  from: string;
  via?: string;
  to: string;
}

function hashSeed(seed: string): number {
  let h = 0x811c9dc5;
  for (let i = 0; i < seed.length; i++) {
    h ^= seed.charCodeAt(i);
    h = (h * 0x01000193) >>> 0;
  }
  return h >>> 0;
}

function rng(seed: number) {
  let s = seed || 1;
  return () => {
    s = (s * 1664525 + 1013904223) >>> 0;
    return s / 0xffffffff;
  };
}

function inRange(r: () => number, min: number, max: number): number {
  return min + r() * (max - min);
}

function oklch(lightness: number, chroma: number, hue: number): string {
  return `oklch(${lightness.toFixed(3)} ${chroma.toFixed(3)} ${hue.toFixed(1)})`;
}

export function cardGradientFor(seed: string | null | undefined): CardGradient {
  const r = rng(hashSeed(seed || "default"));
  const hue = inRange(r, 250, 290);
  const hue2 = hue + inRange(r, -25, 25);
  const chroma = inRange(r, 0.16, 0.22);
  const chroma2 = inRange(r, 0.1, 0.18);
  const from = oklch(inRange(r, 0.18, 0.32), chroma, hue);
  const via = oklch(inRange(r, 0.14, 0.26), chroma * 0.9, hue + inRange(r, -10, 10));
  const to = oklch(inRange(r, 0.1, 0.22), chroma2, hue2);
  return { from, via, to };
}

export function heroGradientFor(seed: string | null | undefined): CardGradient {
  const r = rng(hashSeed(`hero:${seed || "default"}`));
  const hue = inRange(r, 255, 285);
  const hue2 = hue + inRange(r, -20, 20);
  const chroma = inRange(r, 0.22, 0.28);
  const from = oklch(inRange(r, 0.18, 0.3), chroma, hue);
  const via = oklch(inRange(r, 0.1, 0.2), chroma * 0.85, hue + inRange(r, -8, 8));
  const to = oklch(inRange(r, 0.06, 0.14), chroma * 0.6, hue2);
  return { from, via, to };
}

export function gradientStyle(g: CardGradient, angle = 135): string {
  const stops = g.via ? `${g.from}, ${g.via}, ${g.to}` : `${g.from}, ${g.to}`;
  return `linear-gradient(${angle}deg, ${stops})`;
}

export function radialGradientStyle(g: CardGradient): string {
  const stops = g.via ? `${g.from}, ${g.via}, ${g.to}` : `${g.from}, ${g.to}`;
  return `radial-gradient(circle at 20% 20%, ${stops})`;
}
