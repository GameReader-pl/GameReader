<script lang="ts">
  import FolderOpen from "@lucide/svelte/icons/folder-open";
  import FileJson from "@lucide/svelte/icons/file-json";
  import { Label } from "#lib/components/ui/label/index.ts";
  import { Button } from "#lib/components/ui/button/index.ts";
  import * as Select from "#lib/components/ui/select/index.ts";
  import type { RoiPreset } from "#lib/bindings.ts";

  interface Props {
    presetName: string;
    onLoadPreset: () => void;
    rois: RoiPreset[];
    roiName: string;
    onRoiChange: (name: string) => void;
  }

  let { presetName, onLoadPreset, rois, roiName, onRoiChange }: Props = $props();
</script>

<div class="grid gap-3">
  <div class="flex items-center gap-2">
    <div class="flex min-w-0 flex-1 items-center gap-2">
      <FileJson
        class="size-4 shrink-0 {presetName ? 'text-foreground-muted' : 'text-foreground-subtle'}"
        aria-hidden="true"
      />
      {#if presetName}
        <span class="min-w-0 truncate font-mono text-xs" title={presetName}>{presetName}</span>
      {:else}
        <span class="text-foreground-muted text-xs">Nie wczytano presetu</span>
      {/if}
    </div>
    <Button variant={presetName ? "outline" : "default"} onclick={onLoadPreset}>
      <FolderOpen />
      {presetName ? "Zmień" : "Wczytaj preset"}
    </Button>
  </div>

  <div class="grid gap-1.5">
    <Label for="lp-roi" class="text-foreground-muted text-xs font-normal">ROI</Label>
    <Select.Root type="single" value={roiName} onValueChange={(v) => onRoiChange(v as string)}>
      <Select.Trigger id="lp-roi" class="w-full" disabled={rois.length === 0}>
        {roiName || "Najpierw wczytaj preset"}
      </Select.Trigger>
      <Select.Content>
        {#each rois as r (r.name)}
          <Select.Item value={r.name} label={r.name} />
        {/each}
      </Select.Content>
    </Select.Root>
  </div>
</div>
