<script lang="ts" module>
  import { getContext, setContext } from "svelte";
  import type { Snippet } from "svelte";

  export type SelectOption = { value: string; label: string; disabled?: boolean };

  export type SelectContext = {
    type: "single" | "multiple";
    open: boolean;
    setOpen: (v: boolean) => void;
    value: string | string[] | undefined;
    setValue: (v: string) => void;
    toggleValue: (v: string) => void;
    isSelected: (v: string) => boolean;
    triggerEl: HTMLElement | null;
    setTriggerEl: (el: HTMLElement | null) => void;
    contentEl: HTMLElement | null;
    setContentEl: (el: HTMLElement | null) => void;
    options: SelectOption[];
    registerOptions: (opts: SelectOption[]) => void;
    highlightedIndex: number;
    setHighlighted: (i: number) => void;
    triggerId: string;
    listboxId: string;
    onSelectCallback?: (v: string) => void;
  };

  const CTX = Symbol("select-context");

  export function getSelectContext(): SelectContext {
    const ctx = getContext<SelectContext>(CTX);
    if (!ctx) throw new Error("Select sub-components must be used within Select.Root");
    return ctx;
  }

  export type RootProps = {
    type?: "single" | "multiple";
    value?: string | string[];
    onValueChange?: (v: string | string[]) => void;
    open?: boolean;
    onOpenChange?: (o: boolean) => void;
    children?: Snippet;
  };
</script>

<script lang="ts">
  let {
    type = "single",
    value = $bindable(),
    onValueChange,
    open: openProp = false,
    onOpenChange,
    children,
  }: RootProps = $props();

  const triggerId = `sel-trigger-${Math.random().toString(36).slice(2, 9)}`;
  const listboxId = `sel-listbox-${Math.random().toString(36).slice(2, 9)}`;

  function isSelected(v: string) {
    if (Array.isArray(value)) return value.includes(v);
    return value === v;
  }

  function setOpen(v: boolean) {
    ctx.open = v;
    onOpenChange?.(v);
  }

  function setValue(v: string) {
    if (type === "multiple") {
      const arr = Array.isArray(value) ? [...value] : [];
      const idx = arr.indexOf(v);
      if (idx >= 0) arr.splice(idx, 1);
      else arr.push(v);
      value = arr;
      onValueChange?.(arr);
    } else {
      value = v;
      onValueChange?.(v);
      setOpen(false);
      ctx.triggerEl?.focus({ preventScroll: true });
    }
  }

  function toggleValue(v: string) {
    if (type === "multiple") setValue(v);
    else {
      value = v;
      onValueChange?.(v);
    }
  }

  const ctx: any = $state({
    type: "single" as "single" | "multiple",
    open: false,
    value,
    triggerEl: null as HTMLElement | null,
    contentEl: null as HTMLElement | null,
    options: [] as SelectOption[],
    highlightedIndex: -1,
    setOpen,
    setValue,
    toggleValue,
    isSelected,
    setTriggerEl(el: HTMLElement | null) {
      ctx.triggerEl = el;
    },
    setContentEl(el: HTMLElement | null) {
      ctx.contentEl = el;
    },
    registerOptions(opts: SelectOption[]) {
      ctx.options = opts;
      if (ctx.open) {
        const selected = opts.findIndex((option) => !option.disabled && isSelected(option.value));
        ctx.highlightedIndex =
          selected >= 0 ? selected : opts.findIndex((option) => !option.disabled);
      }
    },
    setHighlighted(i: number) {
      ctx.highlightedIndex = i;
    },
    triggerId,
    listboxId,
  });

  setContext(CTX, ctx as SelectContext);

  $effect(() => {
    ctx.type = type;
  });
  $effect(() => {
    ctx.open = openProp;
  });
</script>

{#if children}{@render children()}{/if}
