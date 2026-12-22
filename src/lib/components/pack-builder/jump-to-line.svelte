<script lang="ts">
  type Props = {
    /** Rows in the target list; drives the 1-based maximum. */
    count: number;
    /** Called with a 0-based row index clamped to `[0, count - 1]`. */
    onJump: (index: number) => void;
  };

  let { count, onJump }: Props = $props();

  let line = $state<number | undefined>(undefined);

  function jump() {
    const requested = Math.trunc(Number(line ?? NaN));
    if (!Number.isFinite(requested)) return;
    onJump(Math.max(1, Math.min(requested, count)) - 1);
  }
</script>

{#if count > 0}
  <label class="text-foreground-muted flex items-center gap-1.5 text-sm">
    <span class="whitespace-nowrap">Idź do linii</span>
    <input
      type="number"
      min="1"
      max={count}
      bind:value={line}
      onkeydown={(e) => {
        if (e.key === "Enter") jump();
      }}
      placeholder="Nr"
      aria-label="Idź do linii"
      class="studio-input-sm w-20"
    />
  </label>
{/if}
