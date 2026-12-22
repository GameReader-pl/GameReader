import "@testing-library/jest-dom/vitest";
import { afterEach, vi } from "vitest";
import { cleanup } from "@testing-library/svelte";

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  // Pure-logic files opt into the `node` environment with a
  // `@vitest-environment node` docblock; only DOM files have localStorage.
  if (typeof window !== "undefined") window.localStorage.clear();
});
