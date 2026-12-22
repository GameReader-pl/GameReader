<script lang="ts">
  import Trash2 from "@lucide/svelte/icons/trash-2";
  import Undo2 from "@lucide/svelte/icons/undo-2";
  import { Button } from "#lib/components/ui/button/index.ts";
  import FrameLabelControl from "./frame-label-control.svelte";
  import { MAX_FRAMES, type PresetEditorState } from "./preset-editor-state.svelte";

  type Props = { editor: PresetEditorState };
  let { editor }: Props = $props();

  const frame = $derived(editor.activeFrame);
</script>

<div class="flex min-w-0 items-center gap-2">
  {#if frame}
    <p
      class="text-foreground-muted max-w-40 min-w-0 truncate text-xs"
      title="{frame.originLabel} · {frame.width} × {frame.height}"
    >
      {frame.originLabel}
    </p>
  {/if}
  <div class="flex shrink-0 items-center gap-1">
    {#if frame}
      <FrameLabelControl
        frameName={frame.originLabel}
        label={editor.frameLabels[frame.id]}
        onLabel={(label) => editor.setFrameLabel(frame.id, label)}
      />
      <Button
        variant="ghost"
        size="icon-xs"
        class="hover:text-destructive"
        aria-label="Usuń zrzut {frame.originLabel}"
        data-tooltip="Usuń zrzut"
        onclick={() => editor.removeFrame(frame.id)}
      >
        <Trash2 />
      </Button>
    {/if}
    {#if editor.removedFrame}
      <Button
        variant="outline"
        size="xs"
        data-tooltip="Usunięto: {editor.removedFrame.frame.originLabel}"
        disabled={editor.frames.length >= MAX_FRAMES}
        onclick={() => editor.restoreRemovedFrame()}
      >
        <Undo2 /> Przywróć zrzut
      </Button>
    {/if}
  </div>
</div>
