<script lang="ts">
  import Monitor from "@lucide/svelte/icons/monitor";
  import { Button } from "#lib/components/ui/button/index.ts";
  import { commands, type MonitorInfo } from "#lib/bindings.ts";
  import { platformStore } from "#lib/stores/platform.svelte.ts";
  import { MAX_FRAMES, type PresetEditorState } from "./preset-editor-state.svelte";

  type Props = {
    editor: PresetEditorState;
    disabled?: boolean;
    size?: "xs" | "sm" | "lg";
  };
  let { editor, disabled = false, size = "sm" }: Props = $props();

  const id = $props.id();
  let monitors = $state<MonitorInfo[] | null>(null);
  let busy = $state(false);
  let error = $state<string | null>(null);

  const full = $derived(editor.frames.length >= MAX_FRAMES);

  async function capture(monitor: MonitorInfo) {
    monitors = null;
    busy = true;
    error = null;
    try {
      await editor.addFrameFromMonitor(
        monitor.is_primary ? { kind: "primary" } : { kind: "monitor", id: monitor.id },
        monitor.name,
      );
    } catch (cause) {
      error = `Nie udało się zrobić zrzutu. ${String(cause)}`;
    } finally {
      busy = false;
    }
  }

  /** One monitor is captured at once; with several the author picks one. */
  async function start() {
    if (monitors) {
      monitors = null;
      return;
    }
    error = null;
    try {
      const list = await commands.listMonitors();
      if (list.length === 1) await capture(list[0]);
      else if (list.length > 1) monitors = list;
      else error = "Nie znaleziono monitora.";
    } catch (cause) {
      error = `Nie udało się odczytać monitorów. ${String(cause)}`;
    }
  }
</script>

{#if platformStore.directCapture}
  <div class="relative grid gap-1 {size === 'lg' ? 'justify-items-center' : 'justify-items-start'}">
    <Button
      variant="outline"
      {size}
      disabled={disabled || busy || full}
      aria-busy={busy}
      aria-expanded={monitors !== null}
      aria-controls="{id}-list"
      data-tooltip="Robi zrzut ekranu z gry, która jest teraz otwarta"
      onclick={() => void start()}
    >
      <Monitor />
      {busy ? "Robię zrzut…" : "Zrzut z monitora"}
    </Button>
    {#if monitors}
      <ul
        id="{id}-list"
        class="border-border bg-popover absolute top-full z-20 mt-1 grid min-w-52 gap-0.5 rounded-md border p-1 shadow-lg"
        aria-label="Monitory"
      >
        {#each monitors as monitor (monitor.id)}
          <li>
            <button
              type="button"
              class="hover:bg-surface focus-visible:ring-ring flex w-full items-center justify-between gap-3 rounded-sm px-2 py-1.5 text-left text-[0.8125rem] outline-none focus-visible:ring-2"
              onclick={() => void capture(monitor)}
            >
              <span>{monitor.name}{monitor.is_primary ? " (główny)" : ""}</span>
              <span class="text-foreground-subtle font-mono text-[0.6875rem] tabular-nums"
                >{monitor.width}×{monitor.height}</span
              >
            </button>
          </li>
        {/each}
      </ul>
    {/if}
    {#if error}
      <p class="text-destructive text-xs" role="alert">{error}</p>
    {/if}
  </div>
{/if}
