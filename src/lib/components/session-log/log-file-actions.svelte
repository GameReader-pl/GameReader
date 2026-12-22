<script lang="ts">
  import Clipboard from "@lucide/svelte/icons/clipboard";
  import FileText from "@lucide/svelte/icons/file-text";
  import SquareArrowOutUpRight from "@lucide/svelte/icons/square-arrow-out-up-right";
  import { commands } from "#lib/bindings.ts";
  import { Button } from "#lib/components/ui/button/index.ts";
  import { Popover } from "#lib/components/ui/popover/index.ts";

  let { sessionId, logPath }: { sessionId: string; logPath: string | null } = $props();
  let anchor = $state<HTMLButtonElement | null>(null);
  let open = $state(false);
  let feedback = $state<{ text: string; failed: boolean } | null>(null);

  function toggle() {
    feedback = null;
    open = !open;
  }

  async function copyPath() {
    if (!logPath) return;
    try {
      await navigator.clipboard.writeText(logPath);
      feedback = { text: "Skopiowano ścieżkę.", failed: false };
    } catch (error) {
      console.warn("clipboard write failed", error);
      feedback = { text: "Nie udało się skopiować ścieżki. Spróbuj ponownie.", failed: true };
    }
  }

  async function openFile() {
    try {
      await commands.openSessionLogInExplorer(sessionId);
      open = false;
      anchor?.focus();
    } catch (error) {
      console.warn("open session log failed", error);
      feedback = {
        text: "Nie udało się otworzyć pliku dziennika. Spróbuj ponownie.",
        failed: true,
      };
    }
  }
</script>

<Button
  bind:ref={anchor}
  variant="ghost"
  size="sm"
  class="text-foreground-muted"
  aria-haspopup="dialog"
  aria-expanded={open}
  onclick={toggle}
>
  <FileText aria-hidden="true" />
  Plik dziennika
</Button>

<Popover
  {open}
  {anchor}
  placement="bottom-end"
  ariaLabel="Plik dziennika"
  onClose={() => {
    if (open && anchor?.parentElement?.contains(document.activeElement)) anchor.focus();
    open = false;
  }}
  class="w-72 max-w-[calc(100vw-1rem)] p-2"
>
  {#if logPath}
    <p class="text-foreground-muted px-2 py-1.5 font-mono text-xs wrap-anywhere">{logPath}</p>
    <Button variant="ghost" class="w-full justify-start" onclick={copyPath}>
      <Clipboard aria-hidden="true" />
      Kopiuj ścieżkę
    </Button>
  {/if}
  <Button variant="ghost" class="w-full justify-start" onclick={openFile}>
    <SquareArrowOutUpRight aria-hidden="true" />
    Otwórz plik
  </Button>
  {#if feedback}
    <p role="status" class="px-2 py-1 text-xs" class:text-destructive={feedback.failed}>
      {feedback.text}
    </p>
  {/if}
</Popover>
