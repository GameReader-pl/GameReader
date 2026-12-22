<script lang="ts">
  import type { Component, Snippet } from "svelte";
  import { cn } from "#lib/utils.ts";

  type Item = {
    href: string;
    label: string;
    icon?: Component;
    hint?: string;
  };

  type Props = {
    title: string;
    items: Item[];
    currentPath: string;
    class?: string;
    /** Right-aligned control in the title row (for example a back button). */
    action?: Snippet;
  };

  let { title, items, currentPath, class: className = "", action }: Props = $props();
</script>

<!--
  Vertical section navigation, the launcher's settings pattern: a quiet list on
  a panel beside the content, the current entry marked by fill and a rule.
-->
<nav
  class={cn(
    "scrollbar-thin flex w-(--player-sidebar-width) shrink-0 flex-col gap-0.5 overflow-y-auto border-r border-border bg-card p-2",
    className,
  )}
  aria-label={`Nawigacja: ${title}`}
>
  <div class="flex items-center justify-between gap-2 pb-1">
    <h2 class="text-foreground-subtle truncate px-3 pt-2 pb-2 text-xs font-semibold">{title}</h2>
    {@render action?.()}
  </div>
  <ul class="flex flex-col gap-0.5">
    {#each items as item (item.href)}
      {@const active = currentPath === item.href}
      <li>
        <a
          href={item.href}
          aria-current={active ? "page" : undefined}
          data-tooltip={item.hint ?? item.label}
          class={cn(
            "text-ui-label relative flex items-center gap-2.5 rounded px-3 py-2 font-medium transition-colors duration-150",
            active
              ? "bg-surface text-foreground"
              : "text-foreground-muted hover:bg-surface/60 hover:text-foreground",
          )}
        >
          {#if active}
            <span
              class="bg-foreground absolute inset-y-2 left-0 w-0.5 rounded-full"
              aria-hidden="true"
            ></span>
          {/if}
          {#if item.icon}
            {@const Icon = item.icon}
            <Icon class="size-4 opacity-80" aria-hidden="true" />
          {/if}
          <span>{item.label}</span>
        </a>
      </li>
    {/each}
  </ul>
</nav>
