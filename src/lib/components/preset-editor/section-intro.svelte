<script lang="ts">
  import { Switch } from "#lib/components/ui/switch/index.ts";
  import HelpHint from "./help-hint.svelte";
  import type { SectionHelp } from "./section-help";

  type Props = { help: SectionHelp; checked: boolean; onToggle: () => void };
  let { help, checked, onToggle }: Props = $props();
</script>

<header class="grid gap-1.5">
  <div class="flex items-center justify-between gap-2">
    <div class="flex items-center gap-1.5">
      <h3 class="text-[0.8125rem] font-semibold">{help.title}</h3>
      <HelpHint topic={help.title} text={checked ? `${help.what} ${help.details}` : help.details} />
    </div>
    <Switch {checked} aria-label={help.title} onCheckedChange={() => onToggle()} />
  </div>
  <!-- Once it is on, the controls need the room; the `?` still explains it. -->
  {#if !checked}
    <p class="text-foreground-muted text-xs leading-snug">{help.what} {help.when}</p>
  {/if}
</header>
