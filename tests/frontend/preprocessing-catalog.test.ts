// @vitest-environment node
import { expect, test } from "vitest";
import {
  allEntries,
  catalogEntry,
  defaultStep,
  entriesByCategory,
  CATEGORIES,
} from "#lib/components/preset-editor/preprocessing-catalog.ts";
import { matchingTemplate, TEMPLATES } from "#lib/components/preset-editor/pipeline-templates.ts";

test.each(allEntries().map((entry) => [entry.kind, entry] as const))(
  "%s exposes editable defaults and round-trips parameter values",
  (kind, entry) => {
    expect(catalogEntry(kind)).toBe(entry);
    const original = defaultStep(kind);
    expect(original.kind).toBe(kind);
    expect(defaultStep(kind)).not.toBe(original);
    for (const field of entry.fields(original)) {
      const value =
        field.type === "toggle"
          ? !entry.get(original, field.key)
          : field.type === "select"
            ? field.options[0].value
            : field.min;
      const changed = entry.set(original, field.key, value);
      expect(changed.kind).toBe(kind);
      expect(entry.get(changed, field.key)).toBe(value);
      expect(original).toEqual(defaultStep(kind));
    }
  },
);

test("all category entries are discoverable and templates yield independent steps", () => {
  const categorized = CATEGORIES.flatMap((category) => entriesByCategory(category.id));
  expect(categorized.map((e) => e.kind).sort()).toEqual(
    allEntries()
      .map((e) => e.kind)
      .sort(),
  );
  for (const template of TEMPLATES) {
    const first = template.steps();
    expect(first).toEqual(template.steps());
    expect(first).not.toBe(template.steps());
    if (first.length > 0) expect(first[0]).not.toBe(template.steps()[0]);
    expect(matchingTemplate(first)).toBe(template);
    // A saved preset may order a step's fields its own way.
    const reordered = first.map((step) => Object.fromEntries(Object.entries(step).reverse()));
    expect(matchingTemplate(reordered as typeof first)).toBe(template);
  }
  expect(matchingTemplate([defaultStep("invert")])).toBeNull();
});

test.each(["threshold", "resize"] as const)(
  "%s variant switches expose the correct editable fields",
  (kind) => {
    const entry = catalogEntry(kind);
    const original = defaultStep(kind);
    const variant = entry
      .fields(original)
      .find((field) => field.type === "select" && (field.key === "method" || field.key === "mode"));
    expect(variant?.type).toBe("select");
    if (variant?.type !== "select") throw new Error("Missing variant selector");
    for (const option of variant.options) {
      const step = entry.set(original, variant.key, option.value);
      expect(entry.get(step, variant.key)).toBe(option.value);
      for (const field of entry.fields(step)) {
        if (field.type !== "slider" && field.type !== "int") continue;
        const changed = entry.set(step, field.key, field.max);
        expect(entry.get(changed, field.key)).toBe(field.max);
      }
    }
  },
);
