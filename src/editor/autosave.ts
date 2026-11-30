// When to save (Phase 2 spec §2.6, plan §5.2): 2 s after the last change, at
// most every 10 s while typing goes on, and on flush (blur, switching documents,
// quit). Only dirty documents are saved. Failed saves retry with backoff.
import { toAppError, type AppError } from "../lib/ipc";

export const IDLE_MS = 2000;
export const MAX_WAIT_MS = 10_000;
export const RETRY_MS = [2000, 4000, 8000, 30_000];

export type SaveState =
  | { kind: "saved" }
  | { kind: "unsaved" }
  | { kind: "saving" }
  | { kind: "error"; error: AppError }
  /** The file changed on disk; the caller decides what to do, then calls `resume`. */
  | { kind: "conflict"; error: AppError };

export interface AutosaverDeps {
  save: () => Promise<void>;
  onState: (s: SaveState) => void;
  /** Runs after each failed save (not conflicts), to mirror the content somewhere safe. */
  onFailure?: (error: AppError) => void;
}

type Timer = ReturnType<typeof setTimeout>;

export class Autosaver {
  private version = 0;
  private savedVersion = 0;
  private idle: Timer | null = null;
  private maxWait: Timer | null = null;
  private retry: Timer | null = null;
  private failures = 0;
  private inFlight: Promise<boolean> | null = null;
  private paused = false;
  private disposed = false;

  constructor(private deps: AutosaverDeps) {}

  get dirty(): boolean {
    return this.version !== this.savedVersion;
  }

  changed(): void {
    if (this.disposed) return;
    this.version++;
    if (this.paused) return;
    if (!this.inFlight && this.failures === 0)
      this.deps.onState({ kind: "unsaved" });
    if (this.idle) clearTimeout(this.idle);
    this.idle = setTimeout(() => void this.flush(), IDLE_MS);
    this.maxWait ??= setTimeout(() => void this.flush(), MAX_WAIT_MS);
  }

  /** Saves now if dirty. Resolves true once nothing is left unsaved. */
  async flush(): Promise<boolean> {
    if (this.disposed || this.paused) return !this.dirty;
    while (this.inFlight) await this.inFlight;
    if (!this.dirty) return true;
    this.inFlight = this.run();
    try {
      return await this.inFlight;
    } finally {
      this.inFlight = null;
    }
  }

  /** Stops saving until `resume`, while the user settles a change made on disk. */
  pause(): void {
    this.paused = true;
    this.clearTimers();
  }

  /** Starts saving again after a conflict was settled. */
  resume(): void {
    this.paused = false;
    this.failures = 0;
    if (this.dirty) this.changedAgain();
    else this.deps.onState({ kind: "saved" });
  }

  /** Marks everything saved, after a reload replaced the content. */
  markClean(): void {
    this.savedVersion = this.version;
    this.clearTimers();
    this.failures = 0;
    if (!this.paused) this.deps.onState({ kind: "saved" });
  }

  dispose(): void {
    this.disposed = true;
    this.clearTimers();
  }

  private changedAgain() {
    this.deps.onState({ kind: "unsaved" });
    this.idle ??= setTimeout(() => void this.flush(), IDLE_MS);
  }

  private clearTimers() {
    for (const t of [this.idle, this.maxWait, this.retry])
      if (t) clearTimeout(t);
    this.idle = this.maxWait = this.retry = null;
  }

  private async run(): Promise<boolean> {
    this.clearTimers();
    const version = this.version;
    this.deps.onState({ kind: "saving" });
    try {
      await this.deps.save();
    } catch (e) {
      if (this.disposed) return false;
      const error = toAppError(e);
      if (error.code === "doc-conflict") {
        this.paused = true;
        this.deps.onState({ kind: "conflict", error });
        return false;
      }
      this.deps.onFailure?.(error);
      const delay = RETRY_MS[Math.min(this.failures, RETRY_MS.length - 1)];
      this.failures++;
      this.deps.onState({ kind: "error", error });
      this.retry = setTimeout(() => void this.flush(), delay);
      return false;
    }
    if (this.disposed) return true;
    this.failures = 0;
    this.savedVersion = version;
    if (this.dirty) {
      // Changes arrived during the save; `changed` has already set the timers.
      this.deps.onState({ kind: "unsaved" });
      this.idle ??= setTimeout(() => void this.flush(), IDLE_MS);
      this.maxWait ??= setTimeout(() => void this.flush(), MAX_WAIT_MS);
      return false;
    }
    this.deps.onState({ kind: "saved" });
    return true;
  }
}
