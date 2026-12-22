<script lang="ts">
  import { tick } from "svelte";
  import Pipette from "@lucide/svelte/icons/pipette";
  import X from "@lucide/svelte/icons/x";
  import { Button } from "$lib/components/ui/button/index.js";

  type Props = {
    label: string;
    /** Accessible name when the visible label does not name its colour. */
    ariaLabel?: string;
    variant?: "default" | "outline";
    active: boolean;
    disabled: boolean;
    onStart: () => void;
    onCancel: () => void;
  };
  let {
    label,
    ariaLabel,
    variant = "outline",
    active,
    disabled,
    onStart,
    onCancel,
  }: Props = $props();

  let buttonEl = $state<HTMLButtonElement | null>(null);
  let wasActive = false;

  // Sampling moves focus onto the canvas. When the sampler unmounts focus
  // falls back to the page, so return it here unless the author moved on.
  $effect(() => {
    if (active) {
      wasActive = true;
      return;
    }
    if (!wasActive) return;
    wasActive = false;
    void tick().then(() => {
      if (document.activeElement === null || document.activeElement === document.body) {
        buttonEl?.focus();
      }
    });
  });
</script>

<Button
  bind:ref={buttonEl}
  variant={active ? "outline" : variant}
  size="sm"
  class="justify-self-start"
  aria-label={active ? undefined : ariaLabel}
  aria-pressed={active}
  {disabled}
  onclick={() => (active ? onCancel() : onStart())}
>
  {#if active}
    <X /> Anuluj pobieranie
  {:else}
    <Pipette /> {label}
  {/if}
</Button>
