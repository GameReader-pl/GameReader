<script lang="ts">
  import { toasts } from "#lib/stores/toast.svelte.ts";
  import { portal } from "#lib/actions/portal.ts";
  import { cn } from "#lib/utils.ts";
  import X from "@lucide/svelte/icons/x";
  import CircleCheck from "@lucide/svelte/icons/circle-check";
  import CircleAlert from "@lucide/svelte/icons/circle-alert";
  import TriangleAlert from "@lucide/svelte/icons/triangle-alert";
  import Info from "@lucide/svelte/icons/info";

  const ICONS = {
    success: CircleCheck,
    warning: TriangleAlert,
    destructive: CircleAlert,
    info: Info,
  } as const;
</script>

<div
  use:portal
  class="pointer-events-none fixed bottom-14 right-4 z-[100] flex w-96 max-w-[calc(100vw-2rem)] flex-col-reverse gap-2"
  role="region"
  aria-label="Powiadomienia"
>
  {#each $toasts as t (t.id)}
    {@const Icon = ICONS[t.variant] ?? Info}
    <div
      class="bg-popover text-popover-foreground border-border-strong pointer-events-auto flex items-start gap-3 rounded-lg border p-4 shadow-elevated animate-in slide-in-from-right-full fade-in-0 duration-200"
      role="status"
    >
      <Icon
        aria-hidden="true"
        class={cn(
          "mt-0.5 size-5 shrink-0",
          t.variant === "success" && "text-success",
          t.variant === "warning" && "text-warning",
          t.variant === "destructive" && "text-destructive",
          t.variant === "info" && "text-accent",
        )}
      />
      <div class="flex min-w-0 flex-1 flex-col gap-1">
        <span class="text-foreground text-[15px] font-semibold">{t.title}</span>
        {#if t.description}
          <span class="text-foreground-muted text-sm break-words">{t.description}</span>
        {/if}
      </div>
      <button
        type="button"
        aria-label="Zamknij"
        onclick={() => toasts.dismiss(t.id)}
        class="text-foreground-subtle hover:text-foreground hover:bg-surface -mt-1 -mr-1 inline-flex size-8 shrink-0 items-center justify-center rounded transition-colors"
      >
        <X class="size-4" />
      </button>
    </div>
  {/each}
</div>
