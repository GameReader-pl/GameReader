<script lang="ts">
  import ChevronRight from "@lucide/svelte/icons/chevron-right";
  import { SvelteSet } from "svelte/reactivity";
  import type { LogLine } from "#lib/bindings.ts";
  import { cn } from "#lib/utils.ts";
  import { fieldEntries, levelTone, shortTarget, timeOnly } from "./log-format";

  type Row = { key: string; line: LogLine };
  type Props = { rows: Row[] };

  let { rows }: Props = $props();

  const expanded = new SvelteSet<string>();

  function toggle(key: string) {
    if (expanded.has(key)) expanded.delete(key);
    else expanded.add(key);
  }
</script>

<ul class="flex flex-col" aria-label="Zdarzenia sesji">
  {#each rows as { key, line } (key)}
    {@const tone = levelTone(line.level)}
    {@const fields = fieldEntries(line.fields)}
    {@const open = expanded.has(key)}
    <li class="rounded-lg hover:bg-surface/40">
      <button
        type="button"
        class="grid w-full grid-cols-[6.5rem_4.5rem_minmax(0,1fr)_1rem] items-start gap-2 px-2 py-1.5 text-left"
        aria-expanded={fields.length > 0 ? open : undefined}
        disabled={fields.length === 0}
        onclick={() => toggle(key)}
      >
        <span
          class="text-foreground-muted pt-px font-mono text-[0.7rem] whitespace-nowrap tabular-nums"
        >
          {timeOnly(line.ts)}
        </span>
        <span class={cn("flex items-center gap-1.5 text-[0.7rem] font-medium", tone.text)}>
          <span class={cn("size-1.5 shrink-0 rounded-full", tone.dot)} aria-hidden="true"></span>
          {tone.label}
        </span>
        <span class="min-w-0">
          <span class="text-foreground block text-xs break-words">{line.message}</span>
          <span class="text-foreground-subtle block truncate font-mono text-[0.65rem]"
            >{shortTarget(line.target)}</span
          >
        </span>
        {#if fields.length > 0}
          <ChevronRight
            class={cn(
              "text-foreground-muted mt-0.5 size-3.5 transition-transform",
              open && "rotate-90",
            )}
          />
        {/if}
      </button>
      {#if open}
        <dl
          class="border-border mx-2 mb-2 grid grid-cols-[minmax(6rem,max-content)_minmax(0,1fr)] gap-x-3 gap-y-0.5 rounded-md border bg-surface/40 px-3 py-2 font-mono text-[0.7rem]"
        >
          {#each fields as [name, value] (name)}
            <dt class="text-foreground-subtle">{name}</dt>
            <dd class="text-foreground break-all">{value}</dd>
          {/each}
        </dl>
      {/if}
    </li>
  {/each}
</ul>
