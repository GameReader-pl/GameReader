<script lang="ts">
  import { CircleAlert, CircleCheck } from "@lucide/svelte";
  import { rejectReason } from "./signal-verdict";
  import type { SignalDiagnostics, SubtitleDetectionConfig } from "#lib/bindings.ts";

  type Props = {
    cfg: SubtitleDetectionConfig;
    diagnostics: SignalDiagnostics;
    perSignal: number[];
  };

  let { cfg, diagnostics, perSignal }: Props = $props();

  const reason = $derived(rejectReason(diagnostics, perSignal, cfg));
</script>

<!-- The verdict on the active screenshot leads the mask: it is what every
     edit below is tuned against. -->
<p
  class="flex items-start gap-2 text-sm tabular-nums"
  data-testid="signal-mask-summary"
  role="status"
>
  {#if reason}
    <CircleAlert class="text-warning mt-0.5 size-4 shrink-0" aria-hidden="true" />
    <span>Ten zrzut zostanie pominięty: {reason}.</span>
  {:else}
    <CircleCheck class="text-success mt-0.5 size-4 shrink-0" aria-hidden="true" />
    <span>Ten zrzut zostanie odczytany.</span>
  {/if}
</p>
