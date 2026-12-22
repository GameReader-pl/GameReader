<script lang="ts">
  import Plus from "@lucide/svelte/icons/plus";
  import Trash2 from "@lucide/svelte/icons/trash-2";
  import { Button } from "$lib/components/ui/button/index.js";
  import type { PresetEditorState } from "./preset-editor-state.svelte";

  type Props = {
    editor: PresetEditorState;
    /** Adding and deleting belongs to the settings; beside the test it only switches. */
    manage?: boolean;
  };
  let { editor, manage = false }: Props = $props();
</script>

{#if manage || editor.rois.length > 1}
  <section class="grid gap-2" aria-label="Obszary napisów">
    <div class="flex min-h-7 items-center justify-between gap-2">
      <h2 class="text-sm font-semibold">{manage ? "Obszary napisów" : "Testujesz obszar"}</h2>
      {#if manage}
        <Button
          variant="ghost"
          size="sm"
          class="-mr-2"
          data-tooltip="Gdy gra pokazuje napisy także w innym miejscu ekranu"
          onclick={() => editor.addRoi()}
        >
          <Plus /> Dodaj obszar
        </Button>
      {/if}
    </div>
    {#if editor.rois.length > 0}
      <ul class="flex flex-wrap gap-1.5">
        {#each editor.rois as roi, i (i)}
          {@const active = editor.activeRoiIdx === i}
          <li
            class="flex min-w-0 items-center rounded-md border {active
              ? 'border-accent bg-accent-soft'
              : 'border-border'}"
          >
            <button
              type="button"
              class="focus-visible:ring-ring min-h-8 max-w-48 truncate rounded-md px-2.5 text-sm outline-none focus-visible:ring-2 {active
                ? 'font-medium'
                : 'text-foreground-muted hover:text-foreground'}"
              aria-pressed={active}
              onclick={() => editor.selectRoi(i)}
            >
              {roi.name || `Obszar ${i + 1}`}
            </button>
            {#if manage && editor.rois.length > 1}
              <Button
                variant="ghost"
                size="icon-sm"
                class="hover:text-destructive"
                aria-label="Usuń obszar {roi.name || i + 1}"
                onclick={() => editor.deleteRoi(i)}
              >
                <Trash2 />
              </Button>
            {/if}
          </li>
        {/each}
      </ul>
    {/if}
  </section>
{/if}
