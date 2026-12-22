import type { AppUpdatePhase, AppUpdateStatus } from "$lib/bindings";

/** Status of an installer build at `phase`; `rest` overrides the other fields. */
export const appUpdateStatus = (
  phase: AppUpdatePhase,
  rest: Partial<Omit<AppUpdateStatus, "phase">> = {},
): AppUpdateStatus => ({
  channel: { kind: "installer" },
  current_version: "2.1.0",
  phase,
  last_error: null,
  ...rest,
});
