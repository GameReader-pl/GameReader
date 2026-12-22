<script lang="ts">
  import type { Snippet } from "svelte";
  import type { EditorSection } from "./editor-sections";
  import SectionGuide from "./section-guide.svelte";

  type Props = {
    section: EditorSection;
    /** What is set, or `null`: then the header says when the section helps. */
    summary: string | null;
    /** A repair or the author pointed at this section. */
    focused: boolean;
    onFocus: () => void;
    children: Snippet;
  };
  let { section, summary, focused, onFocus, children }: Props = $props();

  const id = $props.id();
</script>

<section
  class="border-border flex min-h-0 min-w-0 flex-col border-r last:border-r-0"
  aria-labelledby="{id}-label"
  data-section-column={section.id}
>
  <h2 class="shrink-0">
    <button
      type="button"
      class="border-border hover:bg-surface/50 focus-visible:ring-ring grid min-h-12 w-full gap-0.5 border-t-2 border-b px-3 pt-2 pb-2 text-left outline-none transition-colors duration-(--duration-fast) focus-visible:ring-2 focus-visible:ring-inset {focused
        ? 'border-t-accent'
        : 'border-t-transparent'}"
      aria-pressed={focused}
      data-section={section.id}
      onclick={onFocus}
    >
      <span class="flex items-center gap-2">
        <!-- Lamp: filled once the section changes something, hollow while unused. -->
        <span
          class="size-2 shrink-0 rounded-full border {summary
            ? 'border-accent bg-accent'
            : 'border-border-strong'}"
          aria-hidden="true"
        ></span>
        <span id="{id}-label" class="text-[0.8125rem] font-semibold">{section.label}</span>
      </span>
      <span
        class="truncate pl-4 text-xs {summary ? 'text-foreground' : 'text-foreground-muted'}"
        title={summary ?? section.hint}>{summary ?? section.hint}</span
      >
    </button>
  </h2>
  <div
    class="grid min-h-0 min-w-0 flex-1 content-start gap-3 overflow-y-auto px-3 pt-3 pb-5 text-[0.8125rem] [&_.text-base]:text-sm [&_.text-sm]:text-[0.8125rem] [&_.text-sm]:leading-snug [&_p]:leading-snug"
    data-section-body
  >
    {#if focused}
      <SectionGuide tips={section.tips} />
    {/if}
    {@render children()}
  </div>
</section>
