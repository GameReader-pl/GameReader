<script lang="ts">
  import type { Component } from "svelte";
  import { cn } from "#lib/utils.ts";

  type Item = {
    href: string;
    label: string;
    icon?: Component;
    hint?: string;
  };

  type Props = {
    title?: string;
    items: Item[];
    currentPath: string;
    class?: string;
  };

  let { title, items, currentPath, class: className = "" }: Props = $props();
</script>

<!-- Section tabs: underlined text tabs under the title bar, launcher style. -->
<div
  class={cn("border-border flex h-10 shrink-0 items-stretch gap-1 border-b px-4", className)}
  aria-label={title ? `Nawigacja: ${title}` : undefined}
>
  {#if title}
    <span class="text-foreground-subtle self-center pr-3 text-xs font-semibold">
      {title}
    </span>
  {/if}

  <ul class="flex items-stretch gap-1">
    {#each items as item (item.href)}
      {@const active = currentPath === item.href}
      <li class="flex">
        <a
          href={item.href}
          aria-current={active ? "page" : undefined}
          class={cn(
            "relative inline-flex items-center gap-1.5 px-2.5 text-[13px] font-medium transition-colors duration-150",
            active ? "text-foreground" : "text-foreground-muted hover:text-foreground",
          )}
          data-tooltip={item.hint ?? item.label}
        >
          {#if item.icon}
            {@const Icon = item.icon}
            <Icon class="size-3.5 opacity-80" aria-hidden="true" />
          {/if}
          <span>{item.label}</span>
          {#if active}
            <span
              class="bg-foreground pointer-events-none absolute inset-x-2.5 bottom-0 h-0.5"
              aria-hidden="true"
            ></span>
          {/if}
        </a>
      </li>
    {/each}
  </ul>
</div>
