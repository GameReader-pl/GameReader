<script lang="ts">
  import * as Select from "#lib/components/ui/select/index.ts";
  let {
    type = "single",
    value,
    onValueChange,
    disabled = false,
  }: {
    type?: "single" | "multiple";
    value?: string | string[];
    onValueChange: (value: string | string[]) => void;
    disabled?: boolean;
  } = $props();
</script>

<Select.Root {type} {value} {onValueChange}>
  <Select.Trigger {disabled}>Language</Select.Trigger>
  <Select.Content>
    <Select.Item value="pl" label="Polish" />
    <Select.Item value="disabled" label="Unavailable" disabled />
    <Select.Item value="en" label="English" />
  </Select.Content>
</Select.Root>
