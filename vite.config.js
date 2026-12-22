import { defineConfig } from "vite";
import adapter from "@sveltejs/adapter-static";
import { sveltekit } from "@sveltejs/kit/vite";
import { vitePreprocess } from "@sveltejs/vite-plugin-svelte";
import tailwindcss from "@tailwindcss/vite";

// @ts-expect-error process is a nodejs global
const host = process.env.TAURI_DEV_HOST;

// Tauri has no Node.js server for SSR, so adapter-static with an index.html
// fallback builds the app as an SPA.
// See: https://svelte.dev/docs/kit/single-page-apps
// See: https://v2.tauri.app/start/frontend/sveltekit/
/** @type {import("@sveltejs/kit/vite").Config} */
export const kitConfig = {
  preprocess: vitePreprocess(),
  adapter: adapter({ fallback: "index.html" }),
  alias: {
    // SvelteKit 3 no longer declares $lib itself.
    $lib: "src/lib",
    $hooks: "src/hooks",
  },
  // The bundle ships inside the app and changes only with an app update.
  version: { pollInterval: 0 },
};

// https://vite.dev/config/
export default defineConfig(async () => ({
  plugins: [tailwindcss(), sveltekit(kitConfig)],

  // Vite options tailored for Tauri development and only applied in `tauri dev` or `tauri build`
  //
  // 1. prevent Vite from obscuring rust errors
  clearScreen: false,
  // 2. tauri expects a fixed port, fail if that port is not available
  server: {
    port: 1420,
    strictPort: true,
    host: host || false,
    hmr: host
      ? {
          protocol: "ws",
          host,
          port: 1421,
        }
      : undefined,
    watch: {
      // Vitest recreates coverage/ after each run alongside the dev server.
      ignored: [
        "**/crates/gr-tauri/target/**",
        "**/target/**",
        "**/node_modules/**",
        "**/coverage",
        "**/coverage/**",
      ],
    },
  },
}));
