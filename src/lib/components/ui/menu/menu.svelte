<script lang="ts" module>
  import { getContext, setContext } from "svelte";
  import type { Snippet } from "svelte";

  export type MenuContext = {
    open: boolean;
    setOpen: (v: boolean) => void;
    triggerEl: HTMLElement | null;
    setTriggerEl: (el: HTMLElement | null) => void;
    contentEl: HTMLElement | null;
    setContentEl: (el: HTMLElement | null) => void;
    triggerId: string;
    onSelectCallback?: () => void;
  };

  const CTX = Symbol("menu-context");

  export function getMenuContext(): MenuContext {
    const ctx = getContext<MenuContext>(CTX);
    if (!ctx) throw new Error("Menu sub-components must be used within Menu.Root");
    return ctx;
  }

  export type RootProps = {
    open?: boolean;
    onOpenChange?: (v: boolean) => void;
    onSelect?: () => void;
    children?: Snippet;
  };
</script>

<script lang="ts">
  let { open: openProp = $bindable(false), onOpenChange, onSelect, children }: RootProps = $props();

  const triggerId = `menu-trigger-${Math.random().toString(36).slice(2, 9)}`;

  function setOpen(v: boolean) {
    ctx.open = v;
    openProp = v;
    onOpenChange?.(v);
  }

  const ctx: any = $state({
    open: openProp,
    setOpen,
    setTriggerEl(el: HTMLElement | null) {
      ctx.triggerEl = el;
    },
    triggerId,
    onSelectCallback: undefined as (() => void) | undefined,
  });

  setContext(CTX, ctx as MenuContext);

  $effect(() => {
    ctx.onSelectCallback = onSelect;
  });
</script>

{#if children}{@render children()}{/if}
