import { expect, test } from "@playwright/test";

import type { EditorViewState } from "../../src/generated/editor-view";
import type { FsHandleLike } from "../../src/lib/browserFiles";
import {
  SavePipeline,
  type SaveEngine,
  type SaveNativeParams,
  type SavePipelineDeps,
} from "../../src/lib/save-pipeline";
import type { SaveVektaOutcome } from "../../src/lib/tauri-bridge";

// M02.9 P8 tranche 1: behaviour-preservation tests for the extracted
// save pipeline, over injected fakes (no shell, no Tauri, no DOM).

const view = (over: Partial<EditorViewState> = {}): EditorViewState =>
  ({
    document_id: "doc1",
    revision: 5,
    dirty: true,
    title: "Untitled",
    ...over,
  }) as unknown as EditorViewState;

class FakeEngine implements SaveEngine {
  v: EditorViewState = view();
  constructor(private readonly log: string[]) {}
  view_state_json(): string {
    return JSON.stringify(this.v);
  }
  export_document_json(): string {
    this.log.push("serialize:doc");
    return "{}";
  }
  export_snapshot_json(path: string | null): string {
    this.log.push(`serialize:snap:${path}`);
    return "{}";
  }
  export_archive_bytes(): Uint8Array {
    this.log.push("serialize:archive");
    return new Uint8Array([1, 2, 3]);
  }
  mark_saved(revision: bigint, title: string | null): void {
    this.log.push(`mark:${revision}:${title}`);
  }
  ack_journal_revision(documentId: string, revision: bigint): boolean {
    this.log.push(`ack:${documentId}:${revision}`);
    return true;
  }
}

const handle = (name = "bound.vekta"): FsHandleLike =>
  ({
    kind: "file",
    name,
    getFile: async () => new File([], name),
    createWritable: async () => ({ write: async () => {}, close: async () => {} }),
    queryPermission: async () => "granted",
    requestPermission: async () => "granted",
  }) as unknown as FsHandleLike;

class Fake {
  log: string[] = [];
  engine = new FakeEngine(this.log);
  generation = "g1";
  tauri = true;
  autosaveEnabled = true;
  currentPath: string | null = "/docs/a.vekta";
  fingerprint: string | null = "10:20";
  createdAt: number | null = 111;
  recoveredPath: string | null = null;
  lastCommittedAt = 1_000_000;
  nowMs = 1_000_000;
  degraded = false;
  statusError: string | null = null;
  recoveryError: string | null = null;
  browserNotice: string | null = null;
  conflict: unknown = undefined;
  txResets = 0;
  pickPathImpl: (title: string) => Promise<string | null> = async () => "/docs/picked.vekta";
  saveImpl: (params: SaveNativeParams) => Promise<SaveVektaOutcome> = async (p) => {
    this.log.push(`persist:${p.path}`);
    return {
      status: "saved",
      saved: {
        path: p.path,
        title: "a",
        saved_revision: 5,
        created_at_unix_ms: 222,
        updated_at_unix_ms: 333,
      },
      fingerprint: "99:88",
    };
  };
  supportsFs = false;
  pickHandleImpl: (name: string) => Promise<FsHandleLike | null> = async () =>
    handle("picked.vekta");
  binding: {
    handle: FsHandleLike;
    size: number;
    lastModified: number;
  } | null = null;
  fpImpl = async () => ({ size: 10, lastModified: 20 });
  permissionImpl = async () => true;
  lifecycleRuns = 0;

  deps(): SavePipelineDeps {
    return {
      getEngine: () => this.engine,
      getGeneration: () => this.generation,
      isCurrent: (eng, gen, doc) =>
        eng === this.engine && gen === this.generation && this.engine.v.document_id === doc,
      commitInspector: () => this.log.push("commit-inspector"),
      cancelPendingAutosave: () => this.log.push("cancel-autosave"),
      enqueueLifecycle: async (task) => {
        this.lifecycleRuns++;
        return task();
      },
      isTauriRuntime: () => this.tauri,
      isAutosaveEnabled: () => this.autosaveEnabled,
      getCurrentFilePath: () => this.currentPath,
      setCurrentFilePath: (p) => {
        this.currentPath = p;
      },
      getCurrentFileFingerprint: () => this.fingerprint,
      setCurrentFileFingerprint: (fp) => {
        this.fingerprint = fp;
      },
      getCreatedAt: () => this.createdAt,
      setCreatedAt: (v) => {
        this.createdAt = v;
      },
      getRecoveredFilePath: () => this.recoveredPath,
      setRecoveredFilePath: (p) => {
        this.recoveredPath = p;
      },
      resetTxSinceCheckpoint: () => {
        this.txResets++;
      },
      getLastCommittedAtMs: () => this.lastCommittedAt,
      hasDegradedOriginal: () => this.degraded,
      beginSaveAttempt: () => this.log.push("begin"),
      noteSaveConflict: () => this.log.push("note-conflict"),
      setStatusError: (m) => {
        this.statusError = m;
      },
      setRecoveryError: (m) => {
        this.recoveryError = m;
      },
      setBrowserNotice: (m) => {
        this.browserNotice = m;
      },
      setPendingFileConflict: (c) => {
        this.conflict = c;
        this.log.push(c ? "set-conflict" : "clear-conflict");
      },
      setConfirmConflictReload: () => {},
      setShowRetireOriginalPrompt: (v) => this.log.push(`retire-prompt:${v}`),
      syncView: () => this.log.push("sync-view"),
      pickSavePath: (t) => this.pickPathImpl(t),
      saveNative: (p) => this.saveImpl(p),
      supportsFileSystemAccess: () => this.supportsFs,
      pickSaveHandle: (n) => this.pickHandleImpl(n),
      getStoredBinding: async () => this.binding,
      fingerprintOf: () => this.fpImpl(),
      ensureWritePermission: () => this.permissionImpl(),
      writeToHandle: async (h) => {
        this.log.push(`write:${h.name}`);
      },
      storeBinding: async (_doc, b) => {
        this.log.push(`bind:${b.handle.name}`);
        this.binding = b;
      },
      downloadCopy: (bytes, name) => {
        this.log.push(`download:${name}:${bytes.length}`);
      },
      now: () => this.nowMs,
    };
  }

  pipeline(): SavePipeline {
    return new SavePipeline(this.deps());
  }
}

test("native save: persists, then marks saved, then acks captured revision, in order", async () => {
  const f = new Fake();
  const ok = await f.pipeline().executeSerializedSave(false, false);
  expect(ok).toBe(true);
  expect(f.log).toContain("persist:/docs/a.vekta");
  const persistAt = f.log.indexOf("persist:/docs/a.vekta");
  const markAt = f.log.findIndex((l) => l.startsWith("mark:"));
  const ackAt = f.log.findIndex((l) => l.startsWith("ack:"));
  expect(markAt).toBeGreaterThan(persistAt);
  expect(ackAt).toBeGreaterThan(markAt);
  expect(f.currentPath).toBe("/docs/a.vekta");
  expect(f.fingerprint).toBe("99:88");
  expect(f.createdAt).toBe(222);
  expect(f.txResets).toBe(1);
  expect(f.log).toContain("sync-view");
});

test("native picker cancellation leaves the document untouched", async () => {
  const f = new Fake();
  f.pickPathImpl = async () => null;
  const ok = await f.pipeline().executeSerializedSave(true, false);
  expect(ok).toBe(false);
  expect(f.log.some((l) => l.startsWith("persist:"))).toBe(false);
  expect(f.log.some((l) => l.startsWith("mark:"))).toBe(false);
  expect(f.statusError).toBeNull();
});

test("phase-classified errors: picker vs persist", async () => {
  const f1 = new Fake();
  f1.pickPathImpl = async () => {
    throw new Error("dialog boom");
  };
  expect(await f1.pipeline().executeSerializedSave(true, false)).toBe(false);
  expect(f1.statusError).toContain("Save dialog could not be opened: dialog boom");

  const f2 = new Fake();
  f2.saveImpl = async () => {
    throw new Error("disk boom");
  };
  expect(await f2.pipeline().executeSerializedSave(false, false)).toBe(false);
  expect(f2.statusError).toBe("Save failed: disk boom");
  expect(f2.log.some((l) => l.startsWith("ack:"))).toBe(false);
});

test("external-file conflict surfaces without writing, marking, or acking", async () => {
  const f = new Fake();
  f.saveImpl = async () => {
    f.log.push("persist:/docs/a.vekta");
    return { status: "conflict", current_fingerprint: "7:7" };
  };
  const ok = await f.pipeline().executeSerializedSave(false, false);
  expect(ok).toBe(false);
  expect(f.log).toContain("note-conflict");
  expect(f.conflict).toEqual({
    path: "/docs/a.vekta",
    expectedFingerprint: "10:20",
    currentFingerprint: "7:7",
  });
  expect(f.log.some((l) => l.startsWith("mark:"))).toBe(false);
  expect(f.statusError).toContain("changed outside Vekta");
});

test("saved-with-recovery-warning marks saved but does not ack, and stays observable", async () => {
  const f = new Fake();
  f.saveImpl = async (p) => ({
    status: "saved_with_recovery_warning",
    saved: {
      path: p.path,
      title: "a",
      saved_revision: 5,
      created_at_unix_ms: 222,
      updated_at_unix_ms: 333,
    },
    fingerprint: "99:88",
    warning: "checkpoint failed: io",
  });
  const ok = await f.pipeline().executeSerializedSave(false, false);
  expect(ok).toBe(true);
  expect(f.log.some((l) => l.startsWith("mark:"))).toBe(true);
  expect(f.log.some((l) => l.startsWith("ack:"))).toBe(false);
  expect(f.recoveryError).toBe("checkpoint failed: io");
  expect(f.statusError).toContain("recovery checkpointing failed");
});

test("generation change during persist fences mark/ack (no stale acknowledgement)", async () => {
  const f = new Fake();
  f.saveImpl = async (p) => {
    f.generation = "g2"; // session replaced mid-save
    return {
      status: "saved",
      saved: {
        path: p.path,
        title: "a",
        saved_revision: 5,
        created_at_unix_ms: 222,
        updated_at_unix_ms: 333,
      },
      fingerprint: "99:88",
    };
  };
  const ok = await f.pipeline().executeSerializedSave(false, false);
  expect(ok).toBe(false);
  expect(f.log.some((l) => l.startsWith("mark:"))).toBe(false);
  expect(f.log.some((l) => l.startsWith("ack:"))).toBe(false);
});

test("S13 recovered-path access denied: manual save retries once via picker in the same task", async () => {
  const f = new Fake();
  f.currentPath = "/old/recovered.vekta";
  f.recoveredPath = "/old/recovered.vekta";
  let calls = 0;
  f.saveImpl = async (p) => {
    calls++;
    f.log.push(`persist:${p.path}`);
    if (calls === 1) throw new Error("access denied (os error 5)");
    return {
      status: "saved",
      saved: {
        path: p.path,
        title: "picked",
        saved_revision: 5,
        created_at_unix_ms: 222,
        updated_at_unix_ms: 333,
      },
      fingerprint: "55:66",
    };
  };
  const ok = await f.pipeline().executeSerializedSave(false, false);
  expect(ok).toBe(true);
  expect(f.log.filter((l) => l.startsWith("persist:"))).toEqual([
    "persist:/old/recovered.vekta",
    "persist:/docs/picked.vekta",
  ]);
  expect(f.currentPath).toBe("/docs/picked.vekta");
});

test("S13 autosave access denied: no retry, no picker, silent stop targeting the path", async () => {
  const f = new Fake();
  f.currentPath = "/old/recovered.vekta";
  f.recoveredPath = "/old/recovered.vekta";
  f.lastCommittedAt = f.nowMs - 10_000; // idle long enough for autosave eligibility
  f.saveImpl = async () => {
    throw new Error("access denied (os error 5)");
  };
  let pickerCalls = 0;
  f.pickPathImpl = async () => {
    pickerCalls++;
    return "/docs/picked.vekta";
  };
  const ok = await f.pipeline().executeSerializedSave(false, true);
  expect(ok).toBe(false);
  expect(pickerCalls).toBe(0);
  expect(f.currentPath).toBeNull();
  expect(f.statusError).toBeNull();
});

test("autosave eligibility: clean document and too-recent edits do not persist", async () => {
  const clean = new Fake();
  clean.engine.v = view({ dirty: false });
  expect(await clean.pipeline().executeSerializedSave(false, true)).toBe(false);
  expect(clean.log.some((l) => l.startsWith("persist:"))).toBe(false);

  const recent = new Fake();
  recent.lastCommittedAt = recent.nowMs - 100;
  expect(await recent.pipeline().executeSerializedSave(false, true)).toBe(false);
  expect(recent.log.some((l) => l.startsWith("persist:"))).toBe(false);
});

test("browser FSAccess with binding: fingerprint gate, write, then mark/ack/bind in order", async () => {
  const f = new Fake();
  f.tauri = false;
  f.supportsFs = true;
  f.binding = { handle: handle("bound.vekta"), size: 10, lastModified: 20 };
  const ok = await f.pipeline().executeSerializedSave(false, false);
  expect(ok).toBe(true);
  const writeAt = f.log.indexOf("write:bound.vekta");
  const markAt = f.log.findIndex((l) => l.startsWith("mark:"));
  const ackAt = f.log.findIndex((l) => l.startsWith("ack:"));
  const bindAt = f.log.indexOf("bind:bound.vekta");
  expect(writeAt).toBeGreaterThanOrEqual(0);
  expect(markAt).toBeGreaterThan(writeAt);
  expect(ackAt).toBeGreaterThan(markAt);
  expect(bindAt).toBeGreaterThan(ackAt);
  expect(f.browserNotice).toBe("Saved bound.vekta");
  expect(f.currentPath).toBe("bound.vekta");
});

test("browser binding fingerprint mismatch refuses to write", async () => {
  const f = new Fake();
  f.tauri = false;
  f.supportsFs = true;
  f.binding = { handle: handle("bound.vekta"), size: 999, lastModified: 20 };
  const ok = await f.pipeline().executeSerializedSave(false, false);
  expect(ok).toBe(false);
  expect(f.log.some((l) => l.startsWith("write:"))).toBe(false);
  expect(f.statusError).toContain("changed outside Vekta");
});

test("browser Save As cancellation preserves handle binding and dirty state", async () => {
  const f = new Fake();
  f.tauri = false;
  f.supportsFs = true;
  f.pickHandleImpl = async () => null;
  const ok = await f.pipeline().executeSerializedSave(true, false);
  expect(ok).toBe(false);
  expect(f.log.some((l) => l.startsWith("write:"))).toBe(false);
  expect(f.log.some((l) => l.startsWith("bind:"))).toBe(false);
});

test("Download Copy fallback downloads but never marks saved or acks", async () => {
  const f = new Fake();
  f.tauri = false;
  f.supportsFs = false;
  const ok = await f.pipeline().executeSerializedSave(false, false);
  expect(ok).toBe(false);
  expect(f.log.some((l) => l.startsWith("download:"))).toBe(true);
  expect(f.log.some((l) => l.startsWith("mark:"))).toBe(false);
  expect(f.log.some((l) => l.startsWith("ack:"))).toBe(false);
  expect(f.browserNotice).toContain("(not saved)");
});

test("single-owner queue: concurrent saves serialize (max one persist in flight)", async () => {
  const f = new Fake();
  let inFlight = 0;
  let maxInFlight = 0;
  let release!: () => void;
  const gate = new Promise<void>((r) => {
    release = r;
  });
  f.saveImpl = async (p) => {
    inFlight++;
    maxInFlight = Math.max(maxInFlight, inFlight);
    await gate;
    inFlight--;
    return {
      status: "saved",
      saved: {
        path: p.path,
        title: "a",
        saved_revision: 5,
        created_at_unix_ms: 222,
        updated_at_unix_ms: 333,
      },
      fingerprint: "99:88",
    };
  };
  const pipe = f.pipeline();
  const first = pipe.executeSerializedSave(false, false);
  const second = pipe.executeSerializedSave(false, false);
  await new Promise((r) => setImmediate(r));
  release();
  expect(await first).toBe(true);
  expect(await second).toBe(true);
  expect(maxInFlight).toBe(1);
});

test("performSave cancels autosave, commits inspector, and runs through the lifecycle queue", async () => {
  const f = new Fake();
  const ok = await f.pipeline().performSave(false);
  expect(ok).toBe(true);
  expect(f.lifecycleRuns).toBe(1);
  expect(f.log.indexOf("cancel-autosave")).toBeLessThan(f.log.indexOf("commit-inspector"));
  expect(f.log.indexOf("commit-inspector")).toBeLessThan(
    f.log.findIndex((l) => l.startsWith("persist:")),
  );
});
