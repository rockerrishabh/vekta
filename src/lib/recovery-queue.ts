/**
 * Native recovery flush queue driver (M02.9 recovery-queue correctness).
 *
 * Owns scheduling/liveness only: exactly one drain loop runs at a time,
 * flush requests arriving during a drain are not lost, retryable IPC
 * failures retry with bounded backoff, and every asynchronous boundary
 * revalidates generation/document fencing before acknowledging.
 * Batch policy (RLC-01 simulation, checkpoint contents, native IPC,
 * engine acknowledgement) is injected by the shell via `RecoveryFlushDeps`.
 */
export interface RecoveryQueueContext {
  generation: string;
  documentId: string;
  engineToken: unknown;
}

export interface RecoveryBatchPreparation {
  crossed: boolean;
  undoAfter: number;
  redoAfter: number;
}

export interface RecoveryFlushDeps {
  isEnabled: () => boolean;
  captureContext: () => RecoveryQueueContext | null;
  isCurrent: (ctx: RecoveryQueueContext) => boolean;
  fetchRecordsJson: () => string;
  prepareBatch: (recordsJson: string) => RecoveryBatchPreparation;
  compact: (ctx: RecoveryQueueContext) => Promise<number | null>;
  append: (ctx: RecoveryQueueContext, recordsJson: string) => Promise<number>;
  ackAppended: (
    ctx: RecoveryQueueContext,
    revision: number,
    undoAfter: number,
    redoAfter: number,
  ) => boolean;
  ackCheckpoint: (ctx: RecoveryQueueContext, revision: number) => boolean;
  syncPending: () => void;
  setError: (message: string | null) => void;
  maybeCompact: () => Promise<void>;
  schedule: (fn: () => void, delayMs: number) => unknown;
}

export interface RecoveryFlushOptions {
  baseDelayMs?: number;
  maxDelayMs?: number;
  maxAttempts?: number;
}

const DEFAULT_BASE_DELAY_MS = 250;
const DEFAULT_MAX_DELAY_MS = 4_000;
const DEFAULT_MAX_ATTEMPTS = 5;

export class RecoveryFlushQueue {
  private running = false;
  private needed = false;
  private retryTimer: unknown = null;
  private attempts = 0;

  constructor(
    private readonly deps: RecoveryFlushDeps,
    private readonly options: RecoveryFlushOptions = {},
  ) {}

  flush(): void {
    if (!this.deps.isEnabled()) return;
    if (this.running || this.retryTimer !== null) {
      this.needed = true;
      return;
    }
    if (this.attempts >= this.maxAttempts()) this.attempts = 0;
    this.running = true;
    void this.drain();
  }

  private maxAttempts(): number {
    return this.options.maxAttempts ?? DEFAULT_MAX_ATTEMPTS;
  }

  private backoffDelay(attempt: number): number {
    const base = this.options.baseDelayMs ?? DEFAULT_BASE_DELAY_MS;
    const cap = this.options.maxDelayMs ?? DEFAULT_MAX_DELAY_MS;
    return Math.min(cap, base * 2 ** (attempt - 1));
  }

  private handleFailure(ctx: RecoveryQueueContext, error: unknown): "retry" | "blocked" | "stale" {
    if (!this.deps.isCurrent(ctx)) return "stale";
    this.attempts += 1;
    this.deps.setError(error instanceof Error ? error.message : String(error));
    if (this.attempts >= this.maxAttempts()) return "blocked";
    const delay = this.backoffDelay(this.attempts);
    this.retryTimer = this.deps.schedule(() => {
      this.retryTimer = null;
      this.flush();
    }, delay);
    return "retry";
  }

  private async drain(): Promise<void> {
    try {
      for (;;) {
        this.needed = false;
        const outcome = await this.processBatches();
        if (outcome !== "done") break;
        await this.deps.maybeCompact();
        if (!this.needed) break;
      }
    } finally {
      this.running = false;
      this.deps.syncPending();
    }
  }

  private async processBatches(): Promise<"done" | "retry" | "blocked" | "stale"> {
    for (;;) {
      const ctx = this.deps.captureContext();
      if (!ctx) return "stale";
      const recordsJson = this.deps.fetchRecordsJson();
      const records = JSON.parse(recordsJson) as unknown[];
      if (records.length === 0) return "done";

      const preparation = this.deps.prepareBatch(recordsJson);

      if (preparation.crossed) {
        const ckptRev = await this.deps.compact(ctx);
        if (ckptRev === null) {
          if (!this.deps.isCurrent(ctx)) return "stale";
          return this.handleFailure(ctx, new Error("recovery compaction failed"));
        }
        if (!this.deps.isCurrent(ctx)) return "stale";
        if (!this.deps.ackCheckpoint(ctx, ckptRev)) return "stale";
        this.attempts = 0;
        this.deps.setError(null);
        continue;
      }

      let ackedRevision: number;
      try {
        ackedRevision = await this.deps.append(ctx, recordsJson);
      } catch (error) {
        if (!this.deps.isCurrent(ctx)) return "stale";
        return this.handleFailure(ctx, error);
      }
      if (!this.deps.isCurrent(ctx)) return "stale";
      if (
        !this.deps.ackAppended(ctx, ackedRevision, preparation.undoAfter, preparation.redoAfter)
      ) {
        return "stale";
      }
      this.attempts = 0;
      this.deps.setError(null);
    }
  }
}
