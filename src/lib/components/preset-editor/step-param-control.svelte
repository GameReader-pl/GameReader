<script lang="ts">
  import { Slider } from "$lib/components/ui/slider/index.js";
  import { Switch } from "$lib/components/ui/switch/index.js";
  import { Input } from "$lib/components/ui/input/index.js";
  import * as Select from "$lib/components/ui/select/index.js";
  import type { Field } from "./preprocessing-catalog";

  type Props = {
    field: Field;
    value: number | boolean | string;
    onChange: (value: number | boolean | string) => void;
  };

  let { field, value, onChange }: Props = $props();

  const num = $derived(typeof value === "number" ? value : 0);

  function selectedLabel(): string {
    if (field.type !== "select") return "";
    return field.options.find((o) => o.value === value)?.label ?? String(value);
  }
</script>

<div class="flex flex-col gap-1">
  {#if field.type === "toggle"}
    <div class="flex items-center justify-between gap-2">
      <span class="text-foreground-muted text-xs">{field.label}</span>
      <Switch checked={Boolean(value)} onCheckedChange={(v) => onChange(v)} />
    </div>
  {:else if field.type === "select"}
    <span class="text-foreground-muted text-xs">{field.label}</span>
    <Select.Root
      type="single"
      value={String(value)}
      onValueChange={(v) => v && onChange(v as string)}
    >
      <Select.Trigger class="h-8 text-xs">{selectedLabel()}</Select.Trigger>
      <Select.Content>
        {#each field.options as opt (opt.value)}
          <Select.Item value={opt.value} label={opt.label} />
        {/each}
      </Select.Content>
    </Select.Root>
  {:else if field.type === "int"}
    <div class="flex items-center justify-between gap-2">
      <span class="text-foreground-muted text-xs">{field.label}</span>
      <div class="flex items-center gap-1">
        <Input
          type="number"
          class="h-8 w-20 text-xs"
          value={num}
          min={field.min}
          max={field.max}
          step={field.step}
          oninput={(e) => onChange(Number((e.currentTarget as HTMLInputElement).value))}
        />
        {#if field.unit}<span class="text-foreground-muted w-4 text-xs">{field.unit}</span>{/if}
      </div>
    </div>
  {:else}
    <!-- slider -->
    <div class="flex items-center justify-between gap-2">
      <span class="text-foreground-muted text-xs">{field.label}</span>
      <span class="text-foreground w-14 text-right text-xs tabular-nums">
        {num}{field.unit ?? ""}
      </span>
    </div>
    <Slider
      type="single"
      value={num}
      min={field.min}
      max={field.max}
      step={field.step}
      onValueChange={(v) => onChange(v as number)}
    />
  {/if}
</div>
