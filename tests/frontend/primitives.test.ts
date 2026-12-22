import { expect, test, vi } from "vitest";
import { fireEvent, render } from "@testing-library/svelte";
import Switch from "#lib/components/ui/switch/switch.svelte";
import Input from "#lib/components/ui/input/input.svelte";
import Button from "#lib/components/ui/button/button.svelte";
import Progress from "#lib/components/ui/progress/progress.svelte";
import ConfirmRemove from "#lib/components/library/confirm-remove-dialog.svelte";
import EmptyState from "#lib/components/shell/empty-state.svelte";
import PageHero from "#lib/components/shell/page-hero.svelte";
import SectionHeader from "#lib/components/shell/section-header.svelte";
import SectionNav from "#lib/components/shell/section-top-nav.svelte";
import { ROUTES } from "#lib/routes.ts";

test.each(["default", "sm"] as const)(
  "%s switch toggles by mouse and keyboard, obeying disabled",
  async (size) => {
    const changed = vi.fn();
    const view = render(Switch, { size, onCheckedChange: changed, "aria-label": "Enabled" });
    const control = view.getByRole("switch", { name: "Enabled" });
    expect(control).toHaveAttribute("aria-checked", "false");
    await fireEvent.click(control);
    expect(control).toHaveAttribute("aria-checked", "true");
    await fireEvent.keyDown(control, { key: " " });
    await fireEvent.keyDown(control, { key: "Enter" });
    await fireEvent.keyDown(control, { key: "Escape" });
    expect(changed.mock.calls).toEqual([[true], [false], [true]]);
    await view.rerender({ disabled: true });
    await fireEvent.keyDown(control, { key: "Enter" });
    expect(changed).toHaveBeenCalledTimes(3);
  },
);

test.each(["sm", "md", "lg"] as const)(
  "%s input forwards input events and validation state",
  async (size) => {
    const input = vi.fn();
    const view = render(Input, { size, value: "Old", oninput: input, "aria-label": "Name" });
    const control = view.getByRole("textbox", { name: "Name" });
    expect(control).toHaveValue("Old");
    await fireEvent.input(control, { target: { value: "New" } });
    expect(input).toHaveBeenCalledOnce();
    expect(control).toHaveValue("New");
    await view.rerender({ invalid: true });
    expect(control).toHaveAttribute("aria-invalid", "true");
  },
);

test("button links preserve navigation and disabled controls expose their state", async () => {
  const view = render(Button, { href: ROUTES.session, "aria-label": "Session" });
  expect(view.getByRole("link", { name: "Session" })).toHaveAttribute("href", ROUTES.session);
  await view.rerender({ href: undefined, disabled: true, "aria-label": "Save" });
  expect(view.getByRole("button", { name: "Save" })).toBeDisabled();
});

test("progress exposes its accessible value and bounds", () => {
  const view = render(Progress, { value: 40, max: 100 });
  expect(view.getByRole("progressbar")).toHaveAttribute("aria-valuenow", "40");
});

test("confirmation dialog describes the target, confirms once and closes on Escape", async () => {
  const onConfirm = vi.fn();
  const onClose = vi.fn();
  const view = render(ConfirmRemove, { open: true, name: "Test pack", onConfirm, onClose });
  expect(view.getByRole("dialog", { name: "Usunąć voicepack?" })).toHaveAccessibleDescription(
    expect.stringContaining("Test pack"),
  );
  expect(document.body.style.overflow).toBe("hidden");
  await fireEvent.click(view.getByRole("button", { name: "Usuń" }));
  expect(onConfirm).toHaveBeenCalledOnce();
  await view.rerender({ busy: true });
  expect(view.getByRole("button", { name: "Usuwanie…" })).toBeDisabled();
  await fireEvent.keyDown(document, { key: "Escape" });
  expect(onClose).toHaveBeenCalledOnce();
  expect(view.queryByRole("dialog")).not.toBeInTheDocument();
  expect(document.body.style.overflow).toBe("");
});

test("empty state renders an actionable recovery option", async () => {
  const onCta = vi.fn();
  const view = render(EmptyState, {
    title: "No packs",
    description: "Import a pack",
    ctaLabel: "Import",
    onCta,
  });
  expect(view.getByRole("heading", { name: "No packs" })).toBeInTheDocument();
  await fireEvent.click(view.getByRole("button", { name: "Import" }));
  expect(onCta).toHaveBeenCalledOnce();
});

test.each(["sm", "md", "lg", "xl"] as const)(
  "%s hero presents the pack title and metadata",
  (height) => {
    const view = render(PageHero, {
      title: "Pack",
      height,
      compact: height === "sm",
      eyebrow: "Featured",
      subtitle: "Description",
      metadata: [{ label: "Language", value: "Polish" }],
    });
    expect(view.getByRole("heading", { name: "Pack" })).toBeInTheDocument();
    expect(view.getByText("Polish")).toBeInTheDocument();
    expect(view.getByText("Description")).toBeInTheDocument();
  },
);

test("section header and navigation convey count and active route", () => {
  const header = render(SectionHeader, { title: "Installed", count: 2, description: "Your packs" });
  expect(header.getByRole("heading")).toHaveTextContent("Installed 2");
  const nav = render(SectionNav, {
    title: "Settings",
    currentPath: ROUTES.session,
    items: [
      { label: "Session", href: ROUTES.session },
      { label: "Library", href: ROUTES.library },
    ],
  });
  expect(nav.getByRole("link", { name: "Session" })).toHaveAttribute("aria-current", "page");
  expect(nav.getByRole("link", { name: "Library" })).not.toHaveAttribute("aria-current");
});
