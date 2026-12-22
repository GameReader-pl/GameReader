import type { LogLine } from "#lib/bindings.ts";
import { stableKeys } from "./log-format";

/** `tracing` target of transcript events — `gr_logging::TRANSCRIPT_TARGET`. */
export const TRANSCRIPT_TARGET = "gr_transcript";

const DETECTED = "subtitle detected";
const PLAYED = "clip played";

/**
 * One subtitle as the user experiences it: what the game showed and, when a
 * clip started for it, what the voice pack played.
 */
export type TranscriptEntry = {
  /** Stable for the life of the entry, so list keys survive re-reads. */
  key: string;
  ts: string;
  /** Text read from the game (OCR or hook). Empty for a clip with no reading. */
  detected: string;
  confidence: number | null;
  roi: string | null;
  /** Pack text of the clip that played for this reading, if any. */
  played: string | null;
  playback: { e2eMs: number | null; speed: number | null } | null;
};

export function isTranscriptLine(line: LogLine): boolean {
  return line.target === TRANSCRIPT_TARGET;
}

/**
 * Folds the session log into transcript entries, oldest first.
 *
 * - A clip belongs to the newest reading that has no clip yet; the session
 *   pump plays right after the reading that resolved to it.
 * - A reading that only extends the previous one (a typewriter caption still
 *   being revealed) replaces it rather than adding a row per letter.
 */
export function buildTranscript(
  lines: readonly LogLine[],
  keys = stableKeys(lines),
): TranscriptEntry[] {
  const entries: TranscriptEntry[] = [];
  let legacyE2eMs: number | null = null;
  lines.forEach((line, index) => {
    // Older developer logs recorded latency only in the pump event immediately
    // before the corresponding clip. A detection or clip expires that value.
    if (line.target === "gr_session::game_session" && line.message === "session pump perf") {
      legacyE2eMs = parseMeasurement(line.fields.e2e_ms) || null;
      return;
    }
    if (!isTranscriptLine(line)) return;
    const text = line.fields.text ?? "";
    const last = entries.at(-1);
    if (line.message === DETECTED) {
      legacyE2eMs = null;
      if (last && last.played === null && last.detected && isGrowth(last.detected, text)) {
        last.detected = text;
        last.ts = line.ts;
        last.confidence = parseConfidence(line.fields.confidence);
        return;
      }
      entries.push({
        key: keys[index],
        ts: line.ts,
        detected: text,
        confidence: parseConfidence(line.fields.confidence),
        roi: line.fields.roi || null,
        played: null,
        playback: null,
      });
    } else if (line.message === PLAYED) {
      const playback = {
        e2eMs: parseMeasurement(line.fields.e2e_ms) ?? legacyE2eMs,
        speed: parseMeasurement(line.fields.speed) || null,
      };
      legacyE2eMs = null;
      if (last && last.played === null && last.detected) {
        last.played = text;
        last.playback = playback;
        return;
      }
      entries.push({
        key: keys[index],
        ts: line.ts,
        detected: "",
        confidence: null,
        roi: null,
        played: text,
        playback,
      });
    }
  });
  return entries;
}

function parseMeasurement(raw: string | undefined): number | null {
  if (!raw?.trim()) return null;
  const value = Number(raw);
  return Number.isFinite(value) && value >= 0 ? value : null;
}

function isGrowth(previous: string, next: string): boolean {
  return next.startsWith(previous);
}

function parseConfidence(raw: string | undefined): number | null {
  if (raw === undefined) return null;
  const value = Number(raw);
  return Number.isFinite(value) ? value : null;
}

/** Whether the pack text differs from the reading beyond case and punctuation. */
export function readingDiffers(entry: TranscriptEntry): boolean {
  if (!entry.played || !entry.detected) return false;
  return normalize(entry.played) !== normalize(entry.detected);
}

function normalize(text: string): string {
  return text
    .toLocaleLowerCase()
    .replace(/[^\p{L}\p{N}]+/gu, " ")
    .trim();
}

export function matchesQuery(haystack: readonly (string | null)[], query: string): boolean {
  const needle = query.trim().toLocaleLowerCase();
  if (!needle) return true;
  return haystack.some((value) => value?.toLocaleLowerCase().includes(needle));
}
