import { commands, type CaptureTarget } from "#lib/bindings.ts";
import { log } from "#lib/logger.ts";

/** An authorized desktop-portal source handle returned by the system picker. */
export type PortalTarget = Extract<CaptureTarget, { kind: "portal" }>;

export function isPortalTarget(target: CaptureTarget | null): target is PortalTarget {
  return target?.kind === "portal";
}

function logSkippedRelease(id: string, reason: string, cause: unknown): void {
  try {
    log.debug("session-wizard.portal", "portal capture release skipped", {
      id,
      reason,
      error: String(cause),
    });
  } catch {
    // Logging must never turn teardown into an unhandled rejection.
  }
}

/**
 * Releases an idle portal source selected through the system ScreenCast picker.
 *
 * The backend close is ID-specific: it releases only the live handle with this
 * exact ID and rejects a handle that a newer selection has replaced, so a
 * cleanup arriving late can never tear down the current source. Teardown has no
 * user to recover, so a failed close is recorded at debug level and never
 * becomes an unhandled rejection.
 */
export async function releasePortalTarget(id: string, reason: string): Promise<void> {
  try {
    await commands.closePortalCaptureTarget(id);
  } catch (cause) {
    logSkippedRelease(id, reason, cause);
  }
}
