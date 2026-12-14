import { expect, test } from "@playwright/test";

import {
  RecoveryFlushQueue,
  type RecoveryFlushDeps,
  type RecoveryQueueContext,
} from "../../src/lib/recovery-queue";

// M02.9 recovery-queue correctness: deterministic mocked-IPC/scheduler
// tests for the five falsifiable liveness/fencing findings in the
// native recovery flush loop. The fake native append mirrors the real
// store contract verified in `src-tauri/src/storage.rs`: records are
// deduped by transaction id (identical retry is a no-op success) and
// records covered by a checkpoint snapshot reconcile to its revision.

interface Rec {
  txn: string;
  rev: number;
  kind: string;
}

class ManualScheduler {
  now = 0;
  private nextId = 1;
  private timers: Array<{ id: number; at: number; delay: number; fn: () => void }> = [];
  readonly delays: number[] = [];

  schedule = (fn: () => void, delay: number): unknown => {
    const id = this.nextId++;
    this.delays.push(delay);
    this.timers.push({ id, at: this.now + delay, delay, fn });
    return id;
  };

  get pendingCount(): number {
    return this.timers.length;
  }

  advance(ms: number): void {
    this.now += ms;
    for (;;) {
      const due = this.timers
        .filter((t) => t.at <= this.now)
        .sort((a, b) => a.at - b.at || a.id - b.id)[0];
      if (!due) return;
      this.timers = this.timers.filter((t) => t !== due);
      due.fn();
    }
  }
}

function deferred<T>() {
  let resolve!: (v: T) => void;
  let reject!: (e: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

async function tick(times = 12): Promise<void> {
  for (let i = 0; i < times; i++) {
    await Promise.resolve();
    await new Promise((r) => setImmediate(r));
  }
}

class Fake {
  scheduler = new ManualScheduler();
  engToken = { name: "engine-1" };
  generation = "g1";
  docId = "doc1";
  engDocId = "doc1";
  pending: Rec[] = [];
  persisted = new Map<string, number>();
  ackedDepths = { undo: 0, redo: 0 };
  syncCalls: number[] = [];
  errors: Array<string | null> = [];
  appendCalls = 0;
  compactCalls = 0;
  ackCalls = 0;
  appendDocIds: string[] = [];
  concurrentAppends = 0;
  maxConcurrentAppends = 0;
  crossed = false;
  appendImpl: (recs: Rec[]) => Promise<number> = async (recs) => this.persist(recs);
  compactImpl: () => Promise<number | null> = async () => this.liveRevision();
  maybeCompactImpl: () => Promise<void> = async () => {};

  liveRevision(): number {
    return this.pending.length ? this.pending[this.pending.length - 1].rev : this.persisted.size;
  }

  persist(recs: Rec[]): number {
    for (const r of recs) this.persisted.set(r.txn, r.rev);
    return Math.max(0, ...this.persisted.values());
  }

  ctx(): RecoveryQueueContext {
    return { generation: this.generation, documentId: this.docId, engineToken: this.engToken };
  }

  deps(): RecoveryFlushDeps {
    return {
      isEnabled: () => true,
      captureContext: () => this.ctx(),
      isCurrent: (c) =>
        c.generation === this.generation &&
        c.documentId === this.docId &&
        c.engineToken === this.engToken,
      fetchRecordsJson: () => JSON.stringify(this.pending),
      prepareBatch: (json) => {
        const recs = JSON.parse(json) as Rec[];
        return {
          crossed: this.crossed,
          undoAfter: this.ackedDepths.undo + recs.length,
          redoAfter: 0,
        };
      },
      compact: async () => {
        this.compactCalls++;
        return this.compactImpl();
      },
      append: async (c, json) => {
        this.appendCalls++;
        this.appendDocIds.push(c.documentId);
        this.concurrentAppends++;
        this.maxConcurrentAppends = Math.max(this.maxConcurrentAppends, this.concurrentAppends);
        try {
          return await this.appendImpl(JSON.parse(json) as Rec[]);
        } finally {
          this.concurrentAppends--;
        }
      },
      ackAppended: (_c, revision, undoAfter, redoAfter) => {
        this.ackCalls++;
        if (this.engDocId !== this.docId) return false;
        this.pending = this.pending.filter((r) => r.rev > revision);
        this.ackedDepths = { undo: undoAfter, redo: redoAfter };
        return true;
      },
      ackCheckpoint: (_c, revision) => {
        this.ackCalls++;
        if (this.engDocId !== this.docId) return false;
        this.pending = this.pending.filter((r) => r.rev > revision);
        this.ackedDepths = { undo: 10, redo: 0 };
        return true;
      },
      syncPending: () => {
        this.syncCalls.push(this.pending.length);
      },
      setError: (m) => {
        this.errors.push(m);
      },
      maybeCompact: () => this.maybeCompactImpl(),
      schedule: this.scheduler.schedule,
    };
  }

  queue(options?: { maxAttempts?: number }): RecoveryFlushQueue {
    return new RecoveryFlushQueue(this.deps(), {
      baseDelayMs: 250,
      maxDelayMs: 4_000,
      maxAttempts: options?.maxAttempts ?? 5,
      ...(options?.maxAttempts ? {} : {}),
    });
  }

  replaceSession(generation: string, docId: string, pending: Rec[]): void {
    this.generation = generation;
    this.docId = docId;
    this.engDocId = docId;
    this.pending = pending;
  }
}

const rec = (txn: string, rev: number, kind = "apply_transaction"): Rec => ({ txn, rev, kind });

test("finding 1: IPC append failure retries with backoff and eventually drains", async () => {
  const f = new Fake();
  f.pending = [rec("t1", 1), rec("t2", 2)];
  let failures = 2;
  f.appendImpl = async (recs) => {
    if (failures-- > 0) throw new Error("ipc unavailable");
    return f.persist(recs);
  };
  const q = f.queue();
  q.flush();
  await tick();
  expect(f.pending).toHaveLength(2);
  expect(f.scheduler.delays).toEqual([250]);
  f.scheduler.advance(250);
  await tick();
  expect(f.scheduler.delays).toEqual([250, 500]);
  f.scheduler.advance(500);
  await tick();
  expect(f.pending).toHaveLength(0);
  expect([...f.persisted.keys()].sort()).toEqual(["t1", "t2"]);
  expect(f.errors[f.errors.length - 1]).toBeNull();
});

test("finding 1: permanent IPC failure is bounded, observable, and stops", async () => {
  const f = new Fake();
  f.pending = [rec("t1", 1)];
  f.appendImpl = async () => {
    throw new Error("disk full");
  };
  const q = f.queue({ maxAttempts: 3 });
  q.flush();
  await tick();
  f.scheduler.advance(250);
  await tick();
  f.scheduler.advance(500);
  await tick();
  // Bounded: exactly maxAttempts appends, no timer left armed, error visible.
  expect(f.appendCalls).toBe(3);
  expect(f.scheduler.pendingCount).toBe(0);
  expect(f.errors).toContain("disk full");
  expect(f.pending).toHaveLength(1);
  expect(f.syncCalls[f.syncCalls.length - 1]).toBe(1);
  f.scheduler.advance(60_000);
  await tick();
  expect(f.appendCalls).toBe(3);
});

test("finding 2: failed boundary-crossing compaction retries without a new edit", async () => {
  const f = new Fake();
  f.crossed = true;
  f.pending = [rec("t1", 1, "undo"), rec("t2", 2)];
  let failures = 1;
  f.compactImpl = async () => {
    if (failures-- > 0) return null;
    return 2;
  };
  const q = f.queue();
  q.flush();
  await tick();
  expect(f.pending).toHaveLength(2);
  expect(f.scheduler.pendingCount).toBe(1);
  f.scheduler.advance(250);
  await tick();
  expect(f.compactCalls).toBe(2);
  expect(f.pending).toHaveLength(0);
});

test("finding 2: compaction contention (null while another compaction runs) is not lost", async () => {
  const f = new Fake();
  f.crossed = true;
  f.pending = [rec("t1", 1, "undo")];
  let contends = 1;
  f.compactImpl = async () => {
    if (contends-- > 0) return null;
    return 1;
  };
  const q = f.queue();
  q.flush();
  await tick();
  f.scheduler.advance(250);
  await tick();
  expect(f.pending).toHaveLength(0);
  expect(f.ackCalls).toBe(1);
});

test("finding 3: pending display synchronizes even when the session is replaced mid-append", async () => {
  const f = new Fake();
  f.pending = [rec("t1", 1)];
  const gate = deferred<number>();
  f.appendImpl = async (recs) => {
    const acked = await gate.promise;
    f.persist(recs);
    return acked;
  };
  const q = f.queue();
  q.flush();
  await tick();
  // Session replaced while the append is in flight: new document, no pending.
  f.replaceSession("g2", "doc2", []);
  gate.resolve(1);
  await tick();
  // No stale ack into the replacement session...
  expect(f.ackCalls).toBe(0);
  expect(f.ackedDepths).toEqual({ undo: 0, redo: 0 });
  // ...and the displayed count was synchronized from the new engine (0).
  expect(f.syncCalls[f.syncCalls.length - 1]).toBe(0);
});

test("finding 4: rejected acknowledgement does not advance depths or re-append in a loop", async () => {
  const f = new Fake();
  f.pending = [rec("t1", 1), rec("t2", 2)];
  // Engine document changed underneath the captured context (e.g. load
  // during switch before generation advanced): ack must be rejected.
  f.engDocId = "doc-other";
  const q = f.queue();
  q.flush();
  await tick();
  expect(f.ackCalls).toBe(1);
  expect(f.ackedDepths).toEqual({ undo: 0, redo: 0 });
  expect(f.appendCalls).toBe(1);
  expect(f.pending).toHaveLength(2);
});

test("finding 5: mutation during the trailing compaction await is not a lost wakeup", async () => {
  const f = new Fake();
  f.pending = [rec("t1", 1)];
  const gate = deferred<void>();
  let compactRuns = 0;
  f.maybeCompactImpl = async () => {
    compactRuns++;
    if (compactRuns === 1) await gate.promise;
  };
  const q = f.queue();
  q.flush();
  await tick();
  expect(f.pending).toHaveLength(0); // first batch drained
  // New mutation lands while maybeCompact is still awaited.
  f.pending = [rec("t2", 2)];
  q.flush();
  gate.resolve();
  await tick();
  expect(f.pending).toHaveLength(0);
  expect(f.persisted.get("t2")).toBe(2);
});

test("exactly one drain owner: concurrent kicks never overlap appends", async () => {
  const f = new Fake();
  f.pending = [rec("t1", 1)];
  const gate = deferred<number>();
  let first = true;
  f.appendImpl = async (recs) => {
    if (first) {
      first = false;
      const acked = await gate.promise;
      f.persist(recs);
      return acked;
    }
    return f.persist(recs);
  };
  const q = f.queue();
  q.flush();
  q.flush();
  q.flush();
  await tick();
  f.pending = [rec("t2", 2)];
  q.flush();
  gate.resolve(1);
  await tick();
  expect(f.maxConcurrentAppends).toBe(1);
  expect(f.pending).toHaveLength(0);
});

test("ambiguous append outcome: retry after lost response dedupes by transaction id", async () => {
  const f = new Fake();
  f.pending = [rec("t1", 1), rec("t2", 2)];
  let first = true;
  f.appendImpl = async (recs) => {
    const acked = f.persist(recs); // durable…
    if (first) {
      first = false;
      throw new Error("response lost"); // …but the response is lost
    }
    return acked;
  };
  const q = f.queue();
  q.flush();
  await tick();
  expect(f.persisted.size).toBe(2);
  f.scheduler.advance(250);
  await tick();
  expect(f.pending).toHaveLength(0);
  expect([...f.persisted.entries()].sort()).toEqual([
    ["t1", 1],
    ["t2", 2],
  ]);
});

test("retry fencing: a scheduled retry re-captures context and never appends stale records", async () => {
  const f = new Fake();
  f.pending = [rec("t1", 1)];
  let failFirst = true;
  f.appendImpl = async (recs) => {
    if (failFirst) {
      failFirst = false;
      throw new Error("ipc unavailable");
    }
    return f.persist(recs);
  };
  const q = f.queue();
  q.flush();
  await tick();
  expect(f.scheduler.pendingCount).toBe(1);
  // Session replaced before the retry fires: the stale doc1 records are
  // gone from the engine; the retry must drain doc2 under its fresh
  // context, never append doc1 records or ack into doc2.
  f.replaceSession("g2", "doc2", [rec("u1", 1)]);
  f.scheduler.advance(250);
  await tick();
  expect(f.appendDocIds).toEqual(["doc1", "doc2"]);
  expect([...f.persisted.keys()]).toEqual(["u1"]);
  expect(f.syncCalls[f.syncCalls.length - 1]).toBe(0);
});

test("no acknowledgement before durable persistence resolves", async () => {
  const f = new Fake();
  f.pending = [rec("t1", 1)];
  const gate = deferred<number>();
  f.appendImpl = async (recs) => {
    const acked = await gate.promise;
    f.persist(recs);
    return acked;
  };
  const q = f.queue();
  q.flush();
  await tick();
  expect(f.ackCalls).toBe(0);
  gate.resolve(1);
  await tick();
  expect(f.ackCalls).toBe(1);
  expect(f.pending).toHaveLength(0);
});
