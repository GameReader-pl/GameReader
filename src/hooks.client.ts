import type { HandleClientError } from "@sveltejs/kit/hooks";
import { installGlobalErrorLogging, log } from "#lib/logger.ts";

// Forward uncaught errors and unhandled rejections to the backend log pipeline.
installGlobalErrorLogging();

// SvelteKit invokes this for every error during navigation/rendering. Only errors
// it did not create itself (`unknown`) lack a status and a user-safe message.
export const handleError: HandleClientError = ({ error, event, kind }) => {
  const { status, message } =
    kind === "unknown" ? { status: 500, message: "Internal Error" } : error;
  log.error("sveltekit", message, {
    status,
    route: event.route?.id ?? event.url.pathname,
    stack: error instanceof Error ? error.stack : String(error),
  });
  return { message };
};
