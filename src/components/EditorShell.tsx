import {
  Clock,
  Cpu,
  FilePlus2,
  FolderOpen,
  Frame,
  Gpu,
  MousePointer2,
  Redo2,
  Save,
  SaveAll,
  Square,
  Undo2,
} from "lucide-react";
import { useCallback, useEffect, useRef, useState } from "react";

import {
  type ActiveBackend,
  type CanvasTool,
  EditorCanvas,
  type EditorCanvasHandle,
  type RendererPreference,
} from "@/components/EditorCanvas";
import { InspectorPanel, type InspectorTransformPatch } from "@/components/InspectorPanel";
import { LayersPanel } from "@/components/LayersPanel";
import { PageBar } from "@/components/PageBar";
import { PanelResizeHandle } from "@/components/PanelResizeHandle";
import { VektaMark } from "@/components/VektaMark";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Tooltip, TooltipContent, TooltipProvider, TooltipTrigger } from "@/components/ui/tooltip";
import type { EditorCommand, Transaction } from "@/generated/editor-command";
import type { EditorViewState } from "@/generated/editor-view";
import {
  DEFAULT_INSPECTOR_WIDTH,
  DEFAULT_LAYERS_WIDTH,
  INSPECTOR_WIDTH_STORAGE_KEY,
  LAYERS_WIDTH_STORAGE_KEY,
  MAX_INSPECTOR_WIDTH,
  MAX_LAYERS_WIDTH,
  MIN_INSPECTOR_WIDTH,
  MIN_LAYERS_WIDTH,
  readStoredPanelWidth,
  resolvePanelWidths,
  writeStoredPanelWidth,
} from "@/lib/panel-layout";
import {
  armCloseGuardNative,
  confirmCloseWindowNative,
  isTauriRuntime,
  onCloseRequestedNative,
  openVektaDocumentNative,
  type PendingRecoveryPayload,
  pickOpenVektaPath,
  pickSaveVektaPath,
  recoveryAppendRecordsNative,
  recoveryCheckPendingNative,
  recoveryCompactCheckpointNative,
  recoveryInitSnapshotNative,
  recoveryRetireDocumentNative,
  saveVektaDocumentNative,
  setWindowTitleNative,
} from "@/lib/tauri-bridge";
import initWasm, { VektaWasmEngine } from "@/wasm-pkg/vekta_wasm";

type PendingIntent = { kind: "new" } | { kind: "open" } | { kind: "close" };

const RECOVERY_COMPACTION_TX_INTERVAL = 25;
const FILE_AUTOSAVE_IDLE_MS = 5000;

function resolveInitialRendererPreference(): RendererPreference {
  if (typeof window === "undefined") return "auto";
  const param = new URLSearchParams(window.location.search).get("renderer")?.trim().toLowerCase();
  return param === "cpu" ? "cpu" : "auto";
}

export function EditorShell() {
  const [engine, setEngine] = useState<VektaWasmEngine | null>(null);
  const [view, setView] = useState<EditorViewState | null>(null);
  const [tool, setTool] = useState<CanvasTool>("select");
  const [renderPref, setRenderPref] = useState<RendererPreference>(
    resolveInitialRendererPreference,
  );
  const [activeBackend, setActiveBackend] = useState<ActiveBackend>("initializing");
  const [fallbackReason, setFallbackReason] = useState<string | null>(null);

  const [currentFilePath, setCurrentFilePath] = useState<string | null>(null);
  const [createdAtUnixMs, setCreatedAtUnixMs] = useState<number | null>(null);
  const [recoveryPendingCount, setRecoveryPendingCount] = useState<number>(0);
  const [recoveryError, setRecoveryError] = useState<string | null>(null);
  const [statusError, setStatusError] = useState<string | null>(null);

  const [dirtyGuardIntent, setDirtyGuardIntent] = useState<PendingIntent | null>(null);
  const [pendingRecovery, setPendingRecovery] = useState<PendingRecoveryPayload | null>(null);
  const [spacePressed, setSpacePressed] = useState<boolean>(false);
  const [autosaveEnabled, setAutosaveEnabled] = useState<boolean>(false);
  const [preferredLayersWidth, setPreferredLayersWidth] = useState<number>(() =>
    readStoredPanelWidth(
      LAYERS_WIDTH_STORAGE_KEY,
      DEFAULT_LAYERS_WIDTH,
      MIN_LAYERS_WIDTH,
      MAX_LAYERS_WIDTH,
    ),
  );
  const [preferredInspectorWidth, setPreferredInspectorWidth] = useState<number>(() =>
    readStoredPanelWidth(
      INSPECTOR_WIDTH_STORAGE_KEY,
      DEFAULT_INSPECTOR_WIDTH,
      MIN_INSPECTOR_WIDTH,
      MAX_INSPECTOR_WIDTH,
    ),
  );
  const [workspaceEl, setWorkspaceEl] = useState<HTMLDivElement | null>(null);
  const [workspaceWidth, setWorkspaceWidth] = useState<number>(() =>
    typeof window !== "undefined" ? window.innerWidth : 1280,
  );

  const recoveryQueueRunningRef = useRef(false);
  const recoveryFlushNeededRef = useRef(false);
  const recoveryCompactionRunningRef = useRef(false);
  const txSinceCheckpointRef = useRef(0);
  const lastRevisionTrackedRef = useRef(0);
  const lastCommittedAtMsRef = useRef(0);
  const autosaveTimerRef = useRef<number | null>(null);
  const autosaveEnabledRef = useRef(false);
  const createdAtUnixMsRef = useRef<number | null>(null);
  const saveLockRef = useRef<Promise<boolean>>(Promise.resolve(false));
  const engineRef = useRef<VektaWasmEngine | null>(null);
  const currentFilePathRef = useRef<string | null>(null);
  const commitInspectorRef = useRef<(() => void) | null>(null);
  const canvasHandleRef = useRef<EditorCanvasHandle | null>(null);

  useEffect(() => {
    currentFilePathRef.current = currentFilePath;
  }, [currentFilePath]);

  useEffect(() => {
    createdAtUnixMsRef.current = createdAtUnixMs;
  }, [createdAtUnixMs]);

  useEffect(() => {
    autosaveEnabledRef.current = autosaveEnabled;
  }, [autosaveEnabled]);

  useEffect(() => {
    if (!workspaceEl) return;
    const observer = new ResizeObserver((entries) => {
      const entry = entries[0];
      if (!entry) return;
      setWorkspaceWidth(entry.contentRect.width);
    });
    observer.observe(workspaceEl);
    return () => observer.disconnect();
  }, [workspaceEl]);

  const { layersWidth, inspectorWidth, maxLayersForDrag, maxInspectorForDrag } = resolvePanelWidths(
    {
      preferredLayers: preferredLayersWidth,
      preferredInspector: preferredInspectorWidth,
      workspaceWidth,
    },
  );

  const updateLayersWidth = useCallback((nextWidth: number) => {
    setPreferredLayersWidth(nextWidth);
    writeStoredPanelWidth(LAYERS_WIDTH_STORAGE_KEY, nextWidth);
  }, []);

  const updateInspectorWidth = useCallback((nextWidth: number) => {
    setPreferredInspectorWidth(nextWidth);
    writeStoredPanelWidth(INSPECTOR_WIDTH_STORAGE_KEY, nextWidth);
  }, []);

  const cancelPendingAutosave = useCallback(() => {
    if (autosaveTimerRef.current !== null) {
      window.clearTimeout(autosaveTimerRef.current);
      autosaveTimerRef.current = null;
    }
  }, []);

  const enqueueSave = useCallback((task: () => Promise<boolean>): Promise<boolean> => {
    const run = saveLockRef.current.then(task, task);
    saveLockRef.current = run.catch(() => false);
    return run;
  }, []);

  const syncViewFromEngine = useCallback((eng: VektaWasmEngine) => {
    const parsed = JSON.parse(eng.view_state_json()) as EditorViewState;
    setView(parsed);
    setRecoveryPendingCount(eng.pending_journal_count());
    canvasHandleRef.current?.syncCamera();
    return parsed;
  }, []);

  const maybeCompactRecovery = useCallback(async () => {
    const eng = engineRef.current;
    if (!eng || !isTauriRuntime()) return;
    if (recoveryCompactionRunningRef.current) return;
    if (txSinceCheckpointRef.current < RECOVERY_COMPACTION_TX_INTERVAL) return;

    recoveryCompactionRunningRef.current = true;
    const prevCount = txSinceCheckpointRef.current;
    try {
      const currentView = JSON.parse(eng.view_state_json()) as EditorViewState;
      const ckptRev = currentView.revision;
      const createdAt = createdAtUnixMsRef.current;
      const snapshotJson = eng.export_snapshot_json(
        currentFilePathRef.current,
        createdAt !== null ? BigInt(createdAt) : null,
      );
      txSinceCheckpointRef.current = 0;
      await recoveryCompactCheckpointNative(ckptRev, snapshotJson);
      setRecoveryError(null);
    } catch (err) {
      txSinceCheckpointRef.current = Math.max(txSinceCheckpointRef.current, prevCount);
      setRecoveryError(err instanceof Error ? err.message : String(err));
    } finally {
      recoveryCompactionRunningRef.current = false;
    }
  }, []);

  const flushRecoveryQueue = useCallback(async () => {
    const eng = engineRef.current;
    if (!eng || !isTauriRuntime()) return;
    if (recoveryQueueRunningRef.current) {
      recoveryFlushNeededRef.current = true;
      return;
    }
    recoveryQueueRunningRef.current = true;
    try {
      do {
        recoveryFlushNeededRef.current = false;
        const recordsJson = eng.unacked_journal_records_json();
        const records = JSON.parse(recordsJson) as unknown[];
        if (records.length === 0) break;

        const targetDocId = (JSON.parse(eng.view_state_json()) as EditorViewState).document_id;
        const ackedRevision = await recoveryAppendRecordsNative(targetDocId, recordsJson);
        eng.ack_journal_revision(targetDocId, BigInt(ackedRevision));
        setRecoveryPendingCount(eng.pending_journal_count());
        setRecoveryError(null);
      } while (recoveryFlushNeededRef.current);
      await maybeCompactRecovery();
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err);
      setRecoveryError(msg);
      setRecoveryPendingCount(eng.pending_journal_count());
    } finally {
      recoveryQueueRunningRef.current = false;
    }
  }, [maybeCompactRecovery]);

  const initNativeRecoverySnapshot = useCallback(
    async (eng: VektaWasmEngine, filePath: string | null, createdAt: number | null) => {
      if (!isTauriRuntime()) return;
      try {
        const snapshotJson = eng.export_snapshot_json(
          filePath,
          createdAt !== null ? BigInt(createdAt) : null,
        );
        await recoveryInitSnapshotNative(snapshotJson);
        setRecoveryError(null);
      } catch (err) {
        setRecoveryError(err instanceof Error ? err.message : String(err));
      }
    },
    [],
  );

  // Initialize WASM engine and check crash recovery on mount
  useEffect(() => {
    let disposed = false;
    async function boot() {
      await initWasm();
      if (disposed) return;
      const eng = new VektaWasmEngine();
      engineRef.current = eng;
      setEngine(eng);
      syncViewFromEngine(eng);

      await armCloseGuardNative(true);
      try {
        const pending = await recoveryCheckPendingNative();
        if (disposed) return;

        if (pending) {
          setPendingRecovery(pending);
        } else {
          await initNativeRecoverySnapshot(eng, null, null);
        }
      } catch (err) {
        if (disposed) return;
        const msg = err instanceof Error ? err.message : String(err);
        // Surface the recovery failure without overwriting existing recovery metadata on disk.
        setRecoveryError(msg);
        setStatusError(`Failed checking crash recovery: ${msg}`);
      }
    }
    void boot();
    return () => {
      disposed = true;
    };
  }, [initNativeRecoverySnapshot, syncViewFromEngine]);

  // Keep native window title synced with filename + dirty marker
  useEffect(() => {
    if (!view) return;
    const prefix = view.dirty ? "* " : "";
    const title = `${prefix}${view.title} — Vekta`;
    void setWindowTitleNative(title);
  }, [view]);

  const refreshViewState = useCallback((): EditorViewState | null => {
    const eng = engineRef.current;
    if (!eng) return null;
    return syncViewFromEngine(eng);
  }, [syncViewFromEngine]);

  const executeSerializedSave = useCallback(
    async (forceSaveAs: boolean, isAutosave: boolean): Promise<boolean> => {
      return enqueueSave(async () => {
        const eng = engineRef.current;
        if (!eng) return false;
        const currentView = JSON.parse(eng.view_state_json()) as EditorViewState;

        if (isAutosave) {
          if (!autosaveEnabledRef.current || !currentFilePathRef.current || !currentView.dirty) {
            return false;
          }
          const elapsed = Date.now() - lastCommittedAtMsRef.current;
          if (elapsed < FILE_AUTOSAVE_IDLE_MS - 50) {
            return false;
          }
        }

        const isSameDocument = () =>
          engineRef.current === eng &&
          (JSON.parse(eng.view_state_json()) as EditorViewState).document_id ===
            currentView.document_id;

        let targetPath = forceSaveAs ? null : currentFilePathRef.current;
        if (!targetPath) {
          if (isAutosave) {
            return false;
          }
          targetPath = await pickSaveVektaPath(currentView.title || "Untitled");
          if (!targetPath) {
            // Canceled file picker leaves current document & undo history intact.
            return false;
          }
          if (!isSameDocument()) {
            return false;
          }
        }

        try {
          const docJson = eng.export_document_json();
          const effectiveCreatedAt = forceSaveAs ? null : createdAtUnixMsRef.current;
          const snapJson = eng.export_snapshot_json(
            targetPath,
            effectiveCreatedAt !== null ? BigInt(effectiveCreatedAt) : null,
          );
          const saved = await saveVektaDocumentNative({
            path: targetPath,
            documentJson: docJson,
            snapshotJson: snapJson,
            existingCreatedAt: effectiveCreatedAt,
          });
          if (!isSameDocument()) {
            return false;
          }
          eng.mark_saved(BigInt(saved.saved_revision), saved.title);
          eng.ack_journal_revision(currentView.document_id, BigInt(saved.saved_revision));
          txSinceCheckpointRef.current = 0;
          createdAtUnixMsRef.current = saved.created_at_unix_ms;
          setCurrentFilePath(saved.path);
          setCreatedAtUnixMs(saved.created_at_unix_ms);
          setStatusError(null);
          setRecoveryError(null);
          syncViewFromEngine(eng);
          return true;
        } catch (err) {
          setStatusError(err instanceof Error ? err.message : String(err));
          return false;
        }
      });
    },
    [enqueueSave, syncViewFromEngine],
  );

  const scheduleAutosaveIfEligible = useCallback(() => {
    cancelPendingAutosave();
    const eng = engineRef.current;
    if (!eng || !autosaveEnabledRef.current || !currentFilePathRef.current) {
      return;
    }
    const currentView = JSON.parse(eng.view_state_json()) as EditorViewState;
    if (!currentView.dirty) {
      return;
    }
    autosaveTimerRef.current = window.setTimeout(() => {
      autosaveTimerRef.current = null;
      void executeSerializedSave(false, true);
    }, FILE_AUTOSAVE_IDLE_MS);
  }, [cancelPendingAutosave, executeSerializedSave]);

  useEffect(() => {
    if (autosaveEnabled && currentFilePath && view?.dirty) {
      scheduleAutosaveIfEligible();
    } else {
      cancelPendingAutosave();
    }
    return () => {
      cancelPendingAutosave();
    };
  }, [
    autosaveEnabled,
    cancelPendingAutosave,
    currentFilePath,
    scheduleAutosaveIfEligible,
    view?.dirty,
    view?.revision,
  ]);

  const handleTransactionCommitted = useCallback(() => {
    const nextView = refreshViewState();
    lastCommittedAtMsRef.current = Date.now();
    if (nextView && nextView.revision !== lastRevisionTrackedRef.current) {
      lastRevisionTrackedRef.current = nextView.revision;
      txSinceCheckpointRef.current += 1;
    }
    scheduleAutosaveIfEligible();
    void flushRecoveryQueue();
  }, [flushRecoveryQueue, refreshViewState, scheduleAutosaveIfEligible]);

  const runCommands = useCallback(
    (label: string, commands: EditorCommand[]) => {
      const eng = engineRef.current;
      if (!eng) return;
      const currentView = JSON.parse(eng.view_state_json()) as EditorViewState;
      const tx: Transaction = {
        schema_version: 1,
        transaction_id: crypto.randomUUID(),
        base_revision: currentView.revision,
        label,
        commands,
      };
      try {
        eng.apply_transaction_json(JSON.stringify(tx));
        setStatusError(null);
        handleTransactionCommitted();
      } catch (err) {
        setStatusError(err instanceof Error ? err.message : String(err));
      }
    },
    [handleTransactionCommitted],
  );

  const handleUndo = useCallback(() => {
    const eng = engineRef.current;
    if (!eng) return;
    try {
      eng.undo();
      setStatusError(null);
      handleTransactionCommitted();
    } catch {
      // Nothing to undo
    }
  }, [handleTransactionCommitted]);

  const handleRedo = useCallback(() => {
    const eng = engineRef.current;
    if (!eng) return;
    try {
      eng.redo();
      setStatusError(null);
      handleTransactionCommitted();
    } catch {
      // Nothing to redo
    }
  }, [handleTransactionCommitted]);

  const handleSelectTool = useCallback((next: CanvasTool) => {
    setTool(next);
    engineRef.current?.set_tool(next);
  }, []);

  const performSave = useCallback(
    async (forceSaveAs: boolean): Promise<boolean> => {
      cancelPendingAutosave();
      commitInspectorRef.current?.();
      return executeSerializedSave(forceSaveAs, false);
    },
    [cancelPendingAutosave, executeSerializedSave],
  );

  const executeNewSession = useCallback(async () => {
    const eng = engineRef.current;
    if (!eng) return;
    cancelPendingAutosave();
    const prevDocId = (JSON.parse(eng.view_state_json()) as EditorViewState).document_id;
    eng.new_untitled();
    txSinceCheckpointRef.current = 0;
    lastRevisionTrackedRef.current = 0;
    createdAtUnixMsRef.current = null;
    setCurrentFilePath(null);
    setCreatedAtUnixMs(null);
    setStatusError(null);
    syncViewFromEngine(eng);
    await recoveryRetireDocumentNative(prevDocId).catch(() => {});
    await initNativeRecoverySnapshot(eng, null, null);
  }, [cancelPendingAutosave, initNativeRecoverySnapshot, syncViewFromEngine]);

  const executeOpenSession = useCallback(async () => {
    const eng = engineRef.current;
    if (!eng) return;

    const chosenPath = await pickOpenVektaPath();
    if (!chosenPath) {
      // Canceled picker leaves current document & undo history intact.
      return;
    }

    try {
      // Validate target before replacing the current session.
      const loaded = await openVektaDocumentNative(chosenPath);
      cancelPendingAutosave();
      const prevDocId = (JSON.parse(eng.view_state_json()) as EditorViewState).document_id;
      const loadedDoc = JSON.parse(loaded.document_json) as { id?: string; revision?: number };
      eng.load_document_json(loaded.document_json, true);
      txSinceCheckpointRef.current = 0;
      lastRevisionTrackedRef.current = loadedDoc.revision ?? 0;
      createdAtUnixMsRef.current = loaded.created_at_unix_ms;
      setCurrentFilePath(loaded.path);
      setCreatedAtUnixMs(loaded.created_at_unix_ms);
      setStatusError(null);
      syncViewFromEngine(eng);
      if (loadedDoc.id !== prevDocId) {
        await recoveryRetireDocumentNative(prevDocId).catch(() => {});
      }
      await initNativeRecoverySnapshot(eng, loaded.path, loaded.created_at_unix_ms);
    } catch (err) {
      setStatusError(err instanceof Error ? err.message : String(err));
    }
  }, [cancelPendingAutosave, initNativeRecoverySnapshot, syncViewFromEngine]);

  const executeCloseApp = useCallback(async () => {
    const eng = engineRef.current;
    if (eng) {
      const docId = (JSON.parse(eng.view_state_json()) as EditorViewState).document_id;
      await recoveryRetireDocumentNative(docId).catch(() => {});
    }
    await confirmCloseWindowNative();
  }, []);

  const runIntentWithDirtyCheck = useCallback(
    async (intent: PendingIntent) => {
      cancelPendingAutosave();
      commitInspectorRef.current?.();
      await saveLockRef.current.catch(() => false);
      const eng = engineRef.current;
      if (!eng) return;
      const currentView = JSON.parse(eng.view_state_json()) as EditorViewState;
      if (currentView.dirty) {
        setDirtyGuardIntent(intent);
        return;
      }
      if (intent.kind === "new") await executeNewSession();
      if (intent.kind === "open") await executeOpenSession();
      if (intent.kind === "close") await executeCloseApp();
    },
    [cancelPendingAutosave, executeCloseApp, executeNewSession, executeOpenSession],
  );

  const handleCopySelection = useCallback(async () => {
    const eng = engineRef.current;
    if (!eng) return;
    try {
      const payloadJson = eng.copy_selection_json();
      if (payloadJson && typeof navigator !== "undefined" && navigator.clipboard?.writeText) {
        await navigator.clipboard.writeText(payloadJson).catch(() => {});
      }
    } catch (err) {
      setStatusError(err instanceof Error ? err.message : String(err));
    }
  }, []);

  const handlePasteClipboard = useCallback(async () => {
    const eng = engineRef.current;
    if (!eng) return;
    let clipboardText: string | undefined;
    if (typeof navigator !== "undefined" && navigator.clipboard?.readText) {
      try {
        clipboardText = await navigator.clipboard.readText();
      } catch {
        clipboardText = undefined;
      }
    }
    try {
      const pasted = eng.paste_clipboard_json(clipboardText ?? null);
      if (pasted) {
        setStatusError(null);
        handleTransactionCommitted();
      }
    } catch (err) {
      setStatusError(err instanceof Error ? err.message : String(err));
    }
  }, [handleTransactionCommitted]);

  const handleDuplicateSelection = useCallback(() => {
    const eng = engineRef.current;
    if (!eng) return;
    try {
      if (eng.duplicate_selection()) {
        setStatusError(null);
        handleTransactionCommitted();
      }
    } catch (err) {
      setStatusError(err instanceof Error ? err.message : String(err));
    }
  }, [handleTransactionCommitted]);

  // Listen to native close button
  useEffect(() => {
    let unlisten: (() => void) | null = null;
    void onCloseRequestedNative(() => {
      void runIntentWithDirtyCheck({ kind: "close" });
    }).then((fn) => {
      unlisten = fn;
    });
    return () => {
      unlisten?.();
    };
  }, [runIntentWithDirtyCheck]);

  // Global keyboard shortcuts
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      const target = e.target as HTMLElement | null;
      const isEditingInput =
        target?.tagName === "INPUT" || target?.tagName === "TEXTAREA" || target?.isContentEditable;

      const mod = e.ctrlKey || e.metaKey;
      if (mod && e.key.toLowerCase() === "s") {
        e.preventDefault();
        void performSave(e.shiftKey);
        return;
      }
      if (mod && e.key.toLowerCase() === "o") {
        e.preventDefault();
        void runIntentWithDirtyCheck({ kind: "open" });
        return;
      }
      if (mod && e.key.toLowerCase() === "n") {
        e.preventDefault();
        void runIntentWithDirtyCheck({ kind: "new" });
        return;
      }

      // Let focused text/number inputs handle their own undo/redo, copy/paste, and editing keys.
      if (isEditingInput) return;

      if (e.code === "Space" && !mod && !e.altKey) {
        e.preventDefault();
        if (!e.repeat) {
          setSpacePressed(true);
        }
        return;
      }

      if (mod && (e.key === "=" || e.key === "+" || e.code === "Equal" || e.code === "NumpadAdd")) {
        e.preventDefault();
        engineRef.current?.zoom_step(1);
        canvasHandleRef.current?.syncCamera();
        return;
      }
      if (
        mod &&
        (e.key === "-" || e.key === "_" || e.code === "Minus" || e.code === "NumpadSubtract")
      ) {
        e.preventDefault();
        engineRef.current?.zoom_step(-1);
        canvasHandleRef.current?.syncCamera();
        return;
      }
      if (
        (mod && (e.code === "Digit0" || e.code === "Numpad0" || e.key === "0")) ||
        (!mod && !e.altKey && e.shiftKey && e.code === "Digit1")
      ) {
        e.preventDefault();
        engineRef.current?.fit_active_page();
        canvasHandleRef.current?.syncCamera();
        return;
      }
      if (!mod && !e.altKey && e.shiftKey && e.code === "Digit2") {
        e.preventDefault();
        engineRef.current?.zoom_selection();
        canvasHandleRef.current?.syncCamera();
        return;
      }
      if (mod && !e.shiftKey && (e.code === "Digit1" || e.code === "Numpad1" || e.key === "1")) {
        e.preventDefault();
        engineRef.current?.zoom_100();
        canvasHandleRef.current?.syncCamera();
        return;
      }
      if (mod && (e.code === "Semicolon" || e.key === ";")) {
        e.preventDefault();
        const eng = engineRef.current;
        if (eng) {
          const cur = JSON.parse(eng.view_state_json()) as EditorViewState;
          eng.set_guides_visible(!cur.guides_visible);
          refreshViewState();
        }
        return;
      }
      if (mod && e.key.toLowerCase() === "g") {
        e.preventDefault();
        const eng = engineRef.current;
        if (!eng) return;
        try {
          const changed = e.shiftKey ? eng.ungroup_selection() : eng.group_selection();
          if (changed) {
            setStatusError(null);
            handleTransactionCommitted();
          }
        } catch (err) {
          setStatusError(err instanceof Error ? err.message : String(err));
        }
        return;
      }

      if (mod && !e.shiftKey && e.key.toLowerCase() === "c") {
        e.preventDefault();
        void handleCopySelection();
        return;
      }
      if (mod && !e.shiftKey && e.key.toLowerCase() === "v") {
        e.preventDefault();
        void handlePasteClipboard();
        return;
      }
      if (mod && !e.shiftKey && e.key.toLowerCase() === "d") {
        e.preventDefault();
        handleDuplicateSelection();
        return;
      }

      if (mod && e.key.toLowerCase() === "z" && !e.shiftKey) {
        e.preventDefault();
        handleUndo();
        return;
      }
      if (mod && ((e.key.toLowerCase() === "z" && e.shiftKey) || e.key.toLowerCase() === "y")) {
        e.preventDefault();
        handleRedo();
        return;
      }

      if (!mod && !e.altKey && !e.shiftKey && e.key.toLowerCase() === "v") {
        handleSelectTool("select");
      } else if (!mod && !e.altKey && !e.shiftKey && e.key.toLowerCase() === "r") {
        handleSelectTool("rectangle");
      } else if (!mod && !e.altKey && !e.shiftKey && e.key.toLowerCase() === "f") {
        handleSelectTool("frame");
      } else if (e.key === "Escape") {
        const canceled = engineRef.current?.cancel_gesture() ?? false;
        if (!canceled) {
          const exited = engineRef.current?.exit_scope() ?? false;
          if (exited) {
            refreshViewState();
          } else if (view?.selection.length) {
            engineRef.current?.select_node(null);
            refreshViewState();
          }
        }
      } else if ((e.key === "Delete" || e.key === "Backspace") && view?.selection.length) {
        e.preventDefault();
        runCommands("Delete Selection", [{ type: "delete_nodes", node_ids: view.selection }]);
      }
    };

    const onKeyUp = (e: KeyboardEvent) => {
      if (e.code === "Space") {
        setSpacePressed(false);
      }
    };

    const clearSpacePan = () => setSpacePressed(false);
    const onVisibilityChange = () => {
      if (document.hidden) clearSpacePan();
    };

    window.addEventListener("keydown", onKeyDown);
    window.addEventListener("keyup", onKeyUp);
    window.addEventListener("blur", clearSpacePan);
    document.addEventListener("visibilitychange", onVisibilityChange);
    return () => {
      window.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("keyup", onKeyUp);
      window.removeEventListener("blur", clearSpacePan);
      document.removeEventListener("visibilitychange", onVisibilityChange);
    };
  }, [
    handleCopySelection,
    handleDuplicateSelection,
    handlePasteClipboard,
    handleRedo,
    handleSelectTool,
    handleTransactionCommitted,
    handleUndo,
    performSave,
    refreshViewState,
    runCommands,
    runIntentWithDirtyCheck,
    view?.selection,
  ]);

  const handleDirtyGuardAction = async (choice: "save" | "discard" | "cancel") => {
    const intent = dirtyGuardIntent;
    if (!intent) return;
    if (choice === "cancel") {
      setDirtyGuardIntent(null);
      return;
    }
    if (choice === "save") {
      const saved = await performSave(false);
      if (!saved) {
        // Canceled or failed save leaves current document & history intact.
        setDirtyGuardIntent(null);
        return;
      }
    }
    setDirtyGuardIntent(null);
    if (intent.kind === "new") await executeNewSession();
    if (intent.kind === "open") await executeOpenSession();
    if (intent.kind === "close") await executeCloseApp();
  };

  const handleRecoverSession = async (recover: boolean) => {
    const eng = engineRef.current;
    const bundle = pendingRecovery;
    if (!eng || !bundle) return;

    if (recover) {
      try {
        eng.load_recovery_json(bundle.bundle_json);
        const parsedBundle = JSON.parse(bundle.bundle_json) as {
          snapshot?: { created_at_unix_ms?: number | null };
        };
        setCurrentFilePath(bundle.file_path);
        setCreatedAtUnixMs(parsedBundle.snapshot?.created_at_unix_ms ?? null);
        setPendingRecovery(null);
        const recoveredView = syncViewFromEngine(eng);
        txSinceCheckpointRef.current = 0;
        lastRevisionTrackedRef.current = recoveredView.revision;
        createdAtUnixMsRef.current = parsedBundle.snapshot?.created_at_unix_ms ?? null;
      } catch (err) {
        setStatusError(err instanceof Error ? err.message : String(err));
        setPendingRecovery(null);
      }
    } else {
      await recoveryRetireDocumentNative(bundle.document_id).catch(() => {});
      setPendingRecovery(null);
      txSinceCheckpointRef.current = 0;
      await initNativeRecoverySnapshot(eng, null, null);
    }
  };

  const toggleRendererBackend = () => {
    setRenderPref((prev) => (prev === "cpu" ? "gpu" : "cpu"));
  };

  if (!engine || !view) {
    return (
      <div className="flex h-screen w-screen items-center justify-center bg-zinc-950 text-xs text-zinc-400">
        Initializing Vekta engine...
      </div>
    );
  }

  const handleToggleGuides = () => {
    engine.set_guides_visible(!view.guides_visible);
    refreshViewState();
  };

  const handleAlign = (option: string) => {
    if (engine.align_selection(option)) {
      handleTransactionCommitted();
    }
  };

  const handleDistribute = (axis: string) => {
    if (engine.distribute_selection(axis)) {
      handleTransactionCommitted();
    }
  };

  const handleGroupSelection = () => {
    try {
      if (engine.group_selection()) {
        setStatusError(null);
        handleTransactionCommitted();
      }
    } catch (err) {
      setStatusError(err instanceof Error ? err.message : String(err));
    }
  };

  const handleUngroupSelection = () => {
    try {
      if (engine.ungroup_selection()) {
        setStatusError(null);
        handleTransactionCommitted();
      }
    } catch (err) {
      setStatusError(err instanceof Error ? err.message : String(err));
    }
  };

  const handleInspectorTransform = (nodeId: string, patch: InspectorTransformPatch) => {
    try {
      if (
        engine.transform_node_from_inspector(
          nodeId,
          patch.x,
          patch.y,
          patch.width,
          patch.height,
          patch.rotationDeg,
        )
      ) {
        setStatusError(null);
        handleTransactionCommitted();
      }
    } catch (err) {
      setStatusError(err instanceof Error ? err.message : String(err));
    }
  };

  const handlePreviewInspectorTransform = (nodeId: string, patch: InspectorTransformPatch) => {
    try {
      engine.preview_inspector_transform(
        nodeId,
        patch.x,
        patch.y,
        patch.width,
        patch.height,
        patch.rotationDeg,
      );
    } catch {
      // Transient preview ignores incomplete edits cleanly
    }
  };

  const handlePreviewInspectorCommands = (commands: EditorCommand[]) => {
    try {
      engine.preview_inspector_commands_json(JSON.stringify(commands));
    } catch {
      // Transient preview ignores incomplete edits cleanly
    }
  };

  const handleClearInspectorPreview = () => {
    try {
      engine.clear_inspector_preview();
    } catch {
      // Ignore cleanup errors if engine is reinitializing
    }
  };

  return (
    <TooltipProvider delayDuration={300}>
      <div className="flex h-screen w-screen flex-col bg-background text-foreground">
        {/* Top Studio Toolbar */}
        <header className="flex h-11 shrink-0 items-center justify-between border-b border-border bg-card px-3">
          <div className="flex items-center gap-2">
            <div className="flex items-center gap-2 pr-2">
              <VektaMark className="h-6 w-6 shrink-0" />
              <span className="text-xs font-semibold tracking-tight">Vekta</span>
            </div>

            <div className="h-4 w-px bg-border" />

            <Button
              variant="ghost"
              size="sm"
              onClick={() => void runIntentWithDirtyCheck({ kind: "new" })}
            >
              <FilePlus2 />
              New
            </Button>
            <Button
              variant="ghost"
              size="sm"
              onClick={() => void runIntentWithDirtyCheck({ kind: "open" })}
            >
              <FolderOpen />
              Open
            </Button>
            <Button variant="ghost" size="sm" onClick={() => void performSave(false)}>
              <Save />
              Save
            </Button>
            <Button variant="ghost" size="sm" onClick={() => void performSave(true)}>
              <SaveAll />
              Save As
            </Button>

            <div className="h-4 w-px bg-border" />

            <Tooltip>
              <TooltipTrigger asChild>
                <Button
                  variant="ghost"
                  size="icon"
                  disabled={!view.can_undo}
                  onClick={handleUndo}
                  aria-label="Undo"
                >
                  <Undo2 />
                </Button>
              </TooltipTrigger>
              <TooltipContent>
                {view.undo_label ? `Undo ${view.undo_label} (Ctrl+Z)` : "Undo (Ctrl+Z)"}
              </TooltipContent>
            </Tooltip>

            <Tooltip>
              <TooltipTrigger asChild>
                <Button
                  variant="ghost"
                  size="icon"
                  disabled={!view.can_redo}
                  onClick={handleRedo}
                  aria-label="Redo"
                >
                  <Redo2 />
                </Button>
              </TooltipTrigger>
              <TooltipContent>
                {view.redo_label ? `Redo ${view.redo_label} (Ctrl+Shift+Z)` : "Redo (Ctrl+Shift+Z)"}
              </TooltipContent>
            </Tooltip>
          </div>

          {/* Center Document Title & Dirty Marker */}
          <div className="flex items-center gap-2 text-xs">
            <span className="font-medium text-zinc-200">{view.title}</span>
            {view.dirty && (
              <span
                className="inline-block h-2 w-2 rounded-full bg-amber-400"
                title="Unsaved changes"
              />
            )}
            <span className="rounded bg-zinc-800 px-1.5 py-0.5 text-[10px] text-zinc-400">
              r{view.revision}
            </span>
          </div>

          {/* Right Status: Autosave + Recovery Status + Renderer Backend */}
          <div className="flex items-center gap-2">
            <Tooltip>
              <TooltipTrigger asChild>
                <Button
                  variant={autosaveEnabled ? "activeTool" : "outline"}
                  size="sm"
                  onClick={() => setAutosaveEnabled((prev) => !prev)}
                  aria-pressed={autosaveEnabled}
                >
                  <Clock />
                  {autosaveEnabled ? "Autosave On" : "Autosave Off"}
                </Button>
              </TooltipTrigger>
              <TooltipContent>
                {currentFilePath
                  ? autosaveEnabled
                    ? "File Autosave enabled: atomically saves named .vekta files after 5s idle."
                    : "File Autosave off by default. Click to enable 5s idle autosave."
                  : "Untitled documents stay in crash recovery; save to a .vekta file for 5s idle autosave."}
              </TooltipContent>
            </Tooltip>

            {recoveryError || recoveryPendingCount > 0 ? (
              <span
                className="rounded border border-amber-500/40 bg-amber-500/10 px-2 py-0.5 text-[11px] text-amber-300"
                title={recoveryError ?? "Recovery journal write pending"}
              >
                Recovery pending ({recoveryPendingCount})
              </span>
            ) : (
              <span className="text-[11px] text-zinc-500">Recovery synced</span>
            )}

            <Tooltip>
              <TooltipTrigger asChild>
                <Button variant="outline" size="sm" onClick={toggleRendererBackend}>
                  {activeBackend === "gpu" ? <Gpu /> : <Cpu />}
                  {activeBackend === "gpu"
                    ? "vello_gpu"
                    : activeBackend === "cpu"
                      ? "vello_cpu (Fallback)"
                      : "Initializing..."}
                </Button>
              </TooltipTrigger>
              <TooltipContent>
                {fallbackReason
                  ? `Using CPU fallback (${fallbackReason}). Click to retry GPU.`
                  : "Click to switch between vello_gpu (WebGPU) and forced vello_cpu fallback."}
              </TooltipContent>
            </Tooltip>
          </div>
        </header>

        {statusError && (
          <div className="flex items-center justify-between border-b border-destructive/40 bg-destructive/15 px-3 py-1.5 text-xs text-red-200">
            <span>{statusError}</span>
            <button
              type="button"
              className="text-[11px] underline hover:text-white cursor-pointer"
              onClick={() => setStatusError(null)}
            >
              Dismiss
            </button>
          </div>
        )}

        {/* Main Studio Workspace */}
        <div ref={setWorkspaceEl} className="flex min-h-0 flex-1">
          {/* Minimal M01 Tool Strip */}
          <aside className="flex w-11 shrink-0 flex-col items-center gap-1.5 border-r border-border bg-card py-2">
            <Tooltip>
              <TooltipTrigger asChild>
                <Button
                  variant={tool === "select" ? "activeTool" : "ghost"}
                  size="icon"
                  onClick={() => handleSelectTool("select")}
                  aria-label="Select Tool"
                >
                  <MousePointer2 />
                </Button>
              </TooltipTrigger>
              <TooltipContent>Select (V)</TooltipContent>
            </Tooltip>

            <Tooltip>
              <TooltipTrigger asChild>
                <Button
                  variant={tool === "rectangle" ? "activeTool" : "ghost"}
                  size="icon"
                  onClick={() => handleSelectTool("rectangle")}
                  aria-label="Rectangle Tool"
                >
                  <Square />
                </Button>
              </TooltipTrigger>
              <TooltipContent>Rectangle (R)</TooltipContent>
            </Tooltip>

            <Tooltip>
              <TooltipTrigger asChild>
                <Button
                  variant={tool === "frame" ? "activeTool" : "ghost"}
                  size="icon"
                  onClick={() => handleSelectTool("frame")}
                  aria-label="Frame Tool"
                >
                  <Frame />
                </Button>
              </TooltipTrigger>
              <TooltipContent>Frame (F)</TooltipContent>
            </Tooltip>
          </aside>

          {/* Left Structure & Layers Sidebar */}
          <aside
            data-panel="layers"
            style={{ width: layersWidth }}
            className="flex shrink-0 flex-col bg-card"
          >
            <PageBar
              pages={view.pages}
              activePageId={view.active_page_id}
              onSwitchPage={(pageId) => {
                try {
                  engine.switch_page(pageId);
                  setStatusError(null);
                  refreshViewState();
                } catch (err) {
                  setStatusError(err instanceof Error ? err.message : String(err));
                }
              }}
              onCreatePage={() => {
                try {
                  engine.create_page(null);
                  setStatusError(null);
                  handleTransactionCommitted();
                } catch (err) {
                  setStatusError(err instanceof Error ? err.message : String(err));
                }
              }}
              onRenamePage={(pageId, name) => {
                runCommands("Rename Page", [{ type: "rename_node", node_id: pageId, name }]);
              }}
              onDeletePage={(pageId) => {
                try {
                  engine.delete_page(pageId);
                  setStatusError(null);
                  handleTransactionCommitted();
                } catch (err) {
                  setStatusError(err instanceof Error ? err.message : String(err));
                }
              }}
              onReorderPage={(pageId, newIndex) => {
                try {
                  engine.reorder_page(pageId, newIndex);
                  setStatusError(null);
                  handleTransactionCommitted();
                } catch (err) {
                  setStatusError(err instanceof Error ? err.message : String(err));
                }
              }}
            />

            <LayersPanel
              activePageId={view.active_page_id}
              pageName={view.page_name}
              editingScopeId={view.editing_scope_id}
              layers={view.layers}
              selection={view.selection}
              onSelectLayer={(layerId, shiftKey) => {
                engine.toggle_select_node(layerId, shiftKey);
                refreshViewState();
              }}
              onEnterScope={(containerId) => {
                engine.enter_scope(containerId);
                refreshViewState();
              }}
              onRenameLayer={(layerId, name) => {
                runCommands("Rename Layer", [{ type: "rename_node", node_id: layerId, name }]);
              }}
              onToggleVisibility={(layerId, visible) => {
                runCommands(visible ? "Show Layer" : "Hide Layer", [
                  { type: "set_visibility", node_id: layerId, visible },
                ]);
              }}
              onToggleLocked={(layerId, locked) => {
                runCommands(locked ? "Lock Layer" : "Unlock Layer", [
                  { type: "set_locked", node_id: layerId, locked },
                ]);
              }}
              onReparent={(nodeIds, newParentId, index) => {
                try {
                  engine.reparent_nodes(JSON.stringify(nodeIds), newParentId, index ?? undefined);
                  setStatusError(null);
                  handleTransactionCommitted();
                } catch (err) {
                  setStatusError(err instanceof Error ? err.message : String(err));
                }
              }}
            />
          </aside>

          <PanelResizeHandle
            side="layers"
            label="Resize Layers panel"
            currentWidth={layersWidth}
            minWidth={MIN_LAYERS_WIDTH}
            maxWidth={maxLayersForDrag}
            defaultWidth={DEFAULT_LAYERS_WIDTH}
            onWidthChange={updateLayersWidth}
            onResetWidth={() => updateLayersWidth(DEFAULT_LAYERS_WIDTH)}
          />

          {/* Center Interactive WASM Canvas */}
          <main data-panel="canvas" className="relative min-w-0 flex-1">
            <EditorCanvas
              engine={engine}
              preference={renderPref}
              tool={tool}
              pageWidth={view.page_width}
              pageHeight={view.page_height}
              guidesVisible={view.guides_visible}
              spacePressed={spacePressed}
              canvasHandleRef={canvasHandleRef}
              onBackendChange={(backend, reason) => {
                setActiveBackend(backend);
                setFallbackReason(reason);
              }}
              onToolSync={setTool}
              onToggleGuides={handleToggleGuides}
              onViewStateSync={refreshViewState}
              onTransactionCommitted={handleTransactionCommitted}
            />
          </main>

          {/* Right Inspector Panel */}
          <PanelResizeHandle
            side="inspector"
            label="Resize Inspector panel"
            currentWidth={inspectorWidth}
            minWidth={MIN_INSPECTOR_WIDTH}
            maxWidth={maxInspectorForDrag}
            defaultWidth={DEFAULT_INSPECTOR_WIDTH}
            onWidthChange={updateInspectorWidth}
            onResetWidth={() => updateInspectorWidth(DEFAULT_INSPECTOR_WIDTH)}
          />

          <InspectorPanel
            view={view}
            width={inspectorWidth}
            commitPendingRef={commitInspectorRef}
            onTransformNode={handleInspectorTransform}
            onPreviewTransformNode={handlePreviewInspectorTransform}
            onSetFill={(nodeIds, fill) => {
              runCommands("Change Fill", [{ type: "set_fill", node_ids: nodeIds, fill }]);
            }}
            onPreviewSetFill={(nodeIds, fill) => {
              handlePreviewInspectorCommands([{ type: "set_fill", node_ids: nodeIds, fill }]);
            }}
            onClearFill={(nodeIds) => {
              runCommands("Clear Fill", [{ type: "clear_fill", node_ids: nodeIds }]);
            }}
            onPreviewClearFill={(nodeIds) => {
              handlePreviewInspectorCommands([{ type: "clear_fill", node_ids: nodeIds }]);
            }}
            onSetFrameClip={(nodeId, clipContent) => {
              runCommands("Toggle Clip Content", [
                { type: "set_frame_clip", node_id: nodeId, clip_content: clipContent },
              ]);
            }}
            onRenameNode={(nodeId, name) => {
              if (!name.trim()) return;
              runCommands("Rename Layer", [
                { type: "rename_node", node_id: nodeId, name: name.trim() },
              ]);
            }}
            onResizePage={(pageId, width, height) => {
              runCommands("Resize Page", [{ type: "resize_page", page_id: pageId, width, height }]);
            }}
            onPreviewResizePage={(pageId, width, height) => {
              handlePreviewInspectorCommands([
                { type: "resize_page", page_id: pageId, width, height },
              ]);
            }}
            onClearPreview={handleClearInspectorPreview}
            onDeleteNodes={(nodeIds) => {
              runCommands("Delete Selection", [{ type: "delete_nodes", node_ids: nodeIds }]);
            }}
            onDeleteGuide={(pageId, guideId) => {
              runCommands("Delete Guide", [
                { type: "delete_guide", page_id: pageId, guide_id: guideId },
              ]);
            }}
            onToggleGuides={handleToggleGuides}
            onAlign={handleAlign}
            onDistribute={handleDistribute}
            onGroup={handleGroupSelection}
            onUngroup={handleUngroupSelection}
          />
        </div>
      </div>

      {/* Dirty Document Guard Dialog */}
      <Dialog
        open={dirtyGuardIntent !== null}
        onOpenChange={(open) => !open && setDirtyGuardIntent(null)}
      >
        <DialogContent>
          <DialogHeader>
            <DialogTitle>Save changes to &ldquo;{view.title}&rdquo;?</DialogTitle>
            <DialogDescription>
              Your document has unsaved edits. Save before continuing, or discard your changes.
            </DialogDescription>
          </DialogHeader>
          <DialogFooter>
            <Button variant="ghost" onClick={() => void handleDirtyGuardAction("cancel")}>
              Cancel
            </Button>
            <Button variant="secondary" onClick={() => void handleDirtyGuardAction("discard")}>
              Discard
            </Button>
            <Button variant="default" onClick={() => void handleDirtyGuardAction("save")}>
              Save
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      {/* Crash Recovery Prompt Dialog */}
      <Dialog open={pendingRecovery !== null}>
        <DialogContent>
          <DialogHeader>
            <DialogTitle>Recover unsaved work?</DialogTitle>
            <DialogDescription>
              Vekta found an unretired recovery journal from a previous session
              {pendingRecovery?.file_path ? ` (${pendingRecovery.file_path})` : " (Untitled)"}.
              Restore your uncommitted changes or discard them?
            </DialogDescription>
          </DialogHeader>
          <DialogFooter>
            <Button variant="secondary" onClick={() => void handleRecoverSession(false)}>
              Discard
            </Button>
            <Button variant="default" onClick={() => void handleRecoverSession(true)}>
              Recover
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </TooltipProvider>
  );
}
