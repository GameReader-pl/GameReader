import { commands, events } from "#lib/bindings.ts";
import type {
  CaptureTarget,
  LogLine,
  PortalCaptureReleased,
  SessionId,
  SessionStatus,
  SubtitleSource,
  VoicePack,
  VoicePackId,
} from "#lib/bindings.ts";
import { destructive } from "#lib/stores/toast.svelte.ts";
import {
  captureTargetLabel,
  readSessionLogReference,
  rememberSessionLog,
  type SessionLogReference,
} from "./session-log-reference";

type UnlistenFn = () => void;
type UnlistenPromise = Promise<UnlistenFn>;

const MAX_LINES = 5000;
/** Debounce window for tail re-reads when a live event arrives. The
 * per-session JSONL writer is async, so the line corresponding to a Tauri
 * event lands a few milliseconds after the event fires — debouncing avoids
 * racing the writer and missing the new line on the first re-read. */
const TAIL_RELOAD_DEBOUNCE_MS = 250;

class SessionStore {
  status = $state<SessionStatus>("Idle");
  voicePackId = $state<VoicePackId | null>(null);
  voicePackName = $state<string | null>(null);
  source = $state<SubtitleSource | null>(null);
  captureLabel = $state<string | null>(null);
  sessionId = $state<SessionId | null>(null);
  logPath = $state<string | null>(null);
  /** Structured log lines from the per-session JSONL file. Ordered
   * oldest-first. Capped at {@link MAX_LINES}. */
  lines = $state<LogLine[]>([]);
  logLoading = $state(false);
  logError = $state(false);
  providerError = $state<string | null>(null);
  /**
   * Whether the active session has ended and no more live events will arrive.
   * Lets the log viewer display a "session ended" footer.
   */
  ended = $state(false);
  /**
   * Exact portal handle the native session lifecycle released after a stop or
   * failed start. The session page drops a matching setup target; the backend
   * released it even when the main webview was already destroyed.
   */
  portalRelease = $state<PortalCaptureReleased | null>(null);
  /**
   * Every portal handle released during this app run. Terminal outcomes can
   * arrive in bursts (for example a failed start immediately followed by a
   * stop), and the page must still invalidate the older matching handle rather
   * than seeing only the last event. IDs are opaque UUIDs and are never reused.
   */
  releasedPortalTargets = $state<ReadonlySet<string>>(new Set());
  hydrated = $state(false);
  /** Whether a session is starting or running. */
  active = $derived(
    this.status === "LoadingVoicePack" ||
      this.status === "InitializingAudio" ||
      this.status === "Listening",
  );
  #unlisteners: Array<{ promise: UnlistenPromise }> = [];
  #reloadTimer: ReturnType<typeof setTimeout> | null = null;
  #logRead: { queued: boolean } | null = null;
  #startingContext: Pick<SessionLogReference, "packName" | "source" | "targetLabel"> | null = null;

  async start(
    pack: Pick<VoicePack, "id" | "name">,
    source: SubtitleSource,
    target: CaptureTarget,
    language: string | null,
    targetLabel = captureTargetLabel(target),
  ): Promise<void> {
    const context = { packName: pack.name, source, targetLabel };
    this.#startingContext = context;
    try {
      await commands.startSession(pack.id, source, target, language);
    } finally {
      if (this.#startingContext === context) this.#startingContext = null;
    }
  }

  async hydrate(): Promise<void> {
    if (this.hydrated) return;
    this.#unlisteners.push(
      {
        promise: events.sessionStatusChanged.listen((e) => {
          this.status = e.payload;
        }),
      },
      {
        promise: events.sessionStarted.listen((e) => {
          this.#openLog(
            {
              id: e.payload.session_id,
              path: e.payload.log_path,
              packName: this.#startingContext?.packName ?? null,
              source: this.#startingContext?.source ?? null,
              targetLabel: this.#startingContext?.targetLabel ?? null,
            },
            false,
          );
          void this.reloadLog();
        }),
      },
      {
        promise: events.sessionEnded.listen((e) => {
          if (e.payload.session_id === this.sessionId) {
            this.ended = true;
            void this.reloadLog();
          }
        }),
      },
      {
        promise: events.subtitleDetected.listen(() => this.#scheduleReload()),
      },
      {
        promise: events.clipPlayed.listen(() => this.#scheduleReload()),
      },
      {
        promise: events.portalCaptureReleased.listen((e) => this.recordPortalRelease(e.payload)),
      },
      {
        promise: events.providerError.listen((e) => {
          this.#scheduleReload();
          this.providerError = e.payload.message;
          // The session log is only on /session, but a provider that fails takes the whole
          // session down silently — the status stays "Listening". Toast it so the reason
          // (a declined UAC prompt, "restart the game", …) reaches the user wherever they are.
          destructive("Błąd sesji", e.payload.message);
        }),
      },
    );

    try {
      const state = await commands.getSessionState();
      if (!this.sessionId) {
        const saved = readSessionLogReference();
        if (state) {
          this.status = state.status;
          this.voicePackId = state.voice_pack_id;
          this.#openLog(
            {
              id: state.session_id,
              path: state.log_path,
              packName: state.voice_pack_name,
              source: state.source,
              targetLabel: saved?.id === state.session_id ? saved.targetLabel : null,
            },
            false,
          );
          await this.reloadLog();
        } else if (saved) {
          this.#openLog(saved, true);
        }
      }
    } catch (e) {
      console.warn("session hydrate: failed to re-hydrate", e);
    }

    this.hydrated = true;
  }

  /**
   * Records a terminal release reported by the native session lifecycle.
   *
   * The handle is invalid whether or not the compositor close succeeded, so
   * the page must stop offering it either way. The toast adds the recovery
   * step because the user has to select a source again before the next start.
   */
  recordPortalRelease(release: PortalCaptureReleased): void {
    this.releasedPortalTargets = new Set([...this.releasedPortalTargets, release.id]);
    this.portalRelease = release;
    if (release.error) {
      destructive(
        "Nie udało się zwolnić źródła przechwytywania",
        `${release.error} — wybierz źródło ponownie przed następną sesją.`,
      );
    }
  }

  wasPortalTargetReleased(id: string): boolean {
    return this.releasedPortalTargets.has(id);
  }

  clearLog(): void {
    this.lines = [];
  }

  async dispose(): Promise<void> {
    const pending = this.#unlisteners;
    this.#unlisteners = [];
    this.#logRead = null;
    this.logLoading = false;
    if (this.#reloadTimer !== null) {
      clearTimeout(this.#reloadTimer);
      this.#reloadTimer = null;
    }
    for (const { promise } of pending) {
      const unlisten = await promise;
      unlisten();
    }
  }

  #scheduleReload(): void {
    if (this.#reloadTimer !== null) return;
    this.#reloadTimer = setTimeout(() => {
      this.#reloadTimer = null;
      void this.reloadLog();
    }, TAIL_RELOAD_DEBOUNCE_MS);
  }

  #openLog(ref: SessionLogReference, ended: boolean): void {
    this.#logRead = null;
    this.sessionId = ref.id;
    this.logPath = ref.path;
    this.voicePackName = ref.packName;
    this.source = ref.source;
    this.captureLabel = ref.targetLabel;
    this.ended = ended;
    this.lines = [];
    this.logLoading = false;
    this.logError = false;
    this.providerError = null;
    rememberSessionLog(ref);
  }

  async reloadLog(): Promise<void> {
    const sessionId = this.sessionId;
    if (!sessionId) return;
    if (this.#logRead) {
      this.#logRead.queued = true;
      return;
    }

    // Keep one read in flight so steady detections cannot starve the viewer.
    // An event received during a read requests one trailing refresh.
    const read = { queued: false };
    this.#logRead = read;
    this.logLoading = true;
    do {
      read.queued = false;
      try {
        const loaded = await commands.readSessionLog(sessionId, { tailLines: MAX_LINES });
        if (read !== this.#logRead) return;
        this.lines = loaded;
        this.logError = false;
      } catch {
        if (read !== this.#logRead) return;
        this.logError = true;
      }
    } while (read.queued);
    this.#logRead = null;
    this.logLoading = false;
  }
}

export const sessionStore = new SessionStore();
