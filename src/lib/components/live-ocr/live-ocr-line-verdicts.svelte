<script lang="ts">
  import type { LineDiagnostic } from "#lib/bindings.ts";
  import { explainLine, fixed, lineText, TONE_CLASS } from "./live-ocr-diagnostics";

  interface Props {
    lines: LineDiagnostic[];
  }

  let { lines }: Props = $props();
</script>

{#if lines.length === 0}
  <p class="text-foreground-muted px-4 py-3 text-sm">Brak odczytanych linii w tej klatce.</p>
{:else}
  <ul class="divide-border divide-y" data-testid="line-verdicts">
    {#each lines as line, i (i)}
      {@const why = explainLine(line.verdict, line.confidence)}
      <li class="grid gap-1 px-4 py-2.5">
        <div class="grid grid-cols-[minmax(0,1fr)_auto] items-baseline gap-4">
          <p class="text-sm break-words">
            {#if line.text.trim()}
              {lineText(line)}
            {:else}
              <span class="text-foreground-muted italic">(pusty odczyt)</span>
            {/if}
          </p>
          <span
            class="font-mono text-xs tabular-nums"
            title={line.bbox ? `bbox: ${line.bbox.map((v) => fixed(v, 1)).join(", ")}` : undefined}
            >{fixed(line.confidence)}</span
          >
        </div>
        <p class="text-xs">
          <span class="font-medium {TONE_CLASS[why.tone]}">{why.label}</span>
          <span class="text-foreground-muted">· {why.detail}</span>
          {#if why.fix}
            <span class="text-foreground-muted">
              · popraw: <code class="font-mono">{why.fix}</code></span
            >
          {/if}
        </p>
      </li>
    {/each}
  </ul>
{/if}
