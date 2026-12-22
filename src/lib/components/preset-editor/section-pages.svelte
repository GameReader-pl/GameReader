<script lang="ts">
  import ShieldCheck from "@lucide/svelte/icons/shield-check";
  import Scan from "@lucide/svelte/icons/scan";
  import ImageIcon from "@lucide/svelte/icons/image";
  import Palette from "@lucide/svelte/icons/palette";
  import Funnel from "@lucide/svelte/icons/funnel";
  import MessageSquareText from "@lucide/svelte/icons/message-square-text";
  import { EDITOR_SECTIONS, sectionSummary, type SectionId } from "./editor-sections";
  import type { PresetEditorState } from "./preset-editor-state.svelte";
  import type { FrameOutcome } from "./frame-outcome";
  import ScanText from "@lucide/svelte/icons/scan-text";

  type Props = {
    editor: PresetEditorState;
    section: SectionId;
    /** The section a repair points at: its summary is the problem. */
    problem: { section: SectionId; label: string } | null;
    tally: { ok: number; problem: number };
    onSection: (section: SectionId) => void;
    onTest: () => void;
    /** The test page is open in place of the settings. */
    testing?: boolean;
    /** The read page is open in place of the settings. */
    reading?: boolean;
    verdict?: FrameOutcome | null;
    canRead?: boolean;
    onRead?: () => void;
  };
  let {
    editor,
    section,
    problem,
    tally,
    onSection,
    onTest,
    testing = false,
    reading = false,
    verdict = null,
    canRead = false,
    onRead,
  }: Props = $props();

  const ICONS = {
    area: Scan,
    image: ImageIcon,
    color: Palette,
    filters: Funnel,
    dialogue: MessageSquareText,
  } satisfies Record<SectionId, unknown>;
</script>

<!-- One page of settings at a time, as pages of a video editor. -->
<nav
  class="border-border flex shrink-0 items-stretch overflow-x-auto border-t bg-[var(--chrome)]"
  aria-label="Etapy ustawień"
>
  <div class="mx-auto flex items-stretch">
    {#each EDITOR_SECTIONS as entry (entry.id)}
      {@const on = !testing && !reading && section === entry.id}
      {@const flagged = problem?.section === entry.id}
      {@const summary = sectionSummary(editor, entry.id)}
      {@const Icon = ICONS[entry.id]}
      <button
        type="button"
        class="hover:bg-surface/40 grid min-w-0 grid-cols-[auto_minmax(0,1fr)] items-center gap-x-2.5 border-t-2 px-4 py-1.5 text-left transition-colors duration-(--duration-fast) {on
          ? 'border-t-accent text-foreground'
          : 'text-foreground-muted border-t-transparent'}"
        aria-pressed={on}
        data-section={entry.id}
        onclick={() => onSection(entry.id)}
      >
        <Icon class="row-span-2 size-4 {on ? 'text-accent-ink' : ''}" aria-hidden="true" />
        <span class="text-[0.8125rem] font-medium">{entry.label}</span>
        <span
          class="max-w-[11rem] truncate text-[0.6875rem] {flagged
            ? 'text-warning'
            : 'text-foreground-subtle'}"
          >{flagged
            ? problem?.label
            : (summary ?? (entry.id === "area" ? "do ustawienia" : "wyłączone"))}</span
        >
      </button>
    {/each}
    <span class="bg-border mx-1 my-2 w-px" aria-hidden="true"></span>
    {#if canRead}
      <button
        type="button"
        class="hover:bg-surface/40 grid grid-cols-[auto_auto] items-center gap-x-2.5 border-t-2 px-4 py-1.5 text-left {reading
          ? 'border-t-accent text-foreground'
          : 'text-foreground-muted border-t-transparent'}"
        aria-label="Odczyt"
        aria-pressed={reading}
        onclick={() => onRead?.()}
      >
        <ScanText class="row-span-2 size-4 {reading ? 'text-accent-ink' : ''}" aria-hidden="true" />
        <span class="text-[0.8125rem] font-medium">Odczyt</span>
        <span
          class="max-w-[11rem] truncate text-[0.6875rem] {verdict?.tone === 'problem'
            ? 'text-destructive'
            : verdict?.tone === 'ok'
              ? 'text-success'
              : 'text-foreground-subtle'}"
          data-testid="read-summary">{verdict?.text ?? "co widzi aplikacja"}</span
        >
      </button>
    {/if}
    <button
      type="button"
      class="hover:bg-surface/40 grid grid-cols-[auto_auto] items-center gap-x-2.5 border-t-2 px-4 py-1.5 text-left {testing
        ? 'border-t-accent text-foreground'
        : 'text-foreground-muted border-t-transparent'}"
      aria-label="Test zrzutów"
      aria-pressed={testing}
      onclick={onTest}
    >
      <ShieldCheck class="row-span-2 size-4" aria-hidden="true" />
      <span class="text-[0.8125rem] font-medium">Test zrzutów</span>
      <span class="text-[0.6875rem] tabular-nums" data-testid="test-tally">
        {#if editor.verifyStale}
          do powtórzenia
        {:else if tally.problem > 0}
          <span class="text-warning">{tally.problem} z problemem</span>
        {:else if tally.ok > 0}
          <span class="text-success">{tally.ok} bez problemu</span>
        {:else}
          nie uruchomiony
        {/if}
      </span>
    </button>
  </div>
</nav>
