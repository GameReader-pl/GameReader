<script lang="ts">
  import { getDialogContext } from "./dialog.svelte";
  import type { Snippet } from "svelte";

  type Props = {
    children: Snippet;
    class?: string;
  };

  let { children, class: className = "" }: Props = $props();
  const ctx = getDialogContext();
</script>

<button type="button" onclick={() => ctx.setOpen(false)} class={className} data-slot="dialog-close">
  {@render children()}
</button>
