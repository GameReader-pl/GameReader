<script lang="ts">
  import VirtualList from "$lib/components/ui/virtual-list/virtual-list.svelte";

  type Props = {
    items: string[];
    rowHeight?: number;
    register?: (list: { scrollToIndex(index: number): void } | null) => void;
  };

  let { items, rowHeight = 40, register }: Props = $props();

  let list = $state<{ scrollToIndex(index: number): void } | null>(null);

  $effect(() => {
    register?.(list);
  });
</script>

<VirtualList bind:this={list} {items} {rowHeight} getKey={(item) => item} class="h-40">
  {#snippet row(item: string, index: number)}
    <div class="flex h-full items-center px-3 text-sm">{index}: {item}</div>
  {/snippet}
</VirtualList>
