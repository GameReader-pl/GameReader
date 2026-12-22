<script lang="ts">
  import { cn } from "$lib/utils.js";

  type PackFact = {
    label: string;
    value: string;
    /** Identifiers, sizes and versions read best in mono. */
    mono?: boolean;
  };

  type Props = { facts: PackFact[]; class?: string };
  let { facts, class: className = "" }: Props = $props();
</script>

<!--
  A voicepack's facts as a grid of small label / large value pairs, the way a
  launcher's game page lists them: no table rules, values never truncated (long
  ones wrap), readable at a glance.
-->
<dl class={cn("grid grid-cols-3 gap-x-4 gap-y-4", className)}>
  {#each facts as fact (fact.label)}
    <div class="flex min-w-0 flex-col gap-1">
      <dt class="text-foreground-subtle text-xs font-medium">{fact.label}</dt>
      <dd
        class={cn(
          "text-foreground text-sm font-semibold wrap-anywhere",
          fact.mono && "font-mono font-medium",
        )}
      >
        {fact.value}
      </dd>
    </div>
  {/each}
</dl>
