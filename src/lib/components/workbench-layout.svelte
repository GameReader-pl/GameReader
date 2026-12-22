<script lang="ts">
  import type { Snippet } from "svelte";

  interface Props {
    title: string;
    controls: Snippet;
    action: Snippet;
    output: Snippet;
  }

  let { title, controls, action, output }: Props = $props();
</script>

<div class="flex min-h-0 w-full flex-1 overflow-hidden">
  <aside class="bg-surface/40 flex w-80 shrink-0 flex-col border-r border-border">
    <div class="flex flex-1 flex-col gap-4 overflow-y-auto overflow-x-hidden p-4">
      {@render controls()}
    </div>
    <div class="border-border border-t p-4 pt-3">
      {@render action()}
    </div>
  </aside>

  <div class="flex min-w-0 flex-1 flex-col">
    <header class="bg-background border-border shrink-0 border-b px-5 py-3">
      <h1 class="text-display-md tracking-tight">{title}</h1>
    </header>
    <div class="flex min-h-0 flex-1 flex-col">
      {@render output()}
    </div>
  </div>
</div>
