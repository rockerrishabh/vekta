import type { EditorViewState } from "@/generated/editor-view";
import type { FileFingerprint, FsHandleLike, StoredFileBinding } from "@/lib/browserFiles";
import type { SaveVektaOutcome } from "@/lib/tauri-bridge";

/**
 * Save pipeline (M02.9 P8 tranche 1): the single serialized owner of
 * document persistence — native fenced save and browser save alike.
 *
 * Extracted from `EditorShell` with behaviour preserved exactly:
 * - single-owner save-queue admission (one queued task at a time);
 * - bounded in-task recovered-path access-denied retry (never a
 *   recursive re-enqueue, which deadlocked);
 * - native destination authorization via the picker, phase-classified
 *   structured errors, silent picker cancellation;
 * - browser File System Access semantics (handle retained by document,
 *   fingerprint + permission checks, mark_saved only after the writable
 *   stream closes, binding stored only after successful ack);
 * - Download Copy fallback that never claims saved state;
 * - external-file conflict surfacing without writing;
 * - captured-revision acknowledgement only after durable persistence,
 *   fenced by engine identity + session generation + document identity
 *   at every asynchronous boundary;
 * - dirty/recovery state transitions identical to the pre-extraction
 *   inline implementation.
 *
 * All shell-owned mutable state is reached through the explicit
 * `SavePipelineDeps` getters/setters below; the pipeline itself owns
 * only the save-lock promise. Recovery-journal *flush* scheduling is
 * not here — that remains `RecoveryFlushQueue`'s responsibility; this
 * module only acks already-durable revisions after a successful save.
 */

export type PendingFileConflict = {
  path: string;
  expectedFingerprint: string | null;
  currentFingerprint: string | null;
};

export type SaveRetryOptions = {
  targetPath?: string;
  expectedFingerprint?: string | null;
  overwriteConfirmed?: boolean;
  overwriteFingerprint?: string | null;
};

export const FILE_AUTOSAVE_IDLE_MS = 5000;

/** Structural subset of the WASM engine the pipeline uses. */
export interface SaveEngine {
  view_state_json(): string;
  export_document_json(): string;
  export_snapshot_json(path: string | null, createdAt: bigint | null): string;
  export_archive_bytes(createdAt: number | null): Uint8Array;
  mark_saved(revision: bigint, title: string | null): void;
  ack_journal_revision(documentId: string, revision: bigint): boolean;
}

export interface SaveNativeParams {
  path: string;
  documentJson: string;
  snapshotJson: string;
  existingCreatedAt: number | null;
  generation: string;
  expectedFingerprint: string | null;
  overwriteConfirmed: boolean;
  overwriteFingerprint: string | null;
}

export interface SavePipelineDeps {
  getEngine: () => SaveEngine | null;
  getGeneration: () => string;
  isCurrent: (engine: SaveEngine, generation: string, documentId: string) => boolean;
  commitInspector: () => void;
  cancelPendingAutosave: () => void;
  enqueueLifecycle: <T>(task: () => Promise<T>) => Promise<T>;
  isTauriRuntime: () => boolean;
  isAutosaveEnabled: () => boolean;
  getCurrentFilePath: () => string | null;
  setCurrentFilePath: (path: string | null) => void;
  getCurrentFileFingerprint: () => string | null;
  setCurrentFileFingerprint: (fingerprint: string | null) => void;
  getCreatedAt: () => number | null;
  setCreatedAt: (createdAt: number | null) => void;
  getRecoveredFilePath: () => string | null;
  setRecoveredFilePath: (path: string | null) => void;
  resetTxSinceCheckpoint: () => void;
  getLastCommittedAtMs: () => number;
  hasDegradedOriginal: () => boolean;
  /** Clears the save-conflict flag at the start of every attempt. */
  beginSaveAttempt: () => void;
  /** Records that the native save answered with a file conflict. */
  noteSaveConflict: () => void;
  setStatusError: (message: string | null) => void;
  setRecoveryError: (message: string | null) => void;
  setBrowserNotice: (message: string | null) => void;
  setPendingFileConflict: (conflict: PendingFileConflict | null) => void;
  setConfirmConflictReload: (value: boolean) => void;
  setShowRetireOriginalPrompt: (value: boolean) => void;
  syncView: (engine: SaveEngine) => void;
  pickSavePath: (defaultName: string) => Promise<string | null>;
  saveNative: (params: SaveNativeParams) => Promise<SaveVektaOutcome>;
  supportsFileSystemAccess: () => boolean;
  pickSaveHandle: (suggestedName: string) => Promise<FsHandleLike | null>;
  getStoredBinding: (documentId: string) => Promise<StoredFileBinding | null>;
  fingerprintOf: (handle: FsHandleLike) => Promise<FileFingerprint>;
  ensureWritePermission: (handle: FsHandleLike) => Promise<boolean>;
  writeToHandle: (handle: FsHandleLike, bytes: Uint8Array) => Promise<void>;
  storeBinding: (documentId: string, binding: StoredFileBinding) => Promise<void>;
  downloadCopy: (bytes: Uint8Array, suggestedName: string) => void;
  now: () => number;
}

export class SavePipeline {
  private saveLock: Promise<boolean> = Promise.resolve(true);

  constructor(private readonly deps: SavePipelineDeps) {}

  /** Single-owner admission: tasks run one at a time, in enqueue order. */
  private enqueueSave(task: () => Promise<boolean>): Promise<boolean> {
    const run = this.saveLock.then(task, task);
    this.saveLock = run.catch(() => false);
    return run;
  }

  async performSave(forceSaveAs: boolean): Promise<boolean> {
    this.deps.cancelPendingAutosave();
    this.deps.commitInspector();
    return this.deps.enqueueLifecycle(() => this.executeSerializedSave(forceSaveAs, false));
  }

  async executeSerializedSave(
    forceSaveAs: boolean,
    isAutosave: boolean,
    retryOptions?: SaveRetryOptions,
  ): Promise<boolean> {
    return this.enqueueSave(async () => {
      const deps = this.deps;
      deps.beginSaveAttempt();
      const eng = deps.getEngine();
      if (!eng) return false;
      const currentView = JSON.parse(eng.view_state_json()) as EditorViewState;
      const generationAtStart = deps.getGeneration();

      if (isAutosave) {
        if (
          !deps.isTauriRuntime() ||
          !deps.isAutosaveEnabled() ||
          !deps.getCurrentFilePath() ||
          !currentView.dirty
        ) {
          return false;
        }
        const elapsed = deps.now() - deps.getLastCommittedAtMs();
        if (elapsed < FILE_AUTOSAVE_IDLE_MS - 50) {
          return false;
        }
      }

      const isSameDocument = () => deps.isCurrent(eng, generationAtStart, currentView.document_id);

      if (!deps.isTauriRuntime()) {
        // Browser saving (M02.9 P2): File System Access where supported
        // (Save updates the retained handle; Save As rebinds only after
        // a successful close; mark_saved only after persistence), else
        // an explicitly labeled Download Copy that never claims saved.
        if (isAutosave || !isSameDocument()) return false;
        const capturedRevision = currentView.revision;
        const docId = currentView.document_id;
        const suggestedName = `${(currentView.title || "Untitled").replace(/[\\/:*?"<>|]/g, "_")}.vekta`;
        if (deps.supportsFileSystemAccess()) {
          try {
            let handle: FsHandleLike;
            if (forceSaveAs) {
              const picked = await deps.pickSaveHandle(suggestedName);
              if (!picked) return false; // cancelled: handle/dirty preserved
              handle = picked;
            } else {
              const binding = await deps.getStoredBinding(docId);
              if (binding) {
                const fp = await deps.fingerprintOf(binding.handle);
                if (fp.size !== binding.size || fp.lastModified !== binding.lastModified) {
                  deps.setStatusError(
                    `"${binding.handle.name}" changed outside Vekta. Use Save As to choose a destination.`,
                  );
                  return false;
                }
                if (!(await deps.ensureWritePermission(binding.handle))) {
                  deps.setStatusError(
                    `Permission denied for "${binding.handle.name}". Use Save As to choose a destination.`,
                  );
                  return false;
                }
                handle = binding.handle;
              } else {
                const picked = await deps.pickSaveHandle(suggestedName);
                if (!picked) return false; // cancelled first save: still untitled/dirty
                handle = picked;
              }
            }
            if (!isSameDocument()) return false;
            const bytes = eng.export_archive_bytes(deps.getCreatedAt());
            await deps.writeToHandle(handle, bytes); // resolves only after close
            if (!isSameDocument()) return false; // stale completion: never ack
            const fpAfter = await deps.fingerprintOf(handle);
            eng.mark_saved(BigInt(capturedRevision), null);
            eng.ack_journal_revision(docId, BigInt(capturedRevision));
            // Bind only after successful close + ack (Save As rebind
            // point); binding persistence failure is non-fatal.
            await deps.storeBinding(docId, { handle, ...fpAfter });
            const liveRevision = (JSON.parse(eng.view_state_json()) as EditorViewState).revision;
            if (liveRevision === capturedRevision) deps.resetTxSinceCheckpoint();
            deps.setRecoveryError(null);
            deps.setStatusError(null);
            deps.setCurrentFilePath(handle.name);
            deps.setCurrentFileFingerprint(`${fpAfter.size}:${fpAfter.lastModified}`);
            deps.setBrowserNotice(`Saved ${handle.name}`);
            deps.syncView(eng);
            return true;
          } catch (err) {
            deps.setStatusError(`Save failed: ${err instanceof Error ? err.message : String(err)}`);
            return false;
          }
        }
        // Download Copy fallback (unsupported browsers): downloads a
        // copy only — never marks saved, never acks as persisted.
        try {
          const bytes = eng.export_archive_bytes(deps.getCreatedAt());
          deps.downloadCopy(bytes, suggestedName);
          deps.setBrowserNotice(`Downloaded copy of ${suggestedName} (not saved)`);
          return false;
        } catch (err) {
          deps.setStatusError(err instanceof Error ? err.message : String(err));
          return false;
        }
      }

      // Bounded in-task retry loop (M02.9 P4): the recovered-path
      // access-denied retry re-enters target resolution (picker)
      // WITHIN this queued task — it must never re-enqueue, which
      // deadlocked (inner task chained on the outer task's own
      // promise). One explicit owner (this task) and at most one
      // retry. Picker execution lives inside the error boundary;
      // failures are classified by phase: picker / serialize /
      // persist. Cancellation (picker returns null) is silent and
      // leaves the document untouched.
      let targetPath = retryOptions?.targetPath ?? (forceSaveAs ? null : deps.getCurrentFilePath());
      let expectedFingerprint =
        retryOptions && "expectedFingerprint" in retryOptions
          ? (retryOptions.expectedFingerprint ?? null)
          : forceSaveAs
            ? null
            : deps.getCurrentFileFingerprint();
      let overwriteConfirmed = retryOptions?.overwriteConfirmed ?? false;
      let overwriteFingerprint = retryOptions?.overwriteFingerprint ?? null;
      for (let attempt = 0; attempt < 2; attempt++) {
        let phase: "picker" | "serialize" | "persist" = "picker";
        try {
          if (!targetPath) {
            if (isAutosave) {
              return false;
            }
            targetPath = await deps.pickSavePath(currentView.title || "Untitled");
            if (!targetPath) {
              // Canceled file picker leaves current document & undo history intact.
              return false;
            }
            if (!isSameDocument()) {
              return false;
            }
            expectedFingerprint = null;
          }

          phase = "serialize";
          const docJson = eng.export_document_json();
          const effectiveCreatedAt = forceSaveAs ? null : deps.getCreatedAt();
          const snapJson = eng.export_snapshot_json(
            targetPath,
            effectiveCreatedAt !== null ? BigInt(effectiveCreatedAt) : null,
          );
          phase = "persist";
          const saved = await deps.saveNative({
            path: targetPath,
            documentJson: docJson,
            snapshotJson: snapJson,
            existingCreatedAt: effectiveCreatedAt,
            generation: generationAtStart,
            expectedFingerprint,
            overwriteConfirmed,
            overwriteFingerprint,
          });
          if (saved.status === "conflict") {
            deps.noteSaveConflict();
            deps.setPendingFileConflict({
              path: targetPath,
              expectedFingerprint,
              currentFingerprint: saved.current_fingerprint,
            });
            deps.setStatusError(
              `Save was not written because "${targetPath}" changed outside Vekta. Choose Reload, Save As, or confirm Overwrite.`,
            );
            return false;
          }
          if (!isSameDocument()) {
            return false;
          }
          eng.mark_saved(BigInt(saved.saved.saved_revision), saved.saved.title);
          if (saved.status === "saved") {
            eng.ack_journal_revision(currentView.document_id, BigInt(saved.saved.saved_revision));
            deps.resetTxSinceCheckpoint();
            deps.setRecoveryError(null);
            deps.setStatusError(null);
          } else {
            deps.setRecoveryError(saved.warning);
            deps.setStatusError(
              `Saved "${saved.saved.path}" at revision ${saved.saved.saved_revision}, but recovery checkpointing failed: ${saved.warning}`,
            );
          }
          deps.setCreatedAt(saved.saved.created_at_unix_ms);
          deps.setCurrentFilePath(saved.saved.path);
          deps.setCurrentFileFingerprint(saved.fingerprint);
          deps.setRecoveredFilePath(null);
          deps.setPendingFileConflict(null);
          deps.setConfirmConflictReload(false);
          if (deps.hasDegradedOriginal()) {
            deps.setShowRetireOriginalPrompt(true);
          }
          deps.syncView(eng);
          return true;
        } catch (err) {
          const message = err instanceof Error ? err.message : String(err);
          if (message.includes("access denied") && targetPath === deps.getRecoveredFilePath()) {
            // S13: the historical recovered path is informational only and
            // is not an authorized save destination. Drop it as a target.
            // A manual save retries ONCE through the native dialog within
            // this same queued task (bounded loop above — never a
            // recursive re-enqueue, which deadlocked the save queue);
            // autosave silently stops targeting it (edits remain safe in
            // crash recovery).
            deps.setCurrentFilePath(null);
            deps.setCurrentFileFingerprint(null);
            if (!isAutosave && attempt === 0) {
              targetPath = null;
              expectedFingerprint = null;
              overwriteConfirmed = false;
              overwriteFingerprint = null;
              continue;
            }
            if (!isAutosave) {
              deps.setStatusError(
                `Save failed: access denied for "${targetPath}". Choose a different location.`,
              );
            }
            return false;
          }
          deps.setStatusError(
            phase === "picker"
              ? `Save dialog could not be opened: ${message}`
              : phase === "serialize"
                ? `Save failed while preparing the document: ${message}`
                : `Save failed: ${message}`,
          );
          return false;
        }
      } // for attempt loop (bounded retry; success/conflict return above)
      return false;
    });
  }
}
