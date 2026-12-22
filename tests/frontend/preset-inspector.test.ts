import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { fireEvent, render, within } from "@testing-library/svelte";
import { renderInspector } from "./inspector-column";
import TestPanel from "#lib/components/preset-editor/editor-test-panel.svelte";
import { PresetEditorState } from "#lib/components/preset-editor/preset-editor-state.svelte.ts";
import { commands, type RoiPreviewResult } from "#lib/bindings.ts";
import { tick } from "svelte";
import { ceilingShareFromPx, floorShareFromPx } from "#lib/components/preset-editor/pixel-share.ts";
import { ceilingPixels, floorPixels } from "#lib/components/preset-editor/signal-mask.ts";
import { mapSpecToFramePx } from "#lib/components/preset-editor/roi-geometry.ts";

/** Types a value and commits it the way a person does: Enter or leaving the field. */
async function typeIn(element: Element, init: { target: { value: string } }) {
  await fireEvent.input(element, init);
  await fireEvent.change(element);
}
let editor: PresetEditorState;
const openAdvanced = (view: Pick<ReturnType<typeof within>, "getByRole">) =>
  fireEvent.click(view.getByRole("button", { name: /^Dokładne ustawienia/ }));
const openOptions = (view: Pick<ReturnType<typeof within>, "getByRole">) =>
  openSection(view, /^Więcej opcji/);
const openExcluded = (view: Pick<ReturnType<typeof within>, "getByRole">) =>
  openSection(view, /^Kolory wykluczone/);
const pickRule = (view: Pick<ReturnType<typeof within>, "getByRole">, name: string) =>
  fireEvent.click(view.getByRole("button", { name }));
const openSection = (view: Pick<ReturnType<typeof within>, "getByRole">, name: RegExp) =>
  fireEvent.click(view.getByRole("button", { name }));
beforeEach(() => {
  localStorage.clear();
  vi.useFakeTimers();
  Element.prototype.scrollIntoView = vi.fn();
  vi.spyOn(commands, "devReleaseOcrResources").mockResolvedValue(null);
  editor = new PresetEditorState();
});
afterEach(() => editor.destroy());

test("ROI anchors display reference pixels and permit pinned and automatic alignment", async () => {
  editor.frames = [
    {
      id: "f",

      base64: "png",
      thumbBlobUrl: "blob:f",
      width: 1000,
      height: 500,
      originLabel: "Frame",
    },
  ];
  editor.activeFrameId = "f";
  const view = renderInspector({ editor, section: "area" });
  await openAdvanced(view);
  expect(view.getByText(/px na ekranie 1000 × 500/)).toBeInTheDocument();
  const group = view.getByRole("group", { name: "Miejsce przypięcia ramki" });
  await fireEvent.click(within(group).getAllByRole("button")[0]);
  expect(editor.activeRoi?.geometry).toMatchObject({ mode: "anchored", anchor: "top_left" });
  expect(within(group).getAllByRole("button")[0]).toHaveAttribute("aria-pressed", "true");
  await fireEvent.click(view.getByRole("button", { name: "Dobierz automatycznie" }));
  expect(view.getByRole("button", { name: "Dobierz automatycznie" })).toHaveAttribute(
    "aria-pressed",
    "true",
  );
  editor.activeRoi!.rect = { x: null, y: null, width: null, height: null };
  await tick();
  expect(view.getByText(/^0 × 0 px/)).toBeInTheDocument();
});

test("numeric position edits retain the preset reference on a different frame", async () => {
  const geometry = {
    mode: "anchored" as const,
    reference: { width: 1920, height: 1080 },
    anchor: "bottom_center" as const,
  };
  await editor.loadPreset(
    { rois: [{ name: "Dialog", rect: { x: 0.1, y: 0.7, width: 0.8, height: 0.2 }, geometry }] },
    "test",
  );
  editor.frames = [
    {
      id: "f",

      base64: "png",
      thumbBlobUrl: "blob:f",
      width: 1000,
      height: 600,
      originLabel: "Frame",
    },
  ];
  editor.activeFrameId = "f";
  const view = renderInspector({ editor, section: "area" });

  await openAdvanced(view);
  const left = view.getByLabelText("Od lewej (%)");
  await fireEvent.change(left, { target: { value: "15" } });
  expect(editor.activeRoiPreset?.rect.x).toBe(0.15);
  expect(editor.activeRoiPreset?.geometry).toEqual(geometry);

  await fireEvent.change(left, { target: { value: "50" } });
  expect(editor.activeRoiPreset?.rect.x).toBe(0.15);
  expect(view.getByRole("alert")).toHaveTextContent("ustaw ramkę w granicach obrazu");
});

test("signal diagnostics distinguish passing thresholds and keep sibling colors when editing", async () => {
  editor.toggleSignalDetection(0);
  editor.addSignal(0);
  editor.addSignal(0);
  editor.visualPreview = {
    after_png: "",
    recognized: [],
    rejected_text: null,
    rejected_reason: null,
    rejected_confidence: null,
    ocr_error: null,
    appearance_rejected: [],
    signal_blocked: false,
    signal_pixel_count: 55,
    signal_pixel_counts: [50, 5],
    signal_diagnostics: {
      union: 55,
      variants: [],
      excluded: 0,
      total: 1000,
      floor: 32,
      ceilings: [null, null],
      verdict: { kind: "below_floor" },
    },
  };
  editor.updateSignalConfig(0, (cfg) => ({ ...cfg, combinator: "all" }));
  const view = renderInspector({ editor, section: "color" });
  expect(view.getByTitle("50 px")).toBeInTheDocument();
  expect(view.getByTitle("5 px — za mało")).toBeInTheDocument();
  await typeIn(view.getByLabelText("Minimum każdego koloru"), {
    target: { value: "" },
  });
  expect(editor.activeRoi?.signal_detection?.min_ratio).toBe(0);
  const firstColor = view.getByRole("button", { name: /Zmień: Kolor 1/ });
  expect(firstColor).toHaveAccessibleName(/255\/255\/255/);
  await fireEvent.click(firstColor);
  expect(view.getByRole("dialog", { name: "Zmień: Kolor 1" })).toBeInTheDocument();
  await fireEvent.click(view.getByRole("radio", { name: "Niebieski (59/130/246)" }));
  expect(editor.activeRoi?.signal_detection?.signals?.[0].color).toEqual([59, 130, 246]);
  expect(editor.activeRoi?.signal_detection?.signals?.[1].color).toEqual([255, 255, 255]);
  expect(view.queryByRole("dialog")).toBeNull();
  await tick();
  expect(firstColor).toHaveFocus();
  await typeIn(view.getByLabelText("Tolerancja koloru 1"), { target: { value: "" } });
  expect(editor.activeRoi?.signal_detection?.signals?.[0].tolerance).toBe(0);
  const remove = view.getAllByRole("button", { name: /^Usuń: Kolor/ });
  await fireEvent.click(remove[0]);
  expect(editor.activeRoi?.signal_detection?.signals).toHaveLength(1);
  await fireEvent.click(view.getByRole("button", { name: /^Usuń: Kolor/ }));
  expect(editor.activeRoi?.signal_detection?.signals).toHaveLength(0);
});

test("signal colour chooser supports keyboard selection and Escape with focus restoration", async () => {
  editor.toggleSignalDetection(0);
  editor.addSignal(0);
  editor.addSignal(0);
  const view = renderInspector({ editor, section: "color" });
  await fireEvent.click(view.getByRole("button", { name: "Kolor 2: 255/255/255" }));
  const trigger = view.getByRole("button", { name: /Zmień: Kolor 2/ });
  trigger.focus();
  await fireEvent.click(trigger);
  await tick();
  expect(view.getAllByRole("radio")[0]).toHaveFocus();
  await fireEvent.keyDown(document.activeElement as HTMLElement, { key: "ArrowRight" });
  expect(view.getByRole("radio", { name: "Jasny szary (212/212/212)" })).toHaveFocus();
  await fireEvent.keyDown(document.activeElement as HTMLElement, { key: "Enter" });
  expect(editor.activeRoi?.signal_detection?.signals?.[1].color).toEqual([212, 212, 212]);
  expect(view.queryByRole("dialog")).toBeNull();
  await tick();
  expect(trigger).toHaveFocus();

  await fireEvent.click(trigger);
  await tick();
  await fireEvent.keyDown(document.activeElement as HTMLElement, { key: "Escape" });
  expect(view.queryByRole("dialog")).toBeNull();
  expect(editor.activeRoi?.signal_detection?.signals?.[1].color).toEqual([212, 212, 212]);
  await tick();
  expect(trigger).toHaveFocus();
});

test("custom RGB input applies a manual colour and rejects invalid input", async () => {
  editor.toggleSignalDetection(0);
  editor.addSignal(0);
  const view = renderInspector({ editor, section: "color" });
  const trigger = view.getByRole("button", { name: /Zmień: Kolor 1/ });
  await fireEvent.click(trigger);
  await tick();

  const custom = view.getByLabelText("Własny kolor (RGB)");
  await typeIn(custom, { target: { value: "nope" } });
  expect(view.getByRole("alert")).toHaveTextContent(/trzy liczby 0–255/);
  expect(editor.activeRoi?.signal_detection?.signals?.[0].color).toEqual([255, 255, 255]);
  await fireEvent.keyDown(custom, { key: "Enter" });
  expect(editor.activeRoi?.signal_detection?.signals?.[0].color).toEqual([255, 255, 255]);
  expect(view.getByRole("dialog", { name: "Zmień: Kolor 1" })).toBeInTheDocument();

  await typeIn(custom, { target: { value: "18/171/52" } });
  expect(view.queryByRole("alert")).toBeNull();
  await fireEvent.keyDown(custom, { key: "Enter" });
  expect(editor.activeRoi?.signal_detection?.signals?.[0].color).toEqual([18, 171, 52]);
  expect(view.queryByRole("dialog")).toBeNull();
  await tick();
  expect(trigger).toHaveFocus();
});

test("signal colour palette closes by trigger, outside click and wraps arrow focus", async () => {
  editor.toggleSignalDetection(0);
  editor.addSignal(0);
  const view = renderInspector({ editor, section: "color" });
  const trigger = view.getByRole("button", { name: /Zmień: Kolor 1/ });
  await fireEvent.click(trigger);
  await tick();
  const first = view.getAllByRole("radio")[0];
  first.focus();
  await fireEvent.keyDown(first, { key: "ArrowLeft" });
  expect(view.getByRole("radio", { name: "Różowy (217/70/239)" })).toHaveFocus();
  await fireEvent.keyDown(document.activeElement as HTMLElement, { key: "ArrowUp" });
  expect(view.getByRole("radio", { name: "Złoty (255/212/0)" })).toHaveFocus();
  await fireEvent.keyDown(document.activeElement as HTMLElement, { key: "Home" });
  expect(view.getAllByRole("radio")[0]).toHaveFocus();
  await fireEvent.keyDown(document.activeElement as HTMLElement, { key: "End" });
  expect(view.getByRole("radio", { name: "Różowy (217/70/239)" })).toHaveFocus();
  await fireEvent.keyDown(document.activeElement as HTMLElement, { key: "Tab" });
  expect(view.getByRole("radio", { name: "Różowy (217/70/239)" })).toHaveFocus();

  await fireEvent.mouseDown(document.body);
  await tick();
  expect(view.queryByRole("dialog")).toBeNull();

  await fireEvent.click(trigger);
  await tick();
  expect(view.getByRole("dialog", { name: "Zmień: Kolor 1" })).toBeInTheDocument();
  await fireEvent.click(trigger);
  await tick();
  expect(view.queryByRole("dialog")).toBeNull();
});

test("signal sampling needs a frame, then starts and restores focus on cancellation", async () => {
  editor.toggleSignalDetection(0);
  editor.addSignal(0);
  const view = renderInspector({ editor, section: "color" });
  const sample = view.getByRole("button", { name: "Pobierz ponownie ze zrzutu: Kolor 1" });
  expect(sample).toBeDisabled();
  expect(view.getAllByText(/Wczytaj zrzut z gry, aby pobrać/)[0]).toBeInTheDocument();

  editor.frames = [
    {
      id: "f",

      base64: "png",
      thumbBlobUrl: "blob:f",
      width: 1000,
      height: 500,
      originLabel: "Frame",
    },
  ];
  editor.activeFrameId = "f";
  await tick();
  expect(sample).toBeEnabled();
  await fireEvent.click(sample);
  expect(editor.signalSampling).toMatchObject({ roiIdx: 0, signalIdx: 0, signalNumber: 1 });
  expect(view.getByRole("button", { name: "Anuluj pobieranie" })).toHaveAttribute(
    "aria-pressed",
    "true",
  );

  // The canvas sampler held focus; unmounting it drops focus to the page.
  (document.activeElement as HTMLElement).blur();
  editor.cancelSignalSampling();
  await tick();
  await tick();
  expect(sample).toHaveFocus();
});

test.each([
  [0, 0, "Szerokość musi być większa niż 0"],
  [-0.1, 0.5, "Początek musi mieścić się w zakresie 0–100%."],
  [1.1, 0.5, "Początek musi mieścić się w zakresie 0–100%."],
  [0, 1.1, "Szerokość musi mieścić się w zakresie 0–100%."],
  [0.8, 0.5, "Pas wychodzi poza obszar napisów. Początek i szerokość mogą sumować się do 100%."],
])("center band rejects start %s and width %s", async (start, width, error) => {
  editor.toggleCenterLineFilter(0);
  editor.updateCenterLineBand(0, 0, { start_ratio: start, width_ratio: width });
  const view = renderInspector({ editor, section: "filters" });
  expect(view.getByText(error)).toBeInTheDocument();
});

test("center bands can be bypassed, cleared and removed by keyboard or pointer", async () => {
  editor.toggleCenterLineFilter(0);
  const view = renderInspector({ editor, section: "filters" });
  await fireEvent.click(view.getByRole("switch", { name: "Włącz pas 1" }));
  expect(view.getByText(/Filtr jest nieaktywny/)).toBeInTheDocument();
  expect(editor.activeRoi?.center_line_filter?.bands?.[0].enabled).toBe(false);
  const remove = view.getByRole("button", { name: "Usuń pas 1" });
  await fireEvent.keyDown(remove, { key: "Escape" });
  expect(editor.activeRoi?.center_line_filter?.bands).toHaveLength(1);
  remove.focus();
  expect(remove).toHaveFocus();
  await fireEvent.click(remove);
  expect(editor.activeRoi?.center_line_filter?.bands).toHaveLength(0);
  await fireEvent.click(view.getByRole("button", { name: "Dodaj pas" }));
  await fireEvent.click(view.getByRole("button", { name: "Usuń pas 1" }));
  expect(editor.activeRoi?.center_line_filter?.bands).toHaveLength(0);
});

test.each([
  ["Poczekaj na resztę kwestii", "0.5", /^Czekanie na resztę kwestii: podaj/],
  ["Poczekaj na resztę kwestii", "9999", /^Czekanie na resztę kwestii: podaj/],
  ["Rozpoznaj powtórkę po przerwie", "0.5", /^Przerwa przed powtórką: podaj/],
  ["Rozpoznaj powtórkę po przerwie", "0", /^Przerwa przed powtórką: podaj/],
  ["Rozpoznaj powtórkę po przerwie", "99999", /^Przerwa przed powtórką: podaj/],
] as const)("multi-line validates %s = %s", async (label, value, error) => {
  const view = renderInspector({ editor, section: "dialogue" });
  await fireEvent.click(view.getByRole("switch", { name: "Osobne kwestie" }));
  await openSection(view, /^Czas łączenia kwestii/);
  await typeIn(view.getByLabelText(label), { target: { value } });
  expect(view.getByText(error)).toBeInTheDocument();
  await typeIn(view.getByLabelText(label), { target: { value: "" } });
  expect(
    editor.activeRoi?.multi_line?.[
      label === "Poczekaj na resztę kwestii" ? "coalesce_frames" : "forget_frames"
    ],
  ).toBe(0);
});
test("ROI controls rename the active region", async () => {
  const view = renderInspector({ editor, section: "area" });
  await typeIn(view.getByLabelText("Nazwa"), { target: { value: "dialogue" } });
  expect(editor.activeRoiPreset?.name).toBe("dialogue");
  await openAdvanced(view);
  expect(view.getByRole("button", { name: "Dobierz automatycznie" })).toBeDisabled();
  editor.deleteRoi(0);
  await vi.advanceTimersByTimeAsync(1);
  expect(view.getByText("Brak obszaru napisów")).toBeInTheDocument();
});

test("speaker tab toggles built-in patterns and keeps the legacy flag in step", async () => {
  const view = renderInspector({ editor, section: "dialogue" });
  // A new ROI starts with every rule off.
  expect(view.getByRole("switch", { name: "Imię z dwukropkiem" })).not.toBeChecked();
  expect(view.getByRole("switch", { name: "Imię w nawiasie" })).not.toBeChecked();
  expect(view.getByRole("switch", { name: "Imię w osobnej linii" })).not.toBeChecked();
  expect(editor.activeRoiPreset?.strip_speaker_prefix).toBe(false);

  await fireEvent.click(view.getByRole("switch", { name: "Imię z dwukropkiem" }));
  expect(editor.activeRoiPreset?.speaker_label?.patterns).toEqual(["colon_prefix"]);
  expect(editor.activeRoiPreset?.strip_speaker_prefix).toBe(true);
  await fireEvent.click(view.getByRole("switch", { name: "Imię z dwukropkiem" }));
  expect(editor.activeRoiPreset?.strip_speaker_prefix).toBe(false);

  await fireEvent.click(view.getByRole("switch", { name: "Imię w nawiasie" }));
  expect(editor.activeRoiPreset?.speaker_label?.patterns).toEqual(["bracket_prefix"]);

  await fireEvent.click(view.getByRole("switch", { name: "Imię w osobnej linii" }));
  expect(editor.activeRoiPreset?.speaker_label?.patterns).toEqual(["bracket_prefix", "name_line"]);
});

test("a legacy ROI is shown as its boolean and upgraded on the first edit", async () => {
  await editor.loadPreset(
    {
      rois: [
        {
          name: "legacy",
          rect: { x: 0, y: 0.7, width: 1, height: 0.3 },
          strip_speaker_prefix: true,
        },
      ],
    },
    "legacy",
  );
  expect(editor.activeRoiPreset?.speaker_label).toBeNull();
  expect(editor.activeRoiPreset?.strip_speaker_prefix).toBe(true);
  const view = renderInspector({ editor, section: "dialogue" });
  expect(view.getByRole("note")).toHaveTextContent("starego ustawienia");
  expect(view.getByRole("switch", { name: "Imię z dwukropkiem" })).toBeChecked();
  expect(view.getByRole("switch", { name: "Imię w nawiasie" })).not.toBeChecked();

  await fireEvent.click(view.getByRole("switch", { name: "Imię w nawiasie" }));
  expect(editor.activeRoiPreset?.speaker_label?.patterns).toEqual([
    "colon_prefix",
    "bracket_prefix",
  ]);
  expect(view.queryByRole("note")).toBeNull();
});

test("custom speaker patterns validate, edit and stay within the limit", async () => {
  const view = renderInspector({ editor, section: "dialogue" });
  await openSection(view, /^Inny zapis lub kolor imienia/);
  await fireEvent.click(view.getByRole("button", { name: "Dodaj zapis" }));
  expect(editor.activeRoiPreset?.speaker_label?.custom_patterns).toEqual(["[{name}]"]);

  const input = view.getByLabelText("Własny zapis 1");
  await typeIn(input, { target: { value: "[NAME]" } });
  expect(view.getByText("Zapis musi zawierać {name}")).toBeInTheDocument();
  expect(input).toHaveAttribute("aria-invalid", "true");
  await typeIn(input, { target: { value: "{name}" } });
  expect(view.getByText("Po {name} musi być tekst, np. ] lub :")).toBeInTheDocument();
  await typeIn(input, { target: { value: "{name}{NAME}:" } });
  expect(view.getByText("{name} może wystąpić tylko raz")).toBeInTheDocument();
  await typeIn(input, { target: { value: "{name} >" } });
  expect(input).toHaveAttribute("aria-invalid", "false");
  expect(editor.activeRoiPreset?.speaker_label?.custom_patterns).toEqual(["{name} >"]);

  for (let i = 1; i < 8; i++) editor.addSpeakerCustomPattern(0);
  await tick();
  expect(view.getByRole("button", { name: "Dodaj zapis" })).toBeDisabled();
  editor.addSpeakerCustomPattern(0);
  expect(editor.activeRoiPreset?.speaker_label?.custom_patterns).toHaveLength(8);

  await fireEvent.click(view.getByRole("button", { name: "Usuń zapis 1" }));
  expect(editor.activeRoiPreset?.speaker_label?.custom_patterns).toHaveLength(7);
});

test("speaker colour filter edits colours, ratio and inline trimming", async () => {
  const view = renderInspector({ editor, section: "dialogue" });
  await openSection(view, /^Inny zapis lub kolor imienia/);
  await fireEvent.click(view.getByRole("switch", { name: "Filtr koloru imion" }));
  expect(editor.activeRoiPreset?.speaker_label?.line_color).toEqual({
    keep: [],
    drop: [],
    min_ratio: 0.02,
    trim_inline_labels: false,
  });

  await fireEvent.click(view.getByRole("button", { name: "Dodaj kolor kwestii" }));
  await fireEvent.click(view.getByRole("button", { name: "Dodaj kolor imienia" }));
  await fireEvent.click(view.getByText("Dopasowanie koloru (Kolor kwestii 1)"));
  await typeIn(view.getByLabelText("Tolerancja: Kolor kwestii 1"), {
    target: { value: "300" },
  });
  const color = editor.activeRoiPreset?.speaker_label?.line_color;
  expect(color?.keep).toEqual([{ color: [255, 255, 255], tolerance: 255 }]);
  expect(color?.drop).toHaveLength(1);

  await typeIn(view.getByLabelText("Minimalny udział koloru (%)"), {
    target: { value: "5" },
  });
  expect(editor.activeRoiPreset?.speaker_label?.line_color?.min_ratio).toBeCloseTo(0.05);
  await typeIn(view.getByLabelText("Minimalny udział koloru (%)"), {
    target: { value: "0" },
  });
  expect(view.getByText("Podaj wartość większą od 0 i najwyżej 100%.")).toBeInTheDocument();

  await fireEvent.click(view.getByRole("switch", { name: "Przycinaj imię na początku linii" }));
  expect(editor.activeRoiPreset?.speaker_label?.line_color?.trim_inline_labels).toBe(true);

  await fireEvent.click(view.getByRole("button", { name: "Usuń: Kolor imienia 1" }));
  expect(editor.activeRoiPreset?.speaker_label?.line_color?.drop).toEqual([]);

  editor.addStep(0, "rotate");
  await tick();
  expect(view.getByRole("alert")).toHaveTextContent("nie działa z obrotem obrazu");

  await fireEvent.click(view.getByRole("switch", { name: "Filtr koloru imion" }));
  expect(editor.activeRoiPreset?.speaker_label?.line_color).toBeNull();
});

test("speaker colours are sampled from the frame into the right list", async () => {
  editor.frames = [
    {
      id: "f",

      base64: "png",
      thumbBlobUrl: "blob:f",
      width: 100,
      height: 50,
      originLabel: "Frame",
    },
  ];
  editor.activeFrameId = "f";
  editor.toggleSpeakerLineColor(0);
  editor.addSpeakerColor(0, "keep");
  editor.addSpeakerColor(0, "drop");
  const view = renderInspector({ editor, section: "dialogue" });
  await openSection(view, /^Inny zapis lub kolor imienia/);

  await fireEvent.click(view.getByRole("button", { name: "Pobierz ze zrzutu: Kolor imienia 1" }));
  const sampling = editor.signalSampling;
  expect(sampling).toMatchObject({ list: "speaker_drop", signalIdx: 0, label: "Kolor imienia 1" });
  expect(view.getByRole("button", { name: "Anuluj pobieranie: Kolor imienia 1" })).toHaveAttribute(
    "aria-pressed",
    "true",
  );
  expect(editor.applySignalSample(sampling!.token, [240, 110, 170])).toBe(true);
  const color = editor.activeRoiPreset?.speaker_label?.line_color;
  expect(color?.drop?.[0].color).toEqual([240, 110, 170]);
  expect(color?.keep?.[0].color).toEqual([255, 255, 255]);

  await fireEvent.click(view.getByRole("button", { name: "Pobierz ze zrzutu: Kolor kwestii 1" }));
  await fireEvent.click(view.getByRole("button", { name: "Anuluj pobieranie: Kolor kwestii 1" }));
  expect(editor.signalSampling).toBeNull();

  // Removing the target while sampling makes a late pick a no-op.
  expect(editor.beginSignalSampling(0, 0, "speaker_keep")).toBe(true);
  const stale = editor.signalSampling!.token;
  editor.removeSpeakerColor(0, "keep", 0);
  expect(editor.applySignalSample(stale, [1, 2, 3])).toBe(false);
  expect(editor.beginSignalSampling(0, 5, "speaker_drop")).toBe(false);
});

test("signal mask edits combinator, threshold, color and signal membership", async () => {
  const view = renderInspector({ editor, section: "color" });
  await fireEvent.click(view.getByRole("switch", { name: "Maska kolorów" }));
  const add = view.getByRole("button", { name: "Dodaj ręcznie szukany kolor" });
  await fireEvent.click(add);
  // One colour leaves nothing to combine.
  expect(view.queryByRole("group", { name: "Kiedy czytać" })).toBeNull();
  await typeIn(view.getByLabelText("Minimum koloru"), { target: { value: "12" } });
  await fireEvent.click(add);
  await pickRule(view, "Wszystkie kolory");
  expect(view.getByLabelText("Minimum każdego koloru")).toHaveValue(12);
  expect(editor.activeRoiPreset?.signal_detection).toMatchObject({
    min_ratio: 0.12,
    combinator: "all",
  });
  expect(editor.activeRoiPreset?.signal_detection?.signals).toHaveLength(2);
  await fireEvent.click(view.getByRole("button", { name: /^Kolor 1:/ }));
  await fireEvent.click(view.getByRole("button", { name: /Zmień: Kolor 1/ }));
  await fireEvent.click(view.getByRole("radio", { name: "Złoty (255/212/0)" }));
  expect(editor.activeRoiPreset?.signal_detection?.signals?.[0].color).toEqual([255, 212, 0]);
  await fireEvent.click(view.getByRole("switch", { name: "Maska kolorów" }));
  expect(editor.activeRoiPreset?.signal_detection).toBeNull();
});
test("the position band is dragged by its edges and multiline tracking validates its timing", async () => {
  const view = renderInspector({ editor, section: "filters" });
  await fireEvent.click(view.getByRole("switch", { name: "Filtr położenia" }));
  // A new band is 45–55%, announced without float noise (0.45 + 0.1).
  expect(view.getByText("45% – 55%")).toBeInTheDocument();
  expect(view.getByRole("slider", { name: "Prawa krawędź pasa 1" })).toHaveAttribute(
    "aria-valuenow",
    "55",
  );
  editor.updateCenterLineBand(0, 0, { start_ratio: 0.2, width_ratio: 0.3 });
  await tick();
  expect(view.getByText("20% – 50%")).toBeInTheDocument();
  await fireEvent.keyDown(view.getByRole("slider", { name: "Lewa krawędź pasa 1" }), {
    key: "ArrowRight",
  });
  await fireEvent.keyDown(view.getByRole("slider", { name: "Prawa krawędź pasa 1" }), {
    key: "ArrowRight",
  });
  const band = editor.activeRoiPreset?.center_line_filter?.bands?.[0];
  expect(band?.start_ratio).toBeCloseTo(0.21);
  expect(band?.width_ratio).toBeCloseTo(0.3);

  // The band follows the drag before the pointer is released.
  const thumb = view.getByRole("slider", { name: "Prawa krawędź pasa 1" });
  vi.spyOn(Element.prototype, "getBoundingClientRect").mockReturnValue(new DOMRect(0, 0, 100, 20));
  await fireEvent.pointerDown(thumb, { clientX: 51 });
  await fireEvent.pointerMove(window, { clientX: 80 });
  expect(view.getByText("21% – 80%")).toBeInTheDocument();
  expect(editor.activeRoiPreset?.center_line_filter?.bands?.[0].width_ratio).toBeCloseTo(0.59);
  await fireEvent.pointerUp(window);
  vi.mocked(Element.prototype.getBoundingClientRect).mockRestore();

  await view.rerender({ editor, section: "dialogue" });
  await fireEvent.click(view.getByRole("switch", { name: "Osobne kwestie" }));
  await openSection(view, /^Czas łączenia kwestii/);
  await typeIn(view.getByLabelText("Poczekaj na resztę kwestii"), {
    target: { value: "3" },
  });
  await typeIn(view.getByLabelText("Rozpoznaj powtórkę po przerwie"), {
    target: { value: "6" },
  });
  expect(editor.activeRoiPreset?.multi_line).toMatchObject({
    coalesce_frames: 3,
    forget_frames: 6,
  });
  await typeIn(view.getByLabelText("Poczekaj na resztę kwestii"), {
    target: { value: "-1" },
  });
  expect(view.getByText(/^Czekanie na resztę kwestii: podaj/)).toBeInTheDocument();
  await fireEvent.click(view.getByRole("switch", { name: "Osobne kwestie" }));
  expect(editor.activeRoiPreset?.multi_line).toBeNull();
});
test("pipeline UI adds, duplicates, bypasses, reorders, previews and removes steps", async () => {
  const view = renderInspector({ editor, section: "image" });
  expect(view.getByRole("radio", { name: /^Bez obróbki/ })).toBeChecked();
  expect(view.queryByRole("radio", { name: /^Własny zestaw/ })).toBeNull();
  await openAdvanced(view);
  await fireEvent.click(view.getByRole("button", { name: "Dodaj operację" }));
  await fireEvent.click(view.getByRole("menuitem", { name: /Skala szarości/ }));
  await fireEvent.click(view.getByRole("button", { name: /1 Skala szarości/ }));
  expect(editor.activeRoi?.pipeline[0].step.kind).toBe("grayscale");
  await fireEvent.click(view.getByTitle("Duplikuj"));
  expect(editor.activeRoi?.pipeline).toHaveLength(2);
  await fireEvent.click(view.getAllByTitle("Włącz lub pomiń")[0]);
  expect(editor.activeRoi?.pipeline[0].enabled).toBe(false);
  const id = editor.activeRoi?.pipeline[0].id;
  await fireEvent.click(view.getAllByTitle("W dół")[0]);
  expect(editor.activeRoi?.pipeline[1].id).toBe(id);
  const operations = within(view.getByRole("list", { name: "Operacje na obrazie" }));
  const firstStep = within(operations.getAllByRole("listitem")[0]);
  await fireEvent.click(firstStep.getByRole("button", { name: /Skala szarości/ }));
  await fireEvent.click(firstStep.getByRole("button", { name: "Pokaż obraz po tej operacji" }));
  expect(editor.previewUpToIndex).toBe(0);
  await fireEvent.click(view.getAllByTitle("Usuń")[0]);
  expect(editor.activeRoi?.pipeline).toHaveLength(1);
  await fireEvent.click(view.getByRole("button", { name: "Usuń wszystkie" }));
  expect(editor.activeRoi?.pipeline).toEqual([]);
  await fireEvent.click(view.getByRole("button", { name: "Dodaj operację" }));
  expect(view.getByRole("button", { name: "Zamknij menu" })).toBeInTheDocument();
  await fireEvent.click(view.getByRole("menuitem", { name: /Skala szarości/ }));
  expect(editor.activeRoi?.pipeline).toHaveLength(1);
});

test("a ready-made image set can be tried without losing the author's own one", async () => {
  editor.addStep(0, "grayscale");
  const view = renderInspector({ editor, section: "image" });
  const kinds = () => editor.activeRoi?.pipeline.map((item) => item.step.kind);
  expect(view.getByRole("radio", { name: /^Własny zestaw/ })).toBeChecked();

  await fireEvent.click(view.getByRole("radio", { name: /^Cienkie litery/ }));
  expect(kinds()).toEqual(["grayscale", "threshold", "morphology"]);
  expect(view.getByRole("radio", { name: /^Cienkie litery/ })).toBeChecked();
  await fireEvent.click(view.getByRole("radio", { name: /^Bez obróbki/ }));
  expect(kinds()).toEqual([]);

  await fireEvent.click(view.getByRole("radio", { name: /^Własny zestaw/ }));
  expect(kinds()).toEqual(["grayscale"]);
});

test("the frame section places a ready-made frame on the screenshot", async () => {
  withFrame();
  const view = renderInspector({ editor, section: "area" });
  await fireEvent.click(view.getByRole("button", { name: "Góra ekranu" }));
  expect(editor.activeRoi?.rect).toEqual({ x: 0.1, y: 0.02, width: 0.8, height: 0.28 });
  expect(editor.activeRoi?.geometry).toMatchObject({ reference: { width: 1000, height: 500 } });
});

test("one tolerance is edited in one place, by slider or number", async () => {
  editor.toggleSignalDetection(0);
  editor.addSignal(0);
  editor.updateSignalConfig(0, (cfg) => ({
    ...cfg,
    signals: [{ color: [250, 250, 250], tolerance: 10 }],
  }));
  const view = renderInspector({ editor, section: "color" });
  await openOptions(view);
  expect(view.getAllByLabelText("Tolerancja koloru 1")).toHaveLength(1);
  const slider = view.getByRole("slider", { name: "Suwak — Tolerancja koloru 1" });
  await fireEvent.keyDown(slider, { key: "ArrowRight" });
  expect(editor.activeRoi?.signal_detection?.signals?.[0].tolerance).toBe(11);
  await typeIn(view.getByLabelText("Tolerancja koloru 1"), { target: { value: "300" } });
  expect(editor.activeRoi?.signal_detection?.signals?.[0].tolerance).toBe(255);
});

test("a multi-point sample writes its tolerance and the row confirms it briefly", async () => {
  editor.frames = [
    {
      id: "f",

      base64: "png",
      thumbBlobUrl: "blob:f",
      width: 1000,
      height: 500,
      originLabel: "Frame",
    },
  ];
  editor.activeFrameId = "f";
  editor.toggleSignalDetection(0);
  editor.addSignal(0);
  const view = renderInspector({ editor, section: "color" });
  expect(editor.beginSignalSampling(0, 0)).toBe(true);
  expect(
    editor.applySignalSample(editor.signalSampling!.token, [250, 248, 240], { tolerance: 12 }),
  ).toBe(true);
  expect(editor.activeRoi?.signal_detection?.signals?.[0]).toMatchObject({
    color: [250, 248, 240],
    tolerance: 12,
  });
  await tick();
  expect(view.getByText(/Pobrano ze zrzutu/)).toHaveTextContent("250/248/240");
  vi.advanceTimersByTime(3000);
  await tick();
  expect(view.queryByText(/Pobrano ze zrzutu/)).toBeNull();
});

test("hovering, focusing or dragging a tolerance publishes a live match preview", async () => {
  editor.toggleSignalDetection(0);
  editor.addSignal(0);
  editor.updateSignalConfig(0, (cfg) => ({
    ...cfg,
    signals: [{ color: [250, 250, 250], tolerance: 10 }],
  }));
  const view = renderInspector({ editor, section: "color" });
  await openOptions(view);
  const slider = view.getByRole("slider", { name: "Suwak — Tolerancja koloru 1" });
  const control = slider.closest("[role=presentation]") as HTMLElement;

  await fireEvent.pointerEnter(control);
  expect(editor.matchPreview).toEqual({
    roiIdx: 0,
    signal: { color: [250, 250, 250], tolerance: 10 },
  });
  await fireEvent.pointerLeave(control);
  expect(editor.matchPreview).toBeNull();

  slider.focus();
  await fireEvent.focusIn(slider);
  await fireEvent.keyDown(slider, { key: "ArrowRight" });
  expect(editor.matchPreview).toEqual({
    roiIdx: 0,
    signal: { color: [250, 250, 250], tolerance: 11 },
  });
  // Moving on to the exact tolerance of the same colour keeps the preview.
  const number = view.getByLabelText("Tolerancja koloru 1");
  await fireEvent.focusOut(slider, { relatedTarget: number });
  await fireEvent.focusIn(number);
  expect(editor.matchPreview).not.toBeNull();
  await fireEvent.focusOut(number, { relatedTarget: document.body });
  expect(editor.matchPreview).toBeNull();

  // Removing the controls while hovering clears the preview too.
  await fireEvent.pointerEnter(control);
  expect(editor.matchPreview).not.toBeNull();
  view.unmount();
  expect(editor.matchPreview).toBeNull();
});

function withFrame() {
  editor.frames = [
    {
      id: "f",

      base64: "png",
      thumbBlobUrl: "blob:f",
      width: 1000,
      height: 500,
      originLabel: "Frame",
    },
  ];
  editor.activeFrameId = "f";
}

test("a minimum stored in pixels reads as that pixel count and changes only when edited", async () => {
  withFrame();
  editor.toggleSignalDetection(0);
  editor.addSignal(0);
  const view = renderInspector({ editor, section: "color" });
  // The default ROI is 1000 × 150 px on this 1000 × 500 frame.
  const minimum = view.getByLabelText("Minimum koloru");
  expect(minimum).toHaveValue(32);
  expect(editor.activeRoi?.signal_detection).not.toHaveProperty("min_ratio");
  expect(view.getAllByTestId("px-reference-note")[0]).toHaveTextContent(
    "Piksele na zrzucie 1000×500 (obszar 1000×150 px)",
  );
  await typeIn(minimum, { target: { value: "750" } });
  const ratio = editor.activeRoi?.signal_detection?.min_ratio ?? Number.NaN;
  // Stored as the share whose runtime floor on this crop is exactly 750 px.
  expect(ratio).toBe(floorShareFromPx(750, 150_000));
  expect(floorPixels(editor.activeRoi!.signal_detection!, 150_000)).toBe(750);
  expect(minimum).toHaveValue(750);
  // More than the area has is explained and not saved, never clamped.
  await typeIn(minimum, { target: { value: "200000" } });
  expect(view.getByText("Obszar ma 150000 px — wpisz najwyżej 150000 px.")).toBeInTheDocument();
  expect(editor.activeRoi?.signal_detection?.min_ratio).toBe(ratio);
  await typeIn(minimum, { target: { value: "750" } });
  // Older apps read the same minimum in pixels.
  expect(editor.roiPresets[0].signal_detection?.min_signal_pixels).toBe(750);
  await typeIn(minimum, { target: { value: "" } });
  expect(editor.activeRoi?.signal_detection?.min_ratio).toBe(0);
});

test("the pixel minimum is counted on the screenshot being viewed; the stored share stays", async () => {
  withFrame();
  editor.toggleSignalDetection(0);
  editor.addSignal(0);
  const view = renderInspector({ editor, section: "color" });
  await typeIn(view.getByLabelText("Minimum koloru"), { target: { value: "300" } });
  const stored = JSON.parse(JSON.stringify(editor.activeRoi!.signal_detection));
  // A screenshot twice as large: the ROI crop has four times the pixels.
  editor.frames = [
    ...editor.frames,
    {
      id: "big",
      base64: "png",
      thumbBlobUrl: "blob:big",
      width: 2000,
      height: 1000,
      originLabel: "Big",
    },
  ];
  editor.activeFrameId = "big";
  await tick();
  // 300 px on the 1000×150 crop is 299.5 / 150 000; on the 2000×300 crop the
  // runtime floor is ceil(1198.0…) — shown as such, never re-encoded.
  expect(view.getByLabelText("Minimum koloru")).toHaveValue(
    floorPixels(editor.activeRoi!.signal_detection!, 600_000),
  );
  expect(view.getByLabelText("Minimum koloru")).toHaveValue(1198);
  expect(view.getAllByTestId("px-reference-note")[0]).toHaveTextContent(
    "Piksele na zrzucie 2000×1000",
  );
  // The change of every number is said, not left to be noticed.
  expect(view.getAllByTestId("px-reference-note")[0]).toHaveTextContent(
    "Przeliczono piksele na zrzut 2000×1000.",
  );
  expect(editor.activeRoi!.signal_detection).toEqual(stored);
});

test("a pixel minimum stays visible when there is no screenshot to convert it", async () => {
  editor.toggleSignalDetection(0);
  editor.addSignal(0);
  const view = renderInspector({ editor, section: "color" });
  const minimum = view.getByLabelText("Minimum koloru");
  expect(minimum).toHaveValue(null);
  expect(
    view.getByText("Zapisane jako 32 px. Wczytaj zrzut, aby edytować minimum w pikselach."),
  ).toBeInTheDocument();
  expect(view.getByRole("button", { name: "Ustaw na podstawie zrzutu" })).toBeDisabled();
  // Without a size, nothing is guessed: the field stays a percentage.
  expect(view.getByText("% obszaru")).toBeInTheDocument();
  expect(view.getAllByTestId("px-reference-note")[0]).toHaveTextContent(
    "Wczytaj zrzut, aby ustawić progi w pikselach.",
  );
});

test("diagnostics show the match share, the exclusions and why a frame is rejected", async () => {
  editor.toggleSignalDetection(0);
  editor.addSignal(0);
  editor.addSignal(0);
  editor.addExcludedColor(0);
  const preview = {
    after_png: "",
    recognized: [],
    rejected_text: null,
    rejected_reason: null,
    rejected_confidence: null,
    ocr_error: null,
    appearance_rejected: [],
    signal_blocked: true,
    signal_pixel_count: 600,
    signal_pixel_counts: [600, 40],
    signal_diagnostics: {
      union: 610,
      variants: [],
      excluded: 25,
      total: 1000,
      floor: 50,
      ceilings: [500, null],
      verdict: { kind: "above_ceiling", signal: 0 },
    },
  } satisfies RoiPreviewResult;
  editor.visualPreview = preview;
  const view = renderInspector({ editor, section: "color" });
  await openExcluded(view);
  const summary = view.getByTestId("signal-mask-summary");
  expect(summary).toHaveTextContent(
    "Ten zrzut zostanie pominięty: kolor 1 zajmuje za dużo (60% > 50%).",
  );
  expect(view.getByTitle("600 px — za dużo")).toHaveTextContent("600 px (60%)");
  // One colour below the minimum is fine while any colour is enough.
  expect(view.getByTitle("40 px")).toHaveTextContent("40 px (4%)");
  expect(view.getByText(/Na zrzucie pominięto 25 px · 2,5% obszaru/)).toBeInTheDocument();

  editor.visualPreview = {
    ...preview,
    signal_blocked: false,
    signal_diagnostics: { ...preview.signal_diagnostics, excluded: 0, verdict: { kind: "pass" } },
  };
  await tick();
  expect(view.getByTestId("signal-mask-summary")).toHaveTextContent(
    "Ten zrzut zostanie odczytany.",
  );
});

test("a signal ceiling is set as a percentage without a screenshot and cleared when emptied", async () => {
  editor.toggleSignalDetection(0);
  editor.addSignal(0);
  const view = renderInspector({ editor, section: "color" });
  await openOptions(view);
  const ceiling = view.getByLabelText("Maksimum");
  await typeIn(ceiling, { target: { value: "30" } });
  expect(editor.activeRoi?.signal_detection?.signals?.[0].max_ratio).toBeCloseTo(0.3);
  expect(ceiling).toHaveValue(30);
  await typeIn(ceiling, { target: { value: "" } });
  expect(editor.activeRoi?.signal_detection?.signals?.[0]).not.toHaveProperty("max_ratio");
});

test("a signal ceiling typed in pixels is exactly that many pixels at runtime", async () => {
  withFrame();
  editor.toggleSignalDetection(0);
  editor.addSignal(0);
  const view = renderInspector({ editor, section: "color" });
  await openOptions(view);
  const ceiling = view.getByLabelText("Maksimum");
  await typeIn(ceiling, { target: { value: "45000" } });
  const signal = editor.activeRoi!.signal_detection!.signals![0];
  expect(signal.max_ratio).toBe(ceilingShareFromPx(45_000, 150_000));
  expect(ceilingPixels(signal, 150_000)).toBe(45_000);
  expect(ceiling).toHaveValue(45000);
  await typeIn(ceiling, { target: { value: "" } });
  expect(editor.activeRoi?.signal_detection?.signals?.[0]).not.toHaveProperty("max_ratio");
});

test("excluded colours are added, edited, sampled and removed from the mask tab", async () => {
  withFrame();
  editor.toggleSignalDetection(0);
  const view = renderInspector({ editor, section: "color" });
  await openExcluded(view);
  await fireEvent.click(view.getByRole("button", { name: "Dodaj ręcznie kolor wykluczony" }));
  expect(editor.activeRoi?.signal_detection?.exclude).toHaveLength(1);
  await fireEvent.click(view.getByRole("button", { name: /Zmień: Kolor wykluczony 1/ }));
  await fireEvent.click(view.getByRole("radio", { name: "Niebieski (59/130/246)" }));
  expect(editor.activeRoi?.signal_detection?.exclude?.[0].color).toEqual([59, 130, 246]);
  await typeIn(view.getByLabelText("Tolerancja koloru wykluczonego 1"), {
    target: { value: "12" },
  });
  expect(editor.activeRoi?.signal_detection?.exclude?.[0].tolerance).toBe(12);
  expect(view.queryByLabelText(/^Maksimum/)).toBeNull();

  const sample = view.getByRole("button", {
    name: "Pobierz ponownie ze zrzutu: Kolor wykluczony 1",
  });
  await fireEvent.click(sample);
  expect(editor.signalSampling).toMatchObject({ list: "signal_exclude", signalIdx: 0 });
  await fireEvent.click(view.getByRole("button", { name: "Anuluj pobieranie" }));
  expect(editor.signalSampling).toBeNull();
  await fireEvent.click(view.getByRole("button", { name: "Usuń: Kolor wykluczony 1" }));
  expect(editor.activeRoi?.signal_detection?.exclude).toEqual([]);
});

test("every section is open side by side, can be pointed at, and says what it holds", async () => {
  const onSection = vi.fn();
  const view = renderInspector({ editor, section: null, onSection });
  const header = (id: string) =>
    view.container.querySelector<HTMLElement>(`[data-section="${id}"]`)!;
  const ids = ["area", "image", "color", "filters", "dialogue"];
  for (const id of ids) {
    // Each column shows its own controls without unfolding anything.
    const column = header(id).closest<HTMLElement>("[data-section-column]")!;
    expect(column.querySelector("[data-section-body]")?.childElementCount).toBeGreaterThan(0);
    expect(header(id)).toHaveAttribute("aria-pressed", "false");
  }
  expect(header("color")).toHaveAccessibleName(/Gdy aplikacja czyta coś/);
  await fireEvent.click(header("dialogue"));
  expect(onSection).toHaveBeenLastCalledWith("dialogue");
  await view.rerender({ section: "dialogue" });
  expect(header("dialogue")).toHaveAttribute("aria-pressed", "true");
  await fireEvent.click(header("dialogue"));
  expect(onSection).toHaveBeenLastCalledWith(null);

  editor.toggleSignalDetection(0);
  await tick();
  expect(header("color")).toHaveAccessibleName(/Dodaj kolor do maski/);
  editor.addSignal(0);
  editor.addStep(0, "grayscale");
  editor.toggleCenterLineFilter(0);
  editor.toggleSpeakerPattern(0, "colon_prefix", true);
  editor.toggleMultiLine(0);
  await tick();
  expect(header("color")).toHaveAccessibleName(/1 kolor/);
  expect(header("image")).toHaveAccessibleName(/1 operacja/);
  expect(header("filters")).toHaveAccessibleName(/Filtr: położenie/);
  expect(header("dialogue")).toHaveAccessibleName(/Bez imion, osobne kwestie/);

  expect(editor.areaUnplaced).toBe(true);
  editor.updateRoiRect(0, { x: 0.1, y: 0.7, width: 0.8, height: 0.25 });
  await tick();
  expect(header("area")).toHaveAccessibleName(/80% szerokości i 25% wysokości/);
});

test("labelled verify frames are scored and their suggestion applied", async () => {
  editor.toggleSignalDetection(0);
  editor.addSignal(0);
  const row = (frameId: string, count: number, pass: boolean) => ({
    frameId,
    originLabel: frameId,
    thumbBlobUrl: "",
    signalBlocked: !pass,
    signalPixelCount: count,
    signalPixelCounts: [count],
    signalDiagnostics: {
      union: count,
      variants: [],
      excluded: 0,
      total: 1000,
      floor: 32,
      ceilings: [null],
      verdict: pass ? { kind: "pass" as const } : { kind: "below_floor" as const },
    },
    recognizedCount: pass ? 1 : 0,
    recognizedText: [],
    rejectedReason: null,
    appearanceRejected: false,
    totalMs: 5,
  });
  editor.verifyResults = [row("subtitle", 40, true), row("sky", 35, true), row("dark", 2, false)];
  const view = render(TestPanel, { editor, onSection: vi.fn(), onAddShots: vi.fn() });
  expect(view.getByTestId("mask-tuning-summary")).toHaveTextContent(
    "Oznacz co najmniej jeden zrzut",
  );
  expect(view.getByText("Maska: za mało szukanych kolorów (0,2% < 3,2%)")).toBeInTheDocument();

  const answer = (frame: string, name: string) =>
    fireEvent.click(
      within(view.getByRole("group", { name: `Czy widać napis: ${frame}` })).getByRole("button", {
        name,
      }),
    );
  await answer("subtitle", "Widać napis");
  await answer("sky", "Bez napisu");
  expect(editor.frameLabels).toEqual({ subtitle: "text", sky: "no_text" });
  expect(view.getByText("Napis odczytany")).toBeInTheDocument();
  expect(view.getByText("Odczytano zbędny tekst")).toBeInTheDocument();
  expect(view.getByTestId("mask-tuning-summary")).toHaveTextContent("Ocenione zrzuty: 2");
  const summary = view.getByTestId("mask-tuning-summary");
  expect(summary).toHaveTextContent("Podpowiedź: minimum 3,75% obszaru");
  await fireEvent.click(within(summary).getByRole("button", { name: "Ustaw" }));
  expect(editor.activeRoi?.signal_detection?.min_ratio).toBe(0.0375);

  editor.verifyResults = [row("subtitle", 0, false), row("sky", 35, true)];
  await tick();
  expect(view.getByText("Nie odczytano napisu")).toBeInTheDocument();
  expect(view.getByTestId("mask-tuning-summary")).toHaveTextContent(
    "maska nie znajduje żadnego piksela",
  );

  editor.verifyResults = [row("subtitle", 40, true), row("sky", 2, false)];
  await tick();
  expect(view.getByText("Nic nie odczytano, tak ma być")).toBeInTheDocument();
  expect(view.getByTestId("mask-tuning-summary")).toHaveTextContent(
    "Maska działa dobrze na wszystkich ocenionych zrzutach.",
  );
});

test("a problem in the test opens its screenshot and the section that fixes it", async () => {
  withFrame();
  editor.frames = [...editor.frames, { ...editor.frames[0], id: "g", originLabel: "Second" }];
  editor.setFrameLabel("g", "text");
  editor.verifyResults = [
    {
      frameId: "g",
      originLabel: "Second",
      thumbBlobUrl: "",
      signalBlocked: false,
      signalPixelCount: 0,
      signalPixelCounts: [],
      signalDiagnostics: null,
      recognizedCount: 0,
      recognizedText: [],
      rejectedReason: "center_line",
      appearanceRejected: false,
      totalMs: 1,
    },
  ];
  const onSection = vi.fn();
  const view = render(TestPanel, { editor, onSection, onAddShots: vi.fn() });
  expect(view.queryByTestId("mask-tuning-summary")).toBeNull();
  await fireEvent.click(view.getByRole("button", { name: "Popraw filtr położenia" }));
  expect(editor.activeFrameId).toBe("g");
  expect(onSection).toHaveBeenCalledWith("filters", undefined);
});

test("a mask colour switches model and outline without losing its ceiling", async () => {
  editor.toggleSignalDetection(0);
  editor.addSignal(0);
  const view = renderInspector({ editor, section: "color" });
  await openOptions(view);
  await typeIn(view.getByLabelText("Maksimum"), {
    target: { value: "30" },
  });
  const tolerance = editor.activeRoi!.signal_detection!.signals![0].tolerance;

  await fireEvent.click(view.getByRole("button", { name: "HSV" }));
  let signal = editor.activeRoi!.signal_detection!.signals![0];
  expect(signal.hsv).toBeTruthy();
  expect(signal.max_ratio).toBeCloseTo(0.3);
  expect(signal.tolerance).toBeGreaterThanOrEqual(tolerance);

  await fireEvent.click(view.getByRole("switch", { name: "Wymagaj obrysu koloru 1" }));
  signal = editor.activeRoi!.signal_detection!.signals![0];
  expect(signal.outline).toMatchObject({ radius: 1, color: null });
  expect(signal.hsv).toBeTruthy();
  expect(signal.max_ratio).toBeCloseTo(0.3);

  await fireEvent.click(view.getByRole("button", { name: "Razem" }));
  signal = editor.activeRoi!.signal_detection!.signals![0];
  expect(signal).not.toHaveProperty("hsv");
  expect(signal.outline).toBeTruthy();
});

test("excluded colours get a model but no outline rule", async () => {
  editor.toggleSignalDetection(0);
  editor.addExcludedColor(0);
  const view = renderInspector({ editor, section: "color" });
  await openExcluded(view);
  await openOptions(view);
  expect(
    view.getByRole("group", { name: "Model koloru koloru wykluczonego 1" }),
  ).toBeInTheDocument();
  expect(view.queryByRole("switch", { name: /obrysu/ })).toBeNull();
});

test("speaker line colours can use per-channel tolerance but not HSV", async () => {
  editor.toggleSpeakerLineColor(0);
  editor.addSpeakerColor(0, "keep");
  const view = renderInspector({ editor, section: "dialogue" });
  await openSection(view, /^Inny zapis lub kolor imienia/);
  expect(view.queryByRole("button", { name: "HSV" })).toBeNull();
  await fireEvent.click(view.getByText("Dopasowanie koloru (Kolor kwestii 1)"));
  await fireEvent.click(view.getByRole("button", { name: "R/G/B" }));
  const keep = editor.activeRoiPreset?.speaker_label?.line_color?.keep?.[0];
  expect(keep?.tolerance_rgb).toEqual([keep!.tolerance, keep!.tolerance, keep!.tolerance]);
  expect(view.getByLabelText("Tolerancja B (Kolor kwestii 1)")).toBeInTheDocument();
});

test("variants mode seeds a variant per mask and edits terms, variants and signals", async () => {
  editor.toggleSignalDetection(0);
  editor.addSignal(0);
  editor.addSignal(0);
  editor.addSignal(0);
  const view = renderInspector({ editor, section: "color" });
  await pickRule(view, "Warianty");
  const cfg = () => editor.activeRoiPreset!.signal_detection!;
  expect(cfg().variants).toHaveLength(1);
  expect(cfg().variants![0].terms.map((t) => t.signals)).toEqual([[0], [1], [2]]);
  expect(cfg().combinator).toBe("any");
  expect(view.queryByLabelText(/^Minimum (każdego|wszystkich)/)).toBeNull();
  // Every colour has its condition, so nothing more can be added to this variant.
  expect(view.queryByRole("button", { name: /^Dodaj warunek/ })).toBeNull();
  expect(view.queryByRole("combobox")).toBeNull();

  const addSecondColor = async () => {
    await fireEvent.click(
      view.getByRole("combobox", { name: "Dodaj kolor do: warunek 2 wariantu 1" }),
    );
    await fireEvent.click(view.getByRole("option", { name: /^2/ }));
  };
  // Drop term 2 and turn the last one into "2 or 3": one style, text in either colour.
  await fireEvent.click(view.getByRole("button", { name: "Usuń warunek 2 wariantu 1" }));
  await addSecondColor();
  expect(cfg().variants![0].terms.map((t) => t.signals)).toEqual([[0], [1, 2]]);
  // A condition keeps its last colour; only a sum offers removing one.
  expect(view.queryByRole("button", { name: /^Usuń kolor 1 z/ })).toBeNull();
  await fireEvent.click(view.getByRole("button", { name: "Usuń kolor 2 z: warunek 2 wariantu 1" }));
  expect(cfg().variants![0].terms[1].signals).toEqual([2]);
  await addSecondColor();

  await typeIn(view.getByLabelText("Minimum: warunek 1 wariantu 1 (% obszaru)"), {
    target: { value: "30" },
  });
  await typeIn(view.getByLabelText("Maksimum: warunek 2 wariantu 1 (% obszaru)"), {
    target: { value: "20" },
  });
  expect(cfg().variants![0].terms[0].min_ratio).toBeCloseTo(0.3);
  expect(cfg().variants![0].terms[1].max_ratio).toBeCloseTo(0.2);
  await typeIn(view.getByLabelText("Maksimum: warunek 2 wariantu 1 (% obszaru)"), {
    target: { value: "" },
  });
  expect("max_ratio" in cfg().variants![0].terms[1]).toBe(false);

  await fireEvent.click(view.getByRole("button", { name: "Dodaj wariant" }));
  expect(cfg().variants).toHaveLength(2);
  await fireEvent.click(view.getByRole("button", { name: "Usuń kolor 2 z: warunek 2 wariantu 2" }));
  await fireEvent.click(view.getByRole("button", { name: "Dodaj warunek: wariant 2" }));
  expect(cfg().variants![1].terms).toHaveLength(3);
  expect(cfg().min_ratio).toBe(
    Math.min(...cfg().variants!.flatMap((v) => v.terms.map((t) => t.min_ratio ?? 0))),
  );
  await fireEvent.click(view.getByRole("button", { name: "Usuń wariant 2" }));
  expect(cfg().variants).toHaveLength(1);

  // Removing signal 2 remaps the term to signal 2 (formerly 3).
  editor.removeSignal(0, 1);
  await tick();
  expect(cfg().variants![0].terms.map((t) => t.signals)).toEqual([[0], [1]]);

  await pickRule(view, "Wszystkie kolory");
  expect(cfg().variants ?? []).toEqual([]);
  expect(cfg().combinator).toBe("all");
});

test("variant diagnostics show which variant holds and why a frame is rejected", async () => {
  editor.toggleSignalDetection(0);
  editor.addSignal(0);
  editor.addSignal(0);
  editor.updateSignalConfig(0, (cfg) => ({
    ...cfg,
    variants: [
      { terms: [{ signals: [0], min_ratio: 0.3 }] },
      {
        terms: [
          { signals: [0], min_ratio: 0.3 },
          { signals: [1], min_ratio: 0.02 },
        ],
      },
    ],
  }));
  const diagnostics = {
    union: 400,
    variants: [
      { terms: [{ count: 100, floor: 300, ceiling: null }], holds: false },
      {
        terms: [
          { count: 400, floor: 300, ceiling: null },
          { count: 5, floor: 20, ceiling: null },
        ],
        holds: false,
      },
    ],
    excluded: 0,
    total: 1000,
    floor: 20,
    ceilings: [null, null],
    verdict: { kind: "no_variant" },
  } satisfies RoiPreviewResult["signal_diagnostics"];
  editor.visualPreview = {
    after_png: null,
    recognized: [],
    rejected_text: null,
    rejected_reason: null,
    rejected_confidence: null,
    ocr_error: null,
    appearance_rejected: [],
    signal_blocked: true,
    signal_pixel_count: 400,
    signal_pixel_counts: [400, 5],
    signal_diagnostics: diagnostics,
  };
  const view = renderInspector({ editor, section: "color" });
  expect(view.getByTestId("signal-mask-summary")).toHaveTextContent(
    "żaden wariant nie pasuje — najbliżej był wariant 1: kolor 1 poniżej minimum (10% < 30%)",
  );
  const second = view.getByRole("region", { name: "Wariant 2" });
  expect(second).toHaveTextContent("nie pasuje");
  // Counted in pixels, like the threshold it is judged against.
  expect(within(second).getByTitle("kolor 2: 5 px, minimum 20 px")).toHaveTextContent(
    "Za mało: 5 px z 20",
  );
  // A met condition repeats nothing: its share is in the colour list.
  expect(within(second).queryByTitle(/^kolor 1:/)).toBeNull();
  const setFloor = vi.spyOn(editor, "setMaskFloorFromFrame").mockResolvedValue(true);
  await fireEvent.click(
    within(second).getByRole("button", { name: "Ustaw na podstawie zrzutu: wariant 2" }),
  );
  expect(setFloor).toHaveBeenCalledExactlyOnceWith(1);

  // A colour's own maximum still applies with variants, so it stays editable.
  expect(view.getByTitle("400 px")).toBeInTheDocument();
  await openOptions(view);
  expect(view.queryByLabelText("Maksimum")).toBeNull();
  editor.updateSignalConfig(0, (cfg) => ({
    ...cfg,
    signals: cfg.signals!.map((s, i) => (i === 0 ? { ...s, max_ratio: 0.3 } : s)),
  }));
  editor.visualPreview = {
    ...editor.visualPreview!,
    signal_diagnostics: { ...diagnostics, ceilings: [300, null] },
  };
  await tick();
  expect(view.getByLabelText("Maksimum")).toHaveValue(30);
  expect(view.getByTitle("400 px — za dużo")).toBeInTheDocument();
});

test("labelled frames suggest per-term floors for a mask with variants", async () => {
  editor.toggleSignalDetection(0);
  editor.addSignal(0);
  editor.addSignal(0);
  editor.updateSignalConfig(0, (cfg) => ({
    ...cfg,
    variants: [
      {
        terms: [
          { signals: [0], min_ratio: 0.5 },
          { signals: [1], min_ratio: 0.5 },
        ],
      },
    ],
  }));
  const row = (frameId: string, box: number, text: number) => ({
    frameId,
    originLabel: frameId,
    thumbBlobUrl: "",
    signalBlocked: true,
    signalPixelCount: box + text,
    signalPixelCounts: [box, text],
    signalDiagnostics: {
      union: box + text,
      variants: [
        {
          terms: [
            { count: box, floor: 500, ceiling: null },
            { count: text, floor: 500, ceiling: null },
          ],
          holds: false,
        },
      ],
      excluded: 0,
      total: 1000,
      floor: 500,
      ceilings: [null, null],
      verdict: { kind: "no_variant" as const },
    },
    recognizedCount: 0,
    recognizedText: [],
    rejectedReason: null,
    appearanceRejected: false,
    totalMs: 5,
  });
  editor.verifyResults = [row("subtitle", 400, 40), row("plain", 300, 0), row("sky", 100, 0)];
  editor.setFrameLabel("subtitle", "text");
  editor.setFrameLabel("plain", "text");
  editor.setFrameLabel("sky", "no_text");
  const view = render(TestPanel, { editor, onSection: vi.fn(), onAddShots: vi.fn() });
  const summary = view.getByTestId("mask-tuning-summary");
  expect(summary).toHaveTextContent("Wariant 1: warunek 1: 25% obszaru · warunek 2: 2% obszaru");
  expect(summary).toHaveTextContent("nie obejmuje żaden wariant: 1");
  await fireEvent.click(within(summary).getByRole("button", { name: "Ustaw" }));
  const cfg = editor.activeRoi!.signal_detection!;
  expect(cfg.variants![0].terms.map((t) => t.min_ratio)).toEqual([0.25, 0.02]);
  expect(cfg.min_ratio).toBe(0.02);
  expect(cfg.combinator).toBe("any");
});

test("a new variant swaps its last term to an unused signal instead of duplicating", async () => {
  editor.toggleSignalDetection(0);
  editor.addSignal(0);
  editor.addSignal(0);
  editor.addSignal(0);
  editor.updateSignalConfig(0, (cfg) => ({
    ...cfg,
    variants: [
      {
        terms: [
          { signals: [0], min_ratio: 0.3 },
          { signals: [1], min_ratio: 0.01 },
        ],
      },
    ],
  }));
  editor.visualPreview = {
    after_png: null,
    recognized: [],
    rejected_text: null,
    rejected_reason: null,
    rejected_confidence: null,
    ocr_error: null,
    appearance_rejected: [],
    signal_blocked: false,
    signal_pixel_count: 400,
    signal_pixel_counts: [400, 30, 0],
    signal_diagnostics: {
      union: 400,
      variants: [],
      excluded: 0,
      total: 1000,
      floor: 500,
      ceilings: [null, null, null],
      verdict: { kind: "no_variant" },
    },
  };
  const view = renderInspector({ editor, section: "color" });
  await fireEvent.click(view.getByRole("button", { name: "Dodaj wariant" }));
  const cfg = editor.activeRoiPreset!.signal_detection!;
  expect(cfg.variants![1].terms.map((t) => t.signals)).toEqual([[0], [2]]);
  // Each term has its own floor, so a colour row shows its count without a verdict.
  expect(view.getByTitle("400 px")).toHaveTextContent("400 px (40%)");
});

test("the mask shows each setting once and names the folded options in use", async () => {
  withFrame();
  editor.toggleSignalDetection(0);
  editor.addSignal(0);
  editor.addSignal(0);
  const view = renderInspector({ editor, section: "color" });
  const mask = view.getByRole("switch", { name: "Maska kolorów" }).closest("section")!;
  const panel = within(mask);
  const controls = ["button", "switch", "slider", "spinbutton", "combobox"].flatMap((role) =>
    panel.queryAllByRole(role),
  );
  expect(controls.length).toBeLessThanOrEqual(20);
  const options = view.getByRole("button", { name: /^Więcej opcji/ });
  expect(options).toHaveTextContent(/^Więcej opcji$/);
  const excluded = view.getByRole("button", { name: /^Kolory wykluczone/ });
  expect(excluded).not.toHaveTextContent("W użyciu");

  editor.addExcludedColor(0);
  editor.updateSignalConfig(0, (cfg) => ({
    ...cfg,
    combinator: "all",
    signals: [
      {
        color: [255, 0, 0],
        tolerance: 80,
        hsv: { hue: 10, saturation: 60, value: 70 },
        max_ratio: 0.3,
      },
      {
        color: [0, 0, 0],
        tolerance: 9,
        tolerance_rgb: [9, 9, 9],
        outline: { color: null, tolerance: 0, min_contrast: 80, radius: 1 },
      },
    ],
  }));
  await tick();
  expect(excluded).toHaveTextContent(/W użyciu: \d+\/\d+\/\d+/);
  expect(options).toHaveTextContent("Więcej opcji: HSV, maksimum");
  // Its sliders are among the options, so those open by themselves.
  expect(options).toHaveAttribute("aria-expanded", "true");
  expect(view.getByLabelText("Tolerancja odcienia koloru 1")).toBeInTheDocument();
  await fireEvent.click(view.getByRole("button", { name: /^Kolor 2:/ }));
  expect(view.getByRole("button", { name: /^Więcej opcji/ })).toHaveTextContent(
    "Więcej opcji: R/G/B, obrys",
  );
});

test("a colour is sampled into the mask in one step and selected", async () => {
  withFrame();
  editor.toggleSignalDetection(0);
  editor.addSignal(0);
  const view = renderInspector({ editor, section: "color" });
  const add = view.getByRole("button", { name: "Pobierz kolor ze zrzutu" });
  await fireEvent.click(add);
  expect(editor.signalSampling).toMatchObject({ list: "signal", append: true, label: "Kolor 2" });
  expect(view.getByText(/Kliknij wybrany kolor na zrzucie/)).toBeInTheDocument();
  await fireEvent.click(view.getByRole("button", { name: "Anuluj pobieranie" }));
  expect(editor.activeRoi?.signal_detection?.signals).toHaveLength(1);

  await fireEvent.click(view.getByRole("button", { name: "Pobierz kolor ze zrzutu" }));
  editor.applySignalSample(editor.signalSampling!.token, [12, 34, 56]);
  await tick();
  expect(view.getByRole("button", { name: "Kolor 2: 12/34/56" })).toHaveAttribute(
    "aria-pressed",
    "true",
  );
  await fireEvent.click(view.getByRole("button", { name: "Kolor 1: 255/255/255" }));
  expect(view.getByRole("slider", { name: "Suwak — Tolerancja koloru 1" })).toBeInTheDocument();
  // Removing a colour above the selected one keeps the selection on it.
  await fireEvent.click(view.getByRole("button", { name: "Kolor 2: 12/34/56" }));
  await fireEvent.click(view.getByRole("button", { name: "Usuń: Kolor 1" }));
  expect(view.getByRole("button", { name: "Kolor 1: 12/34/56" })).toHaveAttribute(
    "aria-pressed",
    "true",
  );
});

test("closing the exclusions or opening another colour cancels a sample started there", async () => {
  withFrame();
  editor.toggleSignalDetection(0);
  const view = renderInspector({ editor, section: "color" });
  await openExcluded(view);
  await fireEvent.click(view.getByRole("button", { name: "Pobierz kolor do wykluczenia" }));
  expect(editor.signalSampling).toMatchObject({ list: "signal_exclude", append: true });
  await openExcluded(view);
  expect(editor.signalSampling).toBeNull();
  await fireEvent.click(view.getByRole("button", { name: "Pobierz kolor ze zrzutu" }));
  await openExcluded(view);
  await openExcluded(view);
  expect(editor.signalSampling).toMatchObject({ list: "signal" });

  editor.cancelSignalSampling();
  editor.addSignal(0);
  editor.addSignal(0);
  await tick();
  const resample = () =>
    fireEvent.click(view.getByRole("button", { name: /^Pobierz ponownie ze zrzutu: Kolor \d/ }));
  await resample();
  expect(editor.signalSampling).toMatchObject({ list: "signal", signalIdx: 0 });
  await fireEvent.click(view.getByRole("button", { name: /^Kolor 2:/ }));
  expect(editor.signalSampling).toBeNull();
  // Correcting a colour keeps its place and settings.
  editor.updateSignalConfig(0, (cfg) => ({
    ...cfg,
    signals: cfg.signals!.map((s) => ({ ...s, max_ratio: 0.3 })),
  }));
  await tick();
  await resample();
  editor.applySignalSample(editor.signalSampling!.token, [12, 34, 56]);
  expect(editor.activeRoi?.signal_detection?.signals).toHaveLength(2);
  expect(editor.activeRoi?.signal_detection?.signals?.[1]).toMatchObject({
    color: [12, 34, 56],
    max_ratio: 0.3,
  });
});

test("advanced settings remember their state and work without storage", async () => {
  editor.toggleSignalDetection(0);
  const first = renderInspector({ editor, section: "color" });
  await openExcluded(first);
  first.unmount();
  const second = renderInspector({ editor, section: "color" });
  expect(second.getByRole("button", { name: /^Kolory wykluczone/ })).toHaveAttribute(
    "aria-expanded",
    "true",
  );
  second.unmount();

  const blocked = () => {
    throw new Error("storage blocked");
  };
  vi.spyOn(Storage.prototype, "getItem").mockImplementation(blocked);
  vi.spyOn(Storage.prototype, "setItem").mockImplementation(blocked);
  const third = renderInspector({ editor, section: "color" });
  const toggle = third.getByRole("button", { name: /^Kolory wykluczone/ });
  expect(toggle).toHaveAttribute("aria-expanded", "false");
  await openExcluded(third);
  expect(toggle).toHaveAttribute("aria-expanded", "true");
});

test("anchoring a stretched area keeps its pixels on the screenshot and removes the warning", async () => {
  withFrame();
  editor.rois[0] = { ...editor.rois[0], geometry: { mode: "stretch" } };
  const view = renderInspector({ editor, section: "area" });
  const notice = view.getByTestId("stretch-notice");
  expect(notice).toHaveTextContent("Obszar rozciąga się z ekranem");
  const roi = editor.activeRoiPreset!;
  const before = mapSpecToFramePx(roi.rect, roi.geometry!, 1000, 500);

  await fireEvent.click(within(notice).getByRole("button", { name: "Zakotwicz na tym zrzucie" }));
  const anchored = editor.activeRoiPreset!;
  expect(anchored.geometry).toEqual({ mode: "anchored", reference: { width: 1000, height: 500 } });
  expect(mapSpecToFramePx(anchored.rect, anchored.geometry!, 1000, 500)).toEqual(before);
  expect(view.queryByTestId("stretch-notice")).toBeNull();
  // The click says what it did and offers the way back.
  const status = view.getByTestId("anchored-status");
  expect(status).toHaveTextContent("Zakotwiczono na zrzucie 1000×500");
  expect(status).toHaveTextContent("Ramka na tym zrzucie się nie przesunęła.");
  const undo = vi.spyOn(editor, "undo");
  await fireEvent.click(within(status).getByRole("button", { name: "Cofnij" }));
  expect(undo).toHaveBeenCalledOnce();
});

test("the interface scale choice writes ui_scale only for a fixed interface", async () => {
  withFrame();
  editor.rois[0] = {
    ...editor.rois[0],
    geometry: { mode: "anchored", reference: { width: 1000, height: 500 } },
  };
  const view = renderInspector({ editor, section: "area" });
  // A primary choice the test links to, so it is not folded away.
  const group = view.getByRole("group", { name: "Wielkość napisów przy innej rozdzielczości" });
  expect(within(group).getByRole("button", { name: "Rosną z rozdzielczością" })).toHaveAttribute(
    "aria-pressed",
    "true",
  );

  await fireEvent.click(within(group).getByRole("button", { name: "Zawsze tyle samo pikseli" }));
  expect(editor.activeRoiPreset!.geometry).toEqual({
    mode: "anchored",
    reference: { width: 1000, height: 500 },
    ui_scale: "fixed",
  });
  expect(view.getByText(/ramka zachowa 1000 × 150 px/)).toBeInTheDocument();
  // Redrawing the area on the screenshot keeps the author's choice.
  editor.updateRoiRect(0, { x: 0.1, y: 0.7, width: 0.8, height: 0.2 });
  expect(editor.activeRoiPreset!.geometry).toMatchObject({ ui_scale: "fixed" });

  await fireEvent.click(within(group).getByRole("button", { name: "Rosną z rozdzielczością" }));
  expect(editor.activeRoiPreset!.geometry).not.toHaveProperty("ui_scale");
});

test("a stretched area offers the interface scale only after anchoring", async () => {
  editor.rois[0] = { ...editor.rois[0], geometry: { mode: "stretch" } };
  const view = renderInspector({ editor, section: "area" });
  expect(view.queryByRole("group", { name: /Wielkość napisów/ })).toBeNull();
  expect(
    view.getByText("Wczytaj zrzut i zakotwicz na nim obszar, aby to ustawić."),
  ).toBeInTheDocument();
  // No screenshot, so no warning either: there is nothing to anchor to.
  expect(view.queryByTestId("stretch-notice")).toBeNull();
});

test("the reference note says how pixels follow resolution for each kind of area", async () => {
  withFrame();
  editor.toggleSignalDetection(0);
  editor.addSignal(0);
  editor.rois[0] = {
    ...editor.rois[0],
    geometry: { mode: "anchored", reference: { width: 1000, height: 500 } },
  };
  const view = renderInspector({ editor, section: "color" });
  const note = () => view.getAllByTestId("px-reference-note")[0];
  expect(note()).toHaveTextContent("progi skalują się razem z obszarem");
  editor.setRoiUiScale(0, "fixed");
  await tick();
  expect(note()).toHaveTextContent("progi są takie same w każdej rozdzielczości");
  editor.rois[0] = { ...editor.rois[0], geometry: { mode: "stretch" } };
  await tick();
  expect(note()).toHaveTextContent("szerokość i wysokość zmieniają się osobno");
});
