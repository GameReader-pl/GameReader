import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { fireEvent, render, waitFor } from "@testing-library/svelte";
import { tick } from "svelte";
import Audio from "#lib/components/pack-builder/step-audio.svelte";
import { PackWizardState } from "#lib/components/pack-builder/wizard-state.svelte.ts";
import { commands } from "#lib/bindings.ts";
import { open } from "@tauri-apps/plugin-dialog";
import { getCurrentWebview } from "@tauri-apps/api/webview";
vi.mock("@tauri-apps/plugin-dialog");
vi.mock("@tauri-apps/api/webview", () => ({ getCurrentWebview: vi.fn() }));
vi.mock("@tauri-apps/api/path", () => ({
  join: vi.fn(async (...parts: string[]) => parts.join("/")),
}));
const listen = vi.fn();
beforeEach(() => {
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      disconnect() {}
      unobserve() {}
    },
  );
  listen.mockResolvedValue(vi.fn());
  vi.mocked(getCurrentWebview).mockReturnValue({ onDragDropEvent: listen } as never);
});
afterEach(() => vi.unstubAllGlobals());
function setup() {
  const wizard = new PackWizardState();
  wizard.folderPath = "C:/pack";
  const stop = vi.spyOn(commands, "stopPackPreview").mockResolvedValue(null);
  const scan = vi.spyOn(wizard, "scanSources").mockResolvedValue(null);
  const transcode = vi.spyOn(wizard, "transcodeSources").mockResolvedValue(null);
  const preview = vi.spyOn(commands, "previewPackClip").mockResolvedValue(null);
  const remove = vi.spyOn(wizard, "removeClip").mockResolvedValue();
  return { wizard, stop, scan, transcode, preview, remove };
}
test("audio selection scans file and folder sources without starting conversion", async () => {
  const { wizard, scan, transcode } = setup();
  const view = render(Audio, { wizard });
  expect(view.getByText("Najpierw dodaj napisy w poprzednim kroku.")).toBeInTheDocument();
  vi.mocked(open).mockResolvedValueOnce(["a.wav", "b.wav"]).mockResolvedValueOnce("C:/audio");
  await fireEvent.click(view.getByRole("button", { name: "Pliki" }));
  expect(scan).toHaveBeenCalledWith(["a.wav", "b.wav"]);
  await fireEvent.click(view.getByRole("button", { name: "Folder" }));
  expect(scan).toHaveBeenCalledWith(["C:/audio"]);
  expect(transcode).not.toHaveBeenCalled();
  listen.mock.calls[0][0]({ payload: { type: "enter" } });
  listen.mock.calls[0][0]({ payload: { type: "leave" } });
  listen.mock.calls[0][0]({ payload: { type: "drop", paths: ["dropped.wav"] } });
  expect(scan).toHaveBeenLastCalledWith(["dropped.wav"]);
});
test("audio scan results require explicit conversion and unmatched clips can be mapped manually", async () => {
  const { wizard, transcode } = setup();
  wizard.pendingPaths = ["C:/audio"];
  wizard.scanSummary = {
    preview: [],
    problems: [],
    opus_count: 0,
    overwrite_count: 0,
    fingerprint: "scan",
    trim_silence: true,
    scanned: 3,
    matched: 2,
    to_transcode: 1,
    already_current: 1,
    unmatched_total: 1,
    unmatched_sample: [],
  };
  wizard.unmatched = [{ source: "odd.wav", filename: "odd.wav", id: "" }];
  wizard.unmatchedTotal = 1;
  wizard.subtitles = [{ id: "subtitle-one", text: "First" }];
  const importClips = vi
    .spyOn(wizard, "importClips")
    .mockResolvedValue([{ id: "subtitle-one", ok: true, error: null }]);
  const view = render(Audio, { wizard });
  await fireEvent.click(view.getByRole("button", { name: "Importuj audio · 1" }));
  expect(transcode).toHaveBeenCalledWith(["C:/audio"]);
  await fireEvent.click(view.getByRole("button", { name: "1 bez dopasowania" }));
  await fireEvent.click(view.getByRole("button", { name: "Importuj" }));
  expect(importClips).not.toHaveBeenCalled();
  await fireEvent.input(view.getByRole("textbox"), { target: { value: " subtitle-one " } });
  await fireEvent.click(view.getByRole("button", { name: "Importuj" }));
  await waitFor(() => expect(wizard.unmatched).toEqual([]));
  expect(importClips).toHaveBeenCalledWith([
    { source: "odd.wav", id: "subtitle-one", trim_silence: true },
  ]);
  expect(wizard.scanSummary).toBeNull();
});
test("clip playback, deletion and progress remain visible for populated subtitle lists", async () => {
  const { wizard, preview, stop, remove } = setup();
  wizard.subtitles = [
    { id: "one", text: "Hello" },
    { id: "two", text: "Missing" },
  ];
  wizard.clipIds = new Set(["one"]);
  const view = render(Audio, { wizard });
  expect(view.getByText("Hello")).toBeInTheDocument();
  await fireEvent.click(view.getByRole("button", { name: "Odtwórz" }));
  expect(preview).toHaveBeenCalledWith("C:/pack", "one");
  expect(wizard.previewingId).toBe("one");
  // A clip that reaches its end is reported by the backend and clears the
  // wizard's preview state, which must put the play glyph back on the row.
  wizard.previewingId = null;
  await tick();
  expect(view.getByRole("button", { name: "Odtwórz" })).toBeInTheDocument();
  expect(view.queryByRole("button", { name: "Zatrzymaj" })).toBeNull();
  await fireEvent.click(view.getByRole("button", { name: "Odtwórz" }));
  await fireEvent.click(view.getByRole("button", { name: "Zatrzymaj" }));
  expect(stop).toHaveBeenCalledOnce();
  expect(wizard.previewingId).toBeNull();
  await fireEvent.click(view.getByRole("button", { name: "Usuń klip one" }));
  // Clip deletion is destructive and now asks first.
  await fireEvent.click(view.getByRole("button", { name: "Usuń klip" }));
  expect(remove).toHaveBeenCalledWith("one");
  wizard.scanning = true;
  wizard.scanProgress = { scanned: 5, matched: 2 };
  await tick();
  expect(view.getByRole("progressbar")).toBeInTheDocument();
  wizard.scanning = false;
  wizard.transcodeProgress = { done: 2, total: 4 };
  await tick();
  expect(view.getByRole("progressbar")).toHaveAttribute("aria-valuenow", "50");
  wizard.audioError = "Decode failed";
  await tick();
  expect(view.getByRole("alert")).toHaveTextContent("Decode failed");
  view.unmount();
  const unlisten = await listen.mock.results[0].value;
  expect(unlisten).toHaveBeenCalledOnce();
});

test("audio completion shows failures, backup location and timings, including no work remaining", async () => {
  const { wizard, scan } = setup();
  const view = render(Audio, { wizard });
  vi.mocked(open)
    .mockResolvedValueOnce(null)
    .mockResolvedValueOnce("single.wav")
    .mockResolvedValueOnce(null);
  await fireEvent.click(view.getByRole("button", { name: "Pliki" }));
  expect(scan).not.toHaveBeenCalled();
  await fireEvent.click(view.getByRole("button", { name: "Pliki" }));
  expect(scan).toHaveBeenCalledWith(["single.wav"]);
  await fireEvent.click(view.getByRole("button", { name: "Folder" }));
  expect(scan).toHaveBeenCalledOnce();
  const drag = listen.mock.calls[0][0];
  for (const type of ["enter", "over", "leave"]) {
    drag({ payload: { type } });
    await tick();
  }
  drag({ payload: { type: "drop", paths: [] } });
  expect(scan).toHaveBeenCalledOnce();
  wizard.scanSummary = {
    preview: [],
    problems: [],
    opus_count: 0,
    overwrite_count: 0,
    fingerprint: "scan",
    trim_silence: true,
    scanned: 3,
    matched: 2,
    to_transcode: 0,
    already_current: 0,
    unmatched_total: 5,
    unmatched_sample: [],
  };
  wizard.lastTranscode = {
    scan: wizard.scanSummary,
    transcoded_ok: 2,
    transcoded_failed: 1,
    failures: [],
    timings: null,
    backup_dir: "audio.backup",
  };
  wizard.transcodeTimings = { files_processed: 3, first_thousand_files_secs: null, total_secs: 6 };
  wizard.unmatched = [{ source: "odd.wav", filename: "odd.wav", id: "" }];
  wizard.unmatchedTotal = 5;
  await tick();
  expect(view.getByRole("button", { name: "Audio jest aktualne" })).toBeDisabled();
  expect(view.getByText("audio.backup")).toBeInTheDocument();
  expect(view.getByText(/1 błąd\b/)).toBeInTheDocument();
  expect(view.getByText(/6.0 s \(2.000 s\/plik\)/)).toBeInTheDocument();
  await fireEvent.click(view.getByRole("button", { name: "5 bez dopasowania" }));
  expect(view.getByText(/pokazano pierwszych 1/)).toBeInTheDocument();
  wizard.lastTranscode = { ...wizard.lastTranscode, transcoded_failed: 0, backup_dir: null };
  wizard.transcodeTimings = {
    files_processed: 0,
    first_thousand_files_secs: null,
    total_secs: null,
  };
  await tick();
  expect(view.queryByText(/s\/plik/)).toBeNull();
  expect(view.queryByText("audio.backup")).toBeNull();
  wizard.scanning = true;
  wizard.scanProgress = null;
  await tick();
  expect(view.getByText("Skanowanie…")).toBeInTheDocument();
  wizard.scanning = false;
  wizard.transcodeProgress = { done: 0, total: 0 };
  await tick();
  expect(view.getByText("Import audio: 0 / 0")).toBeInTheDocument();
  wizard.subtitles = [{ id: "one", text: "Hello" }];
  await tick();
  await fireEvent.click(view.getByRole("button", { name: /Klipy w paczce/ }));
  await fireEvent.change(view.getByRole("combobox"), { target: { value: "pl" } });
  expect(view.queryByText("Hello")).toBeNull();
});

test("an unreadable clip list says so instead of painting every row as missing", async () => {
  const { wizard } = setup();
  wizard.subtitles = [
    { id: "one", text: "Hello" },
    { id: "two", text: "Bye" },
  ];
  wizard.clipIds = new Set();
  wizard.clipsReadFailed = true;
  const view = render(Audio, { wizard });
  // `clipIds` is empty because the read failed, not because the pack is empty:
  // rendering the list would claim both clips are missing.
  expect(view.getByText("Nie udało się odczytać klipów z voicepacka")).toBeInTheDocument();
  expect(view.queryByText("Hello")).toBeNull();
  expect(view.queryByRole("button", { name: /Brakujące/ })).toBeNull();
  const reload = vi.spyOn(wizard, "loadClips").mockResolvedValue();
  await fireEvent.click(view.getByRole("button", { name: "Spróbuj ponownie" }));
  expect(reload).toHaveBeenCalledOnce();
});

test("jump control scrolls the clip list to the requested line", async () => {
  const { wizard } = setup();
  wizard.subtitles = Array.from({ length: 200 }, (_, i) => ({
    id: `sub_${i + 1}`,
    text: `line ${i + 1}`,
  }));
  const view = render(Audio, { wizard });
  const input = view.getByLabelText("Idź do linii");
  await fireEvent.input(input, { target: { value: "180" } });
  await fireEvent.keyDown(input, { key: "Enter" });
  const viewport = view.container.querySelector(".overflow-y-auto") as HTMLElement;
  expect(viewport).not.toBeNull();
  expect(viewport.scrollTop).toBe(179 * 46);
  await fireEvent.scroll(viewport);
  expect(view.getByText("sub_180")).toBeInTheDocument();
});

test("silence defaults and pairing choices remain reviewable before any import", async () => {
  const { wizard, scan, transcode } = setup();
  wizard.pendingPaths = ["C:/sources"];
  const view = render(Audio, { wizard });
  expect(view.getAllByRole("switch")).toHaveLength(1);
  expect(view.getByRole("switch", { name: "Usuń ciszę" })).toBeChecked();
  expect(view.getByRole("radio", { name: "Po identyfikatorze" })).toBeChecked();
  await fireEvent.click(view.getByRole("radio", { name: "Po kolejności" }));
  expect(view.getByRole("radio", { name: "Po kolejności" })).toBeChecked();
  expect(wizard.audioOptions.mapping).toBe("order");
  expect(scan).toHaveBeenCalledWith(["C:/sources"]);
  await fireEvent.click(view.getByRole("switch", { name: "Usuń ciszę" }));
  expect(wizard.audioOptions.trim_silence).toBe(false);
  expect(transcode).not.toHaveBeenCalled();
  wizard.scanning = true;
  await tick();
  expect(view.getByRole("switch", { name: "Usuń ciszę" })).toBeDisabled();
  listen.mock.calls[0][0]({ payload: { type: "drop", paths: ["other.wav"] } });
  expect(scan).not.toHaveBeenCalledWith(["other.wav"]);
});

test("each pairing mode explains how sources and subtitles are matched", async () => {
  const { wizard } = setup();
  const view = render(Audio, { wizard });
  // The selected mode's explanation says what a filename must be and that
  // order is irrelevant; switching modes swaps the explanation.
  expect(view.getByText(/bez rozszerzenia.*ID napisu/)).toBeInTheDocument();
  expect(view.queryByText(/naturalnym posortowaniu nazw/)).toBeNull();
  await fireEvent.click(view.getByRole("radio", { name: "Po kolejności" }));
  expect(view.getByText(/naturalnym posortowaniu nazw/)).toBeInTheDocument();
  expect(view.getByText(/Liczba nagrań musi być równa liczbie napisów/)).toBeInTheDocument();
  expect(view.queryByText(/bez rozszerzenia/)).toBeNull();
});

test("ambiguous mappings block import while showing the source, ID and subtitle", async () => {
  const { wizard, transcode } = setup();
  wizard.scanSummary = {
    scanned: 2,
    matched: 1,
    to_transcode: 1,
    already_current: 0,
    unmatched_total: 1,
    unmatched_sample: [],
    opus_count: 0,
    overwrite_count: 0,
    fingerprint: "scan",
    trim_silence: true,
    problems: ["Liczba plików nie odpowiada liczbie napisów."],
    preview: [
      {
        source: "C:/audio/output1 (1).wav",
        id: "hello",
        text: "Dzień dobry",
        trim_silence: true,
        replaces_existing: false,
      },
    ],
  };
  const view = render(Audio, { wizard });
  expect(view.getByRole("alert")).toHaveTextContent("Liczba plików");
  expect(view.getByText("output1 (1).wav")).toBeInTheDocument();
  expect(view.getByText("Dzień dobry")).toBeInTheDocument();
  expect(view.getByRole("button", { name: "Importuj audio · 1" })).toBeDisabled();
  expect(transcode).not.toHaveBeenCalled();
});

test("one silence checkbox follows the resolved batch default and keeps it after import", async () => {
  const { wizard } = setup();
  wizard.applyScan({
    scanned: 1,
    matched: 1,
    to_transcode: 1,
    already_current: 0,
    unmatched_total: 0,
    unmatched_sample: [],
    preview: [],
    problems: [],
    opus_count: 1,
    overwrite_count: 0,
    fingerprint: "opus",
    trim_silence: false,
  });
  const view = render(Audio, { wizard });
  expect(view.getByRole("switch", { name: "Usuń ciszę" })).not.toBeChecked();
  wizard.scanSummary = null;
  await tick();
  expect(view.getByRole("switch", { name: "Usuń ciszę" })).not.toBeChecked();
  await fireEvent.click(view.getByRole("switch", { name: "Usuń ciszę" }));
  expect(wizard.audioOptions.trim_silence).toBe(true);
});

test("ticking silence over an already-imported pack runs the plan instead of skipping it", async () => {
  const { wizard, transcode } = setup();
  wizard.folderPath = "C:/pack";
  wizard.clipIds = new Set(["one", "two"]);
  wizard.subtitles = [
    { id: "one", text: "First" },
    { id: "two", text: "Second" },
  ];
  // The pack's own audio/ folder is the source, so the step resolves it through
  // the `path` plugin instead of guessing a separator. The plugin is stubbed
  // at the top of this file because it is a Tauri `invoke` bridge that jsdom
  // cannot serve.
  const rep = vi.spyOn(wizard, "reprocessPackClips").mockResolvedValue(null);
  const view = render(Audio, { wizard });

  // The box starts unchecked: a pack's clips are always Opus, and silence
  // processing is off for an Opus-only batch.
  const box = view.getByRole("switch", { name: "Usuń ciszę" });
  expect(box).not.toBeChecked();
  await fireEvent.click(box);
  await waitFor(() => expect(rep).toHaveBeenCalledWith("C:/pack/audio"));

  // With a reviewed plan in hand, leaving the stage forward performs it.
  wizard.scanSummary = {
    scanned: 2,
    matched: 2,
    to_transcode: 2,
    already_current: 0,
    unmatched_total: 0,
    unmatched_sample: [],
    preview: [],
    problems: [],
    opus_count: 2,
    overwrite_count: 2,
    fingerprint: "reprocess",
    trim_silence: true,
  };
  wizard.pendingPaths = ["C:/pack/audio"];
  wizard.reprocessingPack = true;
  await tick();
  await fireEvent.click(view.getByRole("button", { name: "Przetwórz klipy · 2" }));
  expect(transcode).toHaveBeenCalledWith(["C:/pack/audio"]);
});

test("audio workspace filters missing clips and searches IDs or the selected language", async () => {
  const { wizard } = setup();
  wizard.subtitles = [
    { id: "greeting", text: "Hello", text_pl: "Dzień dobry" },
    { id: "reply", text: "Goodbye", text_pl: "Do widzenia" },
  ];
  wizard.clipIds = new Set(["greeting", "orphan"]);
  const view = render(Audio, { wizard });
  const missing = view.getByRole("button", { name: "Brakujące 1" });
  await fireEvent.click(missing);
  expect(missing).toHaveAttribute("aria-pressed", "true");
  expect(view.queryByText("Hello")).toBeNull();
  expect(view.getByText("Goodbye")).toBeInTheDocument();
  expect(view.queryByLabelText("Idź do linii")).toBeNull();
  const search = view.getByRole("searchbox", { name: "Szukaj nagrania" });
  await fireEvent.input(search, { target: { value: "GREETING" } });
  expect(view.getByText("Brak pasujących nagrań")).toBeInTheDocument();
  await fireEvent.click(view.getByRole("button", { name: "Wyczyść filtry" }));
  expect(view.getByLabelText("Idź do linii")).toBeInTheDocument();
  await fireEvent.change(view.getByRole("combobox"), { target: { value: "pl" } });
  await fireEvent.input(search, { target: { value: "DZIEŃ" } });
  expect(view.getByText("Dzień dobry")).toBeInTheDocument();
  expect(view.queryByText("Do widzenia")).toBeNull();
  await fireEvent.input(search, { target: { value: "reply" } });
  expect(view.getByText("Do widzenia")).toBeInTheDocument();
});
