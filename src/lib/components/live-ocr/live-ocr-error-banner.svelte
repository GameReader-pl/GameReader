<script lang="ts">
  import CircleAlert from "@lucide/svelte/icons/circle-alert";

  interface Props {
    message: string;
  }

  let { message }: Props = $props();
</script>

<div
  class="border-destructive/40 text-destructive flex items-start gap-2.5 rounded-md border px-3 py-2.5 text-sm"
  role="alert"
>
  <CircleAlert class="mt-0.5 size-4 shrink-0" aria-hidden="true" />
  <p class="min-w-0 text-pretty break-words">{message}</p>
</div>
