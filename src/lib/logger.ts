import { commands, type LogLevel } from "#lib/bindings.ts";

/**
 * Forwards frontend log events to the Rust backend so they land in the same
 * structured-logging pipeline (filtering, JSON files, retention) as backend
 * logs. Fire-and-forget: logging must never throw into application code.
 */
function emit(
  level: LogLevel,
  target: string,
  message: string,
  fields?: Record<string, unknown>,
): void {
  const payload = fields ? safeStringify(fields) : null;
  void commands.logEvent(level, target, message, payload).catch(() => {
    // Backend unreachable (e.g. during teardown) — drop silently.
  });
}

function safeStringify(value: unknown): string {
  try {
    return JSON.stringify(value);
  } catch {
    return String(value);
  }
}

export const log = {
  trace: (target: string, message: string, fields?: Record<string, unknown>) =>
    emit("trace", target, message, fields),
  debug: (target: string, message: string, fields?: Record<string, unknown>) =>
    emit("debug", target, message, fields),
  info: (target: string, message: string, fields?: Record<string, unknown>) =>
    emit("info", target, message, fields),
  warn: (target: string, message: string, fields?: Record<string, unknown>) =>
    emit("warn", target, message, fields),
  error: (target: string, message: string, fields?: Record<string, unknown>) =>
    emit("error", target, message, fields),
};

/**
 * Installs global handlers that forward uncaught errors and unhandled promise
 * rejections to the backend. Call once during client startup.
 */
export function installGlobalErrorLogging(): void {
  if (typeof window === "undefined") return;

  window.addEventListener("error", (event) => {
    log.error("window.onerror", event.message, {
      filename: event.filename,
      lineno: event.lineno,
      colno: event.colno,
      stack: event.error instanceof Error ? event.error.stack : undefined,
    });
  });

  window.addEventListener("unhandledrejection", (event) => {
    const reason = event.reason;
    log.error("window.unhandledrejection", String(reason), {
      stack: reason instanceof Error ? reason.stack : undefined,
    });
  });
}
