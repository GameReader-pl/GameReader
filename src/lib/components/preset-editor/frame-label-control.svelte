<script lang="ts">
  import type { FrameLabel } from "./preset-editor-state.svelte";

  type Props = {
    frameName: string;
    label: FrameLabel | undefined;
    onLabel: (label: FrameLabel | null) => void;
  };
  let { frameName, label, onLabel }: Props = $props();

  const OPTIONS: { value: FrameLabel; text: string }[] = [
    { value: "text", text: "Widać napis" },
    { value: "no_text", text: "Bez napisu" },
  ];
</script>

<div
  class="border-border inline-flex w-fit overflow-hidden rounded-md border text-xs"
  role="group"
  aria-label="Czy widać napis: {frameName}"
>
  {#each OPTIONS as option (option.value)}
    <button
      type="button"
      class="focus-visible:ring-ring min-h-6 px-2 outline-none transition-colors focus-visible:ring-2 focus-visible:ring-inset {label ===
      option.value
        ? 'bg-accent-soft text-foreground font-medium'
        : 'text-foreground-muted hover:bg-surface hover:text-foreground'}"
      aria-pressed={label === option.value}
      onclick={() => onLabel(label === option.value ? null : option.value)}>{option.text}</button
    >
  {/each}
</div>
