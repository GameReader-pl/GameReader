import type { PlatformCapabilities } from "#lib/bindings.ts";
import { platformStore } from "#lib/stores/platform.svelte.ts";

export const windowsCapabilities = (): PlatformCapabilities => ({
  hooks_supported: true,
  portal_capture_supported: false,
  capture_devices_supported: true,
  audio_ducking_supported: true,
  external_overlay_supported: true,
  external_overlay_reason: null,
});

export const linuxCapabilities = (): PlatformCapabilities => ({
  hooks_supported: false,
  portal_capture_supported: true,
  capture_devices_supported: false,
  audio_ducking_supported: false,
  external_overlay_supported: false,
  external_overlay_reason:
    "this Wayland session has no reachable XWayland display; the external overlay uses an X11 override-redirect window, and the Flatpak sandbox must grant the X11 socket (`--socket=x11`) for it to be available",
});

export const linuxOverlayCapabilities = (): PlatformCapabilities => ({
  ...linuxCapabilities(),
  external_overlay_supported: true,
  external_overlay_reason: null,
});

/** Seeds the cached report so component `load()` calls stay off the native boundary. */
export function usePlatform(capabilities: PlatformCapabilities = windowsCapabilities()): void {
  platformStore.state = capabilities;
  platformStore.loading = false;
  platformStore.error = null;
}

/** Clears the cache for a test that exercises the loading/error path itself. */
export function clearPlatform(): void {
  platformStore.state = null;
  platformStore.loading = false;
  platformStore.error = null;
}
