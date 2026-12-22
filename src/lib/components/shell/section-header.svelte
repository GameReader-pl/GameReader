<script lang="ts">
  import type { Snippet } from "svelte";

  type Props = {
    title: string;
    count?: number;
    action?: Snippet;
    description?: string;
  };

  let { title, count, action, description }: Props = $props();
</script>

<header class="mb-4 flex items-end justify-between gap-3 px-1">
  <div>
    <h2 class="text-heading-lg flex items-center gap-2 text-foreground">
      {title}
      {#if count != null}
        <span class="text-caption font-sans text-foreground-subtle">{count}</span>
      {/if}
    </h2>
    {#if description}
      <p class="text-body text-foreground-muted mt-1">{description}</p>
    {/if}
  </div>
  {#if action}
    <div class="flex shrink-0 items-center gap-2">{@render action()}</div>
  {/if}
</header>
