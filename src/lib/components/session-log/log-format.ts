/** `12:03:45.120`, or the raw value when it is not a timestamp. */
export function timeOnly(ts: string): string {
  if (!ts) return "";
  const parsed = new Date(ts);
  if (Number.isNaN(parsed.getTime())) return ts;
  return parsed.toLocaleTimeString([], {
    hour: "2-digit",
    minute: "2-digit",
    second: "2-digit",
    fractionalSecondDigits: 3,
  });
}

export type LevelTone = {
  label: string;
  dot: string;
  text: string;
};

const TONES: Record<string, LevelTone> = {
  ERROR: { label: "Błąd", dot: "bg-destructive", text: "text-destructive" },
  WARN: { label: "Uwaga", dot: "bg-warning", text: "text-warning" },
  INFO: { label: "Info", dot: "bg-info", text: "text-info" },
  DEBUG: { label: "Debug", dot: "bg-foreground-muted/60", text: "text-foreground-muted" },
  TRACE: { label: "Trace", dot: "bg-foreground-muted/30", text: "text-foreground-muted" },
};

export function levelTone(level: string): LevelTone {
  return (
    TONES[level] ?? { label: level, dot: "bg-foreground-muted/60", text: "text-foreground-muted" }
  );
}

export function isProblem(level: string): boolean {
  return level === "ERROR" || level === "WARN";
}

export function isVerbose(level: string): boolean {
  return level === "DEBUG" || level === "TRACE";
}

/** `gr_session::game_session` → `game_session`. */
export function shortTarget(target: string): string {
  return target.split("::").at(-1) ?? target;
}

/**
 * A key per line derived from its content rather than its position, so UI
 * state (an expanded row) stays on the same line when the tail window slides.
 * Identical lines get a counter suffix to keep keys unique.
 */
export function stableKeys(lines: readonly { ts: string; message: string }[]): string[] {
  const seen = new Map<string, number>();
  return lines.map(({ ts, message }) => {
    const base = `${ts}|${message}`;
    const count = seen.get(base) ?? 0;
    seen.set(base, count + 1);
    return count === 0 ? base : `${base}#${count}`;
  });
}

/** Recorded fields minus `message`, which is already the row's headline. */
export function fieldEntries(fields: Record<string, string>): [string, string][] {
  return Object.entries(fields).filter(([key]) => key !== "message");
}
