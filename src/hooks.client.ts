import type { HandleClientError } from "@sveltejs/kit";
import { installGlobalErrorLogging, log } from "$lib/logger";

// Forward uncaught errors and unhandled rejections to the backend log pipeline.
installGlobalErrorLogging();

// SvelteKit invokes this for unexpected errors during navigation/rendering.
export const handleError: HandleClientError = ({ error, event, status, message }) => {
  log.error("sveltekit", message, {
    status,
    route: event.route?.id ?? event.url.pathname,
    stack: error instanceof Error ? error.stack : String(error),
  });
  return { message };
};
