<script lang="ts" generics="T extends string | number">
  type Option = { value: T; label: string; title?: string };

  type Props = {
    /** Visible caption before the chips. */
    caption: string;
    /** Accessible group name. */
    groupLabel: string;
    options: readonly Option[];
    value: T;
    onChange: (value: T) => void;
  };

  let { caption, groupLabel, options, value, onChange }: Props = $props();
</script>

<div class="flex flex-wrap items-center gap-1" role="group" aria-label={groupLabel}>
  <span class="text-foreground-muted w-20 shrink-0 text-xs">{caption}</span>
  {#each options as option (option.value)}
    <button
      type="button"
      class="focus-visible:ring-ring/60 min-h-6 rounded-md border px-2 py-0.5 text-xs outline-none transition-colors focus-visible:ring-2 {value ===
      option.value
        ? 'border-accent bg-accent-soft text-foreground'
        : 'border-border text-foreground-muted hover:text-foreground'}"
      aria-pressed={value === option.value}
      title={option.title}
      onclick={() => onChange(option.value)}
    >
      {option.label}
    </button>
  {/each}
</div>
