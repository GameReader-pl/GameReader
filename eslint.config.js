import js from "@eslint/js";
import ts from "typescript-eslint";
import svelte from "eslint-plugin-svelte";
import globals from "globals";
import prettier from "eslint-config-prettier";

export default [
  {
    ignores: [
      ".svelte-kit/",
      "build/",
      "coverage/",
      "node_modules/",
      "package/",
      "static/",
      "target/",
      "crates/**/target/",
      "crates/gr-tauri/gen/",
      "src/lib/bindings.ts",
      "modules/",
      "tweaks/",
      ".sonar/",
    ],
  },
  js.configs.recommended,
  ...ts.configs.recommended,
  ...svelte.configs.recommended,
  {
    languageOptions: {
      globals: { ...globals.browser, ...globals.node },
    },
  },
  {
    files: ["**/*.svelte"],
    languageOptions: {
      parserOptions: {
        parser: ts.parser,
        svelteFeatures: { runes: true },
      },
    },
  },
  {
    files: ["**/*.svelte.ts", "**/*.svelte.js"],
    languageOptions: {
      parser: ts.parser,
    },
  },
  {
    rules: {
      "@typescript-eslint/no-explicit-any": "off",
      "svelte/no-navigation-without-resolve": "off",
    },
  },
  prettier,
];
