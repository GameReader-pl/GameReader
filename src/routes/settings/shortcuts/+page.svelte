<script lang="ts">
  import { onMount } from "svelte";
  import { resolve } from "$app/paths";
  import { settingsStore } from "#lib/stores/settings.svelte.ts";
  import { platformStore } from "#lib/stores/platform.svelte.ts";
  import { shortcutStatusStore } from "#lib/stores/shortcut-status.svelte.ts";
  import { Button } from "#lib/components/ui/button/index.ts";
  import { Badge, type BadgeVariant } from "#lib/components/ui/badge/index.ts";
  import PlatformCapabilityNotice from "#lib/components/platform-capability-notice.svelte";
  import ShortcutRegistrationStatus from "#lib/components/settings/shortcut-registration-status.svelte";
  import Volume2 from "@lucide/svelte/icons/volume-2";
  import Volume1 from "@lucide/svelte/icons/volume-1";
  import Layers from "@lucide/svelte/icons/layers";
  import Gauge from "@lucide/svelte/icons/gauge";
  import RotateCcw from "@lucide/svelte/icons/rotate-ccw";
  import ScanEye from "@lucide/svelte/icons/scan-eye";
  import House from "@lucide/svelte/icons/house";
  import SkipForward from "@lucide/svelte/icons/skip-forward";
  import { success, warning } from "#lib/stores/toast.svelte.ts";
  import { ROUTES } from "#lib/routes.ts";
  import type {
    ShortcutAction,
    ShortcutBinding,
    ShortcutBindingState,
    ShortcutBindingStatus,
  } from "#lib/bindings.ts";
  import {
    comparePortalTrigger,
    shortcutBindingStateLabel,
    shortcutScopeNote,
    translateOverlayReason,
    translateShortcutReason,
  } from "#lib/utils/shortcut-status.ts";

  $effect(() => {
    if (!settingsStore.loaded && !settingsStore.loading) {
      settingsStore.load();
    }
    void platformStore.load();
  });

  onMount(() => {
    void shortcutStatusStore.hydrate();
    return () => shortcutStatusStore.dispose();
  });

  const statusByAction = $derived(
    new Map(
      (shortcutStatusStore.error || shortcutStatusStore.loading
        ? []
        : (shortcutStatusStore.status?.bindings ?? [])
      ).map((binding) => [binding.action, binding]),
    ),
  );

  const scopeNote = $derived(
    platformStore.loaded
      ? shortcutScopeNote(shortcutStatusStore.status?.backend, platformStore.directCapture)
      : null,
  );

  function statusFor(action: ShortcutAction): ShortcutBindingStatus | null {
    return statusByAction.get(action) ?? null;
  }

  function statusBadgeVariant(state: ShortcutBindingState): BadgeVariant {
    switch (state) {
      case "registered":
        return "success";
      case "pending":
        return "info";
      case "failed":
        return "destructive";
      case "unsupported":
        return "warning";
    }
  }

  function activeTriggerNote(binding: ShortcutBindingStatus): string | null {
    if (!binding.active_trigger) return null;
    switch (comparePortalTrigger(binding.accelerator, binding.active_trigger)) {
      case "same":
        return `Aktywny skrót: ${binding.active_trigger}`;
      case "different":
        return `System przypisał inny skrót: ${binding.active_trigger}. Zapisany skrót ${prettyAccelerator(binding.accelerator)} nie został przyjęty.`;
      case "unprovable":
        return `Portal zgłasza skrót: ${binding.active_trigger}. Nie można jednoznacznie potwierdzić, czy odpowiada on zapisanemu skrótowi ${prettyAccelerator(binding.accelerator)}.`;
    }
  }

  function showBindingReason(binding: ShortcutBindingStatus): boolean {
    return (
      binding.reason != null &&
      binding.state !== "pending" &&
      binding.reason !== shortcutStatusStore.status?.reason
    );
  }

  function overlayBlocker(action: ShortcutAction): string | null {
    if (action !== "ToggleOverlay" && action !== "ToggleRoiEditMode") return null;
    if (!platformStore.loaded || platformStore.overlay) return null;
    return (
      translateOverlayReason(platformStore.overlayReason) ??
      "Nakładka nie jest dostępna w tej sesji."
    );
  }

  const actionLabels: Record<
    ShortcutAction,
    { title: string; description: string; icon: typeof Volume2 }
  > = {
    ShowSession: {
      title: "Zatrzymaj sesję / pokaż okno sesji",
      description: "Zatrzymuje lektora i otwiera sesję.",
      icon: House,
    },
    Skip: {
      title: "Pomiń",
      description:
        "Przerywa bieżący klip i od razu odtwarza następny z kolejki. Sesja pozostaje aktywna.",
      icon: SkipForward,
    },
    VolumeUp: { title: "Głośniej", description: "Skrót zwiększający głośność.", icon: Volume2 },
    VolumeDown: { title: "Ciszej", description: "Skrót zmniejszający głośność.", icon: Volume1 },
    ToggleOverlay: {
      title: "Pokaż/ukryj nakładkę",
      description: "Działa podczas aktywnej sesji.",
      icon: Layers,
    },
    SpeedUp: {
      title: "Przyspiesz tempo",
      description: "Skrót zwiększający bazowe tempo mowy.",
      icon: Gauge,
    },
    SpeedDown: {
      title: "Zwolnij tempo",
      description: "Skrót zmniejszający bazowe tempo mowy.",
      icon: Gauge,
    },
    ToggleRoiEditMode: {
      title: "Edytuj regiony ROI na żywo",
      description:
        "Podczas sesji OCR pokazuje przeciągalne uchwyty na nakładce, żeby poprawić regiony bez zatrzymywania gry.",
      icon: ScanEye,
    },
  };

  const defaultAccelerator: Record<ShortcutAction, string> = {
    Skip: "End",
    ShowSession: "Home",
    VolumeUp: "PageUp",
    VolumeDown: "PageDown",
    ToggleOverlay: "Alt+D",
    SpeedUp: "Ctrl+Equal",
    SpeedDown: "Ctrl+Minus",
    ToggleRoiEditMode: "Ctrl+Alt+R",
  };

  function bindingFor(action: ShortcutAction): ShortcutBinding | undefined {
    return settingsStore.state?.shortcuts.bindings.find((b) => b.action === action);
  }

  function isAnyChanged(): boolean {
    const shortcuts = settingsStore.state?.shortcuts.bindings ?? [];
    return shortcuts.some((b) => b.accelerator !== defaultAccelerator[b.action]);
  }

  function prettyKey(token: string): string {
    if (token === "CommandOrControl") return "Ctrl";
    if (token === "PageUp") return "Page Up";
    if (token === "PageDown") return "Page Down";
    if (token === "ArrowUp") return "↑";
    if (token === "ArrowDown") return "↓";
    if (token === "ArrowLeft") return "←";
    if (token === "ArrowRight") return "→";
    if (token === "Enter") return "Enter";
    if (token === "Tab") return "Tab";
    if (token === "Space" || token === " ") return "Space";
    if (token === "Backspace") return "Backspace";
    if (token === "Delete") return "Delete";
    if (token === "Home") return "Home";
    if (token === "End") return "End";
    if (token === "Escape") return "Esc";
    if (token === "AudioVolumeUp") return "Volume Up";
    if (token === "AudioVolumeDown") return "Volume Down";
    if (token === "AudioMute") return "Mute";
    if (token.startsWith("Key") && token.length === 4) return token.slice(3);
    if (token.startsWith("Digit") && token.length === 6) return token.slice(5);
    if (token.startsWith("Numpad") && token.length > 6) return "Num " + token.slice(6);
    return token;
  }

  function prettyAccelerator(acc: string | undefined): string {
    if (!acc) return "Brak";
    return acc
      .split("+")
      .map((part) => prettyKey(part.trim()))
      .join(" + ");
  }

  function isConflict(action: ShortcutAction, value: string): ShortcutAction | null {
    if (!settingsStore.state) return null;
    for (const b of settingsStore.state.shortcuts.bindings) {
      if (b.action === action) continue;
      if (b.accelerator && b.accelerator === value) return b.action;
    }
    return null;
  }

  async function commit(action: ShortcutAction, value: string): Promise<void> {
    const conflict = isConflict(action, value);
    if (conflict) {
      const conflictLabel = actionLabels[conflict].title;
      warning(
        `Klawisz zajęty`,
        `Próbujesz przypisać "${prettyAccelerator(value)}" do "${actionLabels[action].title}", ale już używa go "${conflictLabel}".`,
      );
      recording = null;
      return;
    }
    await settingsStore.updateShortcutBinding(action, value);
    success(`Zmieniono skrót · ${actionLabels[action].title}`, prettyAccelerator(value));
    void shortcutStatusStore.refresh();
  }

  let recording: ShortcutAction | null = $state(null);

  function startCapture(action: ShortcutAction): void {
    recording = action;
  }

  function cancelCapture(): void {
    recording = null;
  }

  function onKeyDown(e: KeyboardEvent, action: ShortcutAction): void {
    if (e.key === "Escape") {
      e.preventDefault();
      cancelCapture();
      return;
    }
    e.preventDefault();
    e.stopPropagation();
    const parts: string[] = [];
    if (e.ctrlKey) parts.push("CommandOrControl");
    if (e.altKey) parts.push("Alt");
    if (e.shiftKey) parts.push("Shift");
    if (e.metaKey && !e.ctrlKey) parts.push("Meta");
    let key = e.code || e.key;
    if (
      key === "ControlLeft" ||
      key === "ControlRight" ||
      key === "ShiftLeft" ||
      key === "ShiftRight" ||
      key === "AltLeft" ||
      key === "AltRight" ||
      key === "MetaLeft" ||
      key === "MetaRight"
    ) {
      return;
    }
    if (!key) return;
    if (e.code === "Space") key = "Space";
    parts.push(key);
    void commit(action, parts.join("+"));
    recording = null;
  }

  async function resetToDefaults(): Promise<void> {
    if (!settingsStore.state) return;
    const bindings: ShortcutBinding[] = settingsStore.state.shortcuts.bindings.map((b) => ({
      action: b.action,
      accelerator: defaultAccelerator[b.action],
    }));
    await settingsStore.resetShortcuts(bindings);
    success("Przywrócono domyślne skróty");
    void shortcutStatusStore.refresh();
  }
</script>

<svelte:window
  onkeydown={(e) => {
    if (recording) onKeyDown(e, recording);
  }}
/>

<div class="flex flex-col gap-6 p-6 lg:p-8">
  <header class="flex flex-col gap-2">
    <h1 class="text-display-xl text-foreground">Skróty klawiszowe</h1>
    <p class="text-foreground-muted max-w-2xl text-body">
      Naciśnij pole z klawiszem i wpisz nową kombinację. Stan rejestracji pokazujemy pod każdą
      akcją; niektóre systemy mogą poprosić o zatwierdzenie skrótów w oknie systemowym.
    </p>
    {#if scopeNote}
      <p class="text-foreground-muted max-w-2xl text-body">{scopeNote}</p>
    {/if}
  </header>

  {#if settingsStore.state}
    <PlatformCapabilityNotice />
    <ShortcutRegistrationStatus />
    <div class="flex flex-col gap-3">
      {#each Object.entries(actionLabels) as [action, meta] (action)}
        {@const typedAction = action as ShortcutAction}
        {@const b = bindingFor(typedAction)}
        {@const isRecording = recording === typedAction}
        {@const bindingStatus = statusFor(typedAction)}
        {@const triggerNote = bindingStatus ? activeTriggerNote(bindingStatus) : null}
        {@const triggerComparison = bindingStatus
          ? comparePortalTrigger(bindingStatus.accelerator, bindingStatus.active_trigger)
          : "unprovable"}
        {@const overlayNote = overlayBlocker(typedAction)}
        {@const Icon = meta.icon}
        <section class="setting-row" aria-label={meta.title}>
          <div class="flex items-center gap-3">
            <span class="setting-icon">
              <Icon class="size-5" />
            </span>
            <div class="flex-1">
              <div class="flex items-center justify-between gap-4">
                <div>
                  <span class="text-foreground font-medium">{meta.title}</span>
                  <p class="text-foreground-muted text-xs">{meta.description}</p>
                </div>
                <button
                  type="button"
                  class="border-border bg-surface text-foreground hover:border-border-strong hover:bg-accent-soft font-mono shrink-0 whitespace-nowrap rounded-xl border px-3 py-2 text-xs transition-base {isRecording
                    ? 'border-accent'
                    : ''}"
                  disabled={isRecording}
                  onclick={() => startCapture(typedAction)}
                >
                  {#if isRecording}
                    <span class="text-accent">Naciśnij klawisz…</span>
                  {:else}
                    {prettyAccelerator(b?.accelerator)}
                  {/if}
                </button>
              </div>

              {#if bindingStatus}
                <div class="mt-2 flex flex-col items-start gap-1">
                  <Badge variant={statusBadgeVariant(bindingStatus.state)} size="sm">
                    {shortcutBindingStateLabel(bindingStatus.state)}
                  </Badge>
                  {#if showBindingReason(bindingStatus)}
                    <p
                      class="text-ui-meta leading-relaxed {bindingStatus.state === 'failed' ||
                      bindingStatus.state === 'unsupported'
                        ? 'text-warning/90'
                        : 'text-foreground-muted'}"
                    >
                      {translateShortcutReason(bindingStatus.reason)}
                    </p>
                  {/if}
                  {#if triggerNote}
                    <p
                      class="text-ui-meta leading-relaxed {triggerComparison === 'different'
                        ? 'text-warning'
                        : 'text-foreground-muted'}"
                    >
                      {triggerNote}
                    </p>
                  {/if}
                </div>
              {/if}

              {#if overlayNote}
                <p class="text-warning/90 mt-2 text-ui-meta leading-relaxed" role="note">
                  {overlayNote}
                  <a href={resolve(ROUTES.settingsOverlay)} class="underline underline-offset-2">
                    Szczegóły nakładki
                  </a>
                </p>
              {/if}
            </div>
          </div>
        </section>
      {/each}

      <!-- Reset -->
      <section class="setting-row">
        <div class="flex items-center gap-3">
          <span class="setting-icon">
            <RotateCcw class="size-5" />
          </span>
          <div class="flex-1">
            <div class="flex items-center justify-between gap-4">
              <div>
                <span class="text-foreground font-medium">Przywróć domyślne</span>
                <p class="text-foreground-muted text-xs">
                  PageUp / PageDown = głośność, Ctrl+Equal / Ctrl+Minus = tempo, Alt+D = nakładka.
                </p>
              </div>
              <Button
                variant="outline"
                size="sm"
                onclick={resetToDefaults}
                disabled={!isAnyChanged()}
              >
                <RotateCcw class="size-3.5" />
                Resetuj
              </Button>
            </div>
          </div>
        </div>
      </section>
    </div>
  {:else}
    <p class="text-foreground-muted text-sm">Ładowanie…</p>
  {/if}
</div>
