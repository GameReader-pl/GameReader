<script lang="ts" module>
  import { getContext, setContext, type Snippet } from "svelte";

  export type SheetContext = {
    open: boolean;
    setOpen: (v: boolean) => void;
    side: "right" | "left" | "top" | "bottom";
    titleId: string;
    descriptionId: string;
  };

  const CTX = Symbol("sheet-context");
  export function getSheetContext(): SheetContext {
    const ctx = getContext<SheetContext>(CTX);
    if (!ctx) throw new Error("Sheet sub-components must be inside Sheet.Root");
    return ctx;
  }

  export type RootProps = {
    open?: boolean;
    onOpenChange?: (v: boolean) => void;
    /** Play `resources/sfx/pop.opus` when the sheet opens. Defaults to `true`. */
    sound?: boolean;
    children?: Snippet;
  };
</script>

<script lang="ts">
  import { untrack } from "svelte";
  import { bumpModal } from "#lib/stores/ui-overlay.svelte.ts";
  import { commands } from "#lib/bindings.ts";

  let { open = $bindable(false), onOpenChange, sound = true, children }: RootProps = $props();

  const titleId = `sheet-title-${Math.random().toString(36).slice(2, 9)}`;
  const descriptionId = `sheet-desc-${Math.random().toString(36).slice(2, 9)}`;

  function setOpen(v: boolean) {
    if (v !== open) bumpModal(v ? 1 : -1);
    open = v;
    onOpenChange?.(v);
  }

  let prevOpen = $state(open);
  $effect(() => {
    const current = open;
    untrack(() => {
      if (current !== prevOpen) {
        bumpModal(current ? 1 : -1);
        if (current && sound && typeof window !== "undefined" && "__TAURI_INTERNALS__" in window) {
          void commands.playSfx("pop");
        }
        prevOpen = current;
      }
    });
  });

  setContext(CTX, {
    get open() {
      return open;
    },
    setOpen,
    side: "right",
    titleId,
    descriptionId,
  });
</script>

{#if children}{@render children()}{/if}
