<script lang="ts">
  import Gamepad2 from "@lucide/svelte/icons/gamepad-2";
  import ScanText from "@lucide/svelte/icons/scan-text";
  import AudioLines from "@lucide/svelte/icons/audio-lines";
  import Check from "@lucide/svelte/icons/check";
  import { cn } from "#lib/utils.ts";

  type StepState = "pending" | "active" | "done";

  type Props = {
    method?: "Ocr" | "Hook" | null;
    targetReady?: boolean;
    configReady?: boolean;
    voicePackReady?: boolean;
    class?: string;
  };

  let {
    method = null,
    targetReady = false,
    configReady = false,
    voicePackReady = false,
    class: className = "",
  }: Props = $props();

  const methodState = $derived<StepState>(method ? "done" : "active");
  const targetState = $derived<StepState>(!method ? "pending" : targetReady ? "done" : "active");
  const configState = $derived<StepState>(
    !targetReady ? "pending" : configReady ? "done" : "active",
  );
  const voiceState = $derived<StepState>(
    !configReady ? "pending" : voicePackReady ? "done" : "active",
  );

  const steps = $derived([
    { id: "method", label: "Metoda", icon: ScanText, state: methodState, hint: "OCR / HOOK" },
    {
      id: "target",
      label: method === "Hook" ? "Proces" : "Cel przechwytywania",
      icon: Gamepad2,
      state: targetState,
      hint: method === "Hook" ? "Wskaż okno gry" : "Monitor / okno / region",
    },
    {
      id: "config",
      label: method === "Hook" ? "Wtyczka" : "Preset",
      icon: ScanText,
      state: configState,
      hint: method === "Hook" ? "Wybierz wtyczkę HOOK" : "Wybierz preset OCR",
    },
    {
      id: "pack",
      label: "VoicePack",
      icon: AudioLines,
      state: voiceState,
      hint: "Wybierz voicepack",
    },
  ]);

  const completedCount = $derived(steps.filter((s) => s.state === "done").length);
  const progress = $derived((completedCount / steps.length) * 100);

  function radius(deg: number, r = 80) {
    const rad = (deg - 90) * (Math.PI / 180);
    return [Math.cos(rad) * r + 100, Math.sin(rad) * r + 100] as const;
  }

  const ringR = 80;
  const ringCirc = $derived(2 * Math.PI * ringR);
  const ringOffset = $derived(ringCirc * (1 - progress / 100));
</script>

<div
  class={cn(
    "bg-card border-border-strong sticky top-6 flex flex-col gap-6 overflow-hidden rounded-xl border p-5",
    className,
  )}
>
  <header class="flex flex-col gap-1">
    <span class="text-xs font-medium text-foreground-subtle">Pipeline</span>
    <h2 class="text-display-md tracking-tight">Jak działa sesja</h2>
    <p class="text-foreground-muted text-xs">
      {completedCount} z {steps.length} kroków ukończonych
    </p>
  </header>

  <div class="relative mx-auto h-50 w-50">
    <svg viewBox="0 0 200 200" class="h-full w-full -rotate-90" aria-hidden="true">
      <circle cx="100" cy="100" r={ringR} fill="none" stroke="var(--border)" stroke-width="4" />
      <circle
        cx="100"
        cy="100"
        r={ringR}
        fill="none"
        stroke="url(#ring-grad)"
        stroke-width="6"
        stroke-linecap="round"
        stroke-dasharray={ringCirc}
        stroke-dashoffset={ringOffset}
        style="transition: stroke-dashoffset 320ms ease-out;"
      />
      <defs>
        <linearGradient id="ring-grad" x1="0" y1="0" x2="1" y2="1">
          <stop offset="0%" stop-color="var(--accent)" />
          <stop offset="100%" stop-color="var(--accent-hover)" />
        </linearGradient>
      </defs>
    </svg>

    <div class="absolute inset-0 flex flex-col items-center justify-center">
      <span class="text-display-lg text-foreground tabular-nums">{Math.round(progress)}%</span>
      <span class="text-foreground-subtle text-caption font-sans">postęp</span>
    </div>

    {#each steps as step, i (step.id)}
      {@const [x, y] = radius((360 / steps.length) * i)}
      <div
        class="absolute -translate-x-1/2 -translate-y-1/2 transition-base"
        style={`left: ${(x / 200) * 100}%; top: ${(y / 200) * 100}%;`}
      >
        <div
          class={cn(
            "flex h-9 w-9 items-center justify-center rounded-full border-2 transition-base",
            step.state === "done"
              ? "border-accent bg-accent text-white shadow-glow"
              : step.state === "active"
                ? "border-accent bg-surface text-foreground animate-pulse"
                : "border-border bg-card text-foreground-subtle",
          )}
        >
          {#if step.state === "done"}
            <Check class="size-4" />
          {:else}
            <step.icon class="size-3.5" />
          {/if}
        </div>
        <span
          class="bg-popover border-border-strong text-foreground-muted absolute top-full left-1/2 mt-1.5 -translate-x-1/2 whitespace-nowrap rounded-md border px-1.5 py-0.5 text-[11px] font-mono"
        >
          {i + 1}
        </span>
      </div>
    {/each}
  </div>

  <ol class="flex flex-col gap-2">
    {#each steps as step, i (step.id)}
      <li class="flex items-center gap-3">
        <span
          class={cn(
            "flex h-6 w-6 items-center justify-center rounded-full text-xs font-semibold",
            step.state === "done"
              ? "bg-accent text-white"
              : step.state === "active"
                ? "bg-surface text-foreground"
                : "bg-surface text-foreground-subtle",
          )}
        >
          {#if step.state === "done"}✓{:else}{i + 1}{/if}
        </span>
        <div class="flex min-w-0 flex-col">
          <span
            class={cn(
              "text-sm font-medium",
              step.state === "pending" ? "text-foreground-muted" : "text-foreground",
            )}
          >
            {step.label}
          </span>
          <span class="text-foreground-subtle text-xs">{step.hint}</span>
        </div>
      </li>
    {/each}
  </ol>
</div>
