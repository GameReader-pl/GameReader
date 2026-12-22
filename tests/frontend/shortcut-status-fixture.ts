import type {
  ShortcutAction,
  ShortcutBackend,
  ShortcutBindingState,
  ShortcutBindingStatus,
  ShortcutRuntimeState,
  ShortcutStatus,
} from "#lib/bindings.ts";

export const defaultShortcutBindings: ReadonlyArray<{
  action: ShortcutAction;
  accelerator: string;
}> = [
  { action: "ShowSession", accelerator: "Home" },
  { action: "Skip", accelerator: "End" },
  { action: "VolumeUp", accelerator: "PageUp" },
  { action: "VolumeDown", accelerator: "PageDown" },
  { action: "ToggleOverlay", accelerator: "Alt+D" },
  { action: "SpeedUp", accelerator: "Ctrl+Equal" },
  { action: "SpeedDown", accelerator: "Ctrl+Minus" },
  { action: "ToggleRoiEditMode", accelerator: "Ctrl+Alt+R" },
];

export function shortcutBinding(
  action: ShortcutAction,
  accelerator: string,
  state: ShortcutBindingState = "registered",
  extra: Partial<Pick<ShortcutBindingStatus, "active_trigger" | "reason">> = {},
): ShortcutBindingStatus {
  return {
    action,
    accelerator,
    state,
    active_trigger: extra.active_trigger ?? null,
    reason: extra.reason ?? null,
  };
}

export function shortcutStatus(
  bindings: ShortcutBindingStatus[],
  options: {
    backend?: ShortcutBackend;
    state?: ShortcutRuntimeState;
    reason?: string | null;
  } = {},
): ShortcutStatus {
  return {
    backend: options.backend ?? "native",
    state: options.state ?? "active",
    reason: options.reason ?? null,
    bindings,
  };
}

export function allRegisteredShortcutStatus(
  options: {
    backend?: ShortcutBackend;
    activeTrigger?: (binding: { action: ShortcutAction; accelerator: string }) => string | null;
  } = {},
): ShortcutStatus {
  return shortcutStatus(
    defaultShortcutBindings.map(({ action, accelerator }) =>
      shortcutBinding(action, accelerator, "registered", {
        active_trigger: options.activeTrigger?.({ action, accelerator }) ?? null,
      }),
    ),
    { backend: options.backend ?? "native" },
  );
}
