export function round2(n: number): number {
  return Math.round(n * 100) / 100;
}

export function fmtMs(n: number | null | undefined): string {
  return `${round2(n ?? 0).toFixed(2)} ms`;
}

/** Polish has three plural forms: 1, 2–4 (except 12–14), and everything else. */
export function plural(n: number, one: string, few: string, many: string): string {
  if (n === 1) return one;
  const mod10 = n % 10;
  const mod100 = n % 100;
  if (mod10 >= 2 && mod10 <= 4 && (mod100 < 12 || mod100 > 14)) return few;
  return many;
}

/** `3 wpisy`, `5 wpisów` — a count with its correctly inflected Polish noun. */
export function countLabel(n: number, one: string, few: string, many: string): string {
  return `${n} ${plural(n, one, few, many)}`;
}
