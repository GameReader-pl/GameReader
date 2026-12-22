import { defineConfig } from "vitest/config";
import { sveltekit } from "@sveltejs/kit/vite";
import { svelteTesting } from "@testing-library/svelte/vite";
import { kitConfig } from "./vite.config.js";

export default defineConfig({
  plugins: [sveltekit(kitConfig), svelteTesting()],
  test: {
    fsModuleCache: true,
    environment: "jsdom",
    include: ["tests/frontend/**/*.test.{ts,js}"],
    setupFiles: ["./tests/frontend/setup.ts"],
    clearMocks: true,
    restoreMocks: true,
    coverage: {
      provider: "v8",
      reportOnFailure: true,
      include: ["src/**/*.{ts,js,svelte}"],
      exclude: ["src/**/*.d.ts", "src/**/*.test.ts", "src/lib/bindings.ts"],
      reporter: ["text", "html", "json", "json-summary", "lcov"],
      thresholds: { statements: 80, branches: 80, functions: 80, lines: 80 },
    },
  },
});
