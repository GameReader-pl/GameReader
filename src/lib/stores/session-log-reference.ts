import type { CaptureTarget, SessionId, SubtitleSource } from "#lib/bindings.ts";

const STORAGE_KEY = "gamereader:last-session-log";

export type SessionLogReference = {
  id: SessionId;
  path: string;
  packName: string | null;
  source: SubtitleSource | null;
  targetLabel: string | null;
};

export function readSessionLogReference(): SessionLogReference | null {
  try {
    const raw = localStorage.getItem(STORAGE_KEY);
    if (!raw) return null;
    const ref: Partial<SessionLogReference> | null = JSON.parse(raw);
    if (!ref || typeof ref.id !== "string" || typeof ref.path !== "string") return null;
    return {
      id: ref.id,
      path: ref.path,
      packName: typeof ref.packName === "string" ? ref.packName : null,
      source: ref.source === "Ocr" || ref.source === "Hook" ? ref.source : null,
      targetLabel: typeof ref.targetLabel === "string" ? ref.targetLabel : null,
    };
  } catch {
    return null;
  }
}

export function rememberSessionLog(ref: SessionLogReference): void {
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(ref));
  } catch {
    // The log remains available in the current window if storage is unavailable.
  }
}

export function captureTargetLabel(target: CaptureTarget): string {
  switch (target.kind) {
    case "primary":
      return "Monitor główny";
    case "monitor":
      return "Monitor";
    case "window":
      return target.title.trim() || "Okno gry";
    case "device":
      return target.name.trim() || "Karta przechwytująca";
    case "portal":
      return target.name.trim() || "Źródło ekranu";
  }
}
