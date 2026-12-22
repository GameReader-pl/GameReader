// @vitest-environment node
import { expect, test, vi } from "vitest";
import { debounce } from "#lib/utils/debounce.ts";
import { fmtMs, round2 } from "#lib/utils/format.ts";
import { columnsForWidth, gridColumnsClass } from "#lib/utils/card-grid.ts";
import {
  cardGradientFor,
  heroGradientFor,
  gradientStyle,
  radialGradientStyle,
} from "#lib/utils/card-gradient.ts";
import { windowLabel } from "#lib/utils/window-label.ts";
import { cn } from "#lib/utils.ts";
import {
  buildEntry,
  emptyDistributionForm,
  previewEntryJson,
  validateDistribution,
} from "#lib/utils/index-entry.ts";
import type { ManifestSummary } from "#lib/bindings.ts";

test("debounce replaces pending arguments, flushes once, and cancels", () => {
  vi.useFakeTimers();
  const save = vi.fn();
  const pending = debounce(save, 500);
  pending.flush();
  pending.cancel();
  pending.call(1);
  pending.call(2);
  vi.advanceTimersByTime(499);
  expect(save).not.toHaveBeenCalled();
  vi.advanceTimersByTime(1);
  expect(save.mock.calls).toEqual([[2]]);
  pending.call(3);
  pending.flush();
  pending.flush();
  pending.call(4);
  pending.cancel();
  vi.runAllTimers();
  expect(save.mock.calls).toEqual([[2], [3]]);
});

test.each([
  [0, 1],
  [479, 1],
  [480, 2],
  [719, 2],
  [720, 3],
  [960, 4],
  [2000, 4],
])("grid at %s px fits %s columns", (width, columns) => {
  expect(columnsForWidth(width)).toBe(columns);
  expect(columnsForWidth(width * 1.5, 150)).toBe(columns);
  expect(gridColumnsClass(columns)).toBe(`grid-cols-${columns}`);
});

test("formatters handle missing timings, fallback window titles and conflicting classes", () => {
  expect(round2(1.235)).toBe(1.24);
  expect(fmtMs(1.234)).toBe("1.23 ms");
  expect(fmtMs(null)).toBe("0.00 ms");
  expect(fmtMs(undefined)).toBe("0.00 ms");
  expect(windowLabel({ title: "Game", app_name: "game.exe", hwnd: 42 })).toBe("Game");
  expect(windowLabel({ title: "", app_name: "game.exe", hwnd: 42 })).toBe("game.exe");
  expect(windowLabel({ title: "", app_name: "", hwnd: 42 })).toBe("Okno 42");
  expect(cn("p-2", false, { "p-4": true })).toBe("p-4");
  expect(cn("text-ui-label", "text-foreground")).toBe("text-ui-label text-foreground");
  expect(cn("text-ui-label text-foreground", "text-ui-meta")).toBe("text-foreground text-ui-meta");
});

test("gradient seeds are stable and missing seeds share a fallback", () => {
  for (const gradient of [cardGradientFor, heroGradientFor]) {
    expect(gradient("game")).toEqual(gradient("game"));
    expect(gradient("game")).not.toEqual(gradient("other"));
    expect(gradient(null)).toEqual(gradient(undefined));
    expect(gradient("")).toEqual(gradient("default"));
    expect(gradient("game").from).toMatch(/^oklch\(/);
  }
  expect(gradientStyle({ from: "red", to: "blue" })).toBe("linear-gradient(135deg, red, blue)");
  expect(gradientStyle({ from: "red", via: "green", to: "blue" }, 90)).toBe(
    "linear-gradient(90deg, red, green, blue)",
  );
  expect(radialGradientStyle({ from: "red", to: "blue" })).toBe(
    "radial-gradient(circle at 20% 20%, red, blue)",
  );
  expect(radialGradientStyle({ from: "red", via: "green", to: "blue" })).toContain(
    "red, green, blue",
  );
});

const validForm = {
  download_url: " https://example.com/pack.zip ",
  cover_url: " https://example.com/cover.png ",
  min_app_version: "",
  published_at: "",
};
const manifest: ManifestSummary = {
  id: "pack",
  name: " Pack ",
  version: " 1.0.0 ",
  tts_engine: " engine ",
  author: " Author ",
  locale: " pl ",
  description: " Description ",
  tts_voice: null,
  requirements: [],
};
const capabilities = { has_preset: true, has_plugin: false };

test("distribution validation reports every invalid field", () => {
  expect(validateDistribution(emptyDistributionForm(), false).map((e) => e.field)).toEqual([
    "download_url",
    "cover_url",
    "artifact",
  ]);
  expect(
    validateDistribution(
      {
        ...validForm,
        download_url: "http://example.com",
        cover_url: "file.png",
        min_app_version: "next",
      },
      true,
    ).map((e) => e.field),
  ).toEqual(["download_url", "cover_url", "min_app_version"]);
  expect(validateDistribution({ ...validForm, min_app_version: "1.2.3-beta.1" }, true)).toEqual([]);
});

test("distribution emits a UTC publication timestamp and preserves an explicit date", () => {
  vi.useFakeTimers();
  vi.setSystemTime(new Date("2026-09-21T23:38:58.123Z"));
  try {
    for (const published_at of ["", "   ", " 2026-09-20T12:00:00Z "]) {
      const result = buildEntry(
        manifest,
        capabilities,
        { ...validForm, published_at },
        1024,
        "hash",
      );
      if (!result.ok) throw new Error("Expected a valid distribution entry");
      const json = JSON.parse(previewEntryJson(result.entry, "2026-09-21T23:38:58Z"));
      expect(json.voice_packs[0].published_at).toBe(published_at.trim() || "2026-09-21T23:38:58Z");
    }
  } finally {
    vi.useRealTimers();
  }
});

test("distribution builds stable manifest identities and strips absent optional JSON fields", () => {
  const result = buildEntry(manifest, capabilities, validForm, 1024, "hash");
  expect(result.ok).toBe(true);
  if (!result.ok) throw new Error("Expected a valid distribution entry");
  expect(result.entry).toMatchObject({
    id: "pack",
    name: "Pack",
    author: "Author",
    version: "1.0.0",
    locale: "pl",
    description: "Description",
    file_size_bytes: 1024,
    checksum: "hash",
    has_preset: true,
  });
  const json = JSON.parse(previewEntryJson(result.entry, "2026-09-14"));
  expect(json.schema_version).toBe("1.0.0");
  expect(json.generated_at).toBe("2026-09-14");
  expect(json.voice_packs[0]).not.toHaveProperty("tts_voice");
  expect(json.voice_packs[0]).not.toHaveProperty("requirements");
  const withRequirements = buildEntry(
    {
      ...manifest,
      author: "",
      description: null,
      locale: null,
      tts_voice: " Voice ",
      requirements: [
        { name: "Mod", description: "Install" },
        { name: "", description: "invalid" },
      ],
    },
    capabilities,
    { ...validForm, published_at: " today ", min_app_version: "1.0.0" },
    42,
    "sum",
  );
  expect(withRequirements.ok).toBe(true);
  if (withRequirements.ok) {
    expect(withRequirements.entry.requirements).toEqual([{ name: "Mod", description: "Install" }]);
    expect(
      JSON.parse(previewEntryJson(withRequirements.entry, "today")).voice_packs[0].requirements,
    ).toHaveLength(1);
  }
  expect(buildEntry(manifest, capabilities, emptyDistributionForm(), 0, "").ok).toBe(false);
  expect(buildEntry({ ...manifest, id: "" }, capabilities, validForm, 0, "").ok).toBe(false);
});
