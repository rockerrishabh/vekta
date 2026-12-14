import {
  ChevronLeft,
  ChevronRight,
  Clock,
  Cpu,
  Gpu,
  Info,
  Monitor,
  Moon,
  Redo2,
  Sun,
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
import { ToolDock } from "@/components/ToolDock";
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
  recoveryActivateSessionNative,
  recoveryCheckPendingNative,
  recoveryCompactCheckpointNative,
  recoveryInitSnapshotNative,
  recoveryRetireDocumentNative,
  recoveryRetirePreviousAfterSwitchNative,
  retireOriginalRecoveryNative,
  saveVektaDocumentNative,
  setWindowTitleNative,
} from "@/lib/tauri-bridge";
import { simulateJournalBatch } from "@/lib/recovery-boundary";
import { RecoveryFlushQueue } from "@/lib/recovery-queue";
import { switchDocument } from "@/lib/recovery-switch";
import {
  applyTheme,
  loadThemePreference,
  nextThemePreference,
  saveThemePreference,
  type ThemePreference,
} from "@/lib/theme";
import {
  clearBrowserAutosave,
  loadBrowserAutosave,
  saveBrowserAutosave,
} from "@/lib/browserStorage";
import {
  archiveTooLargeMessage,
  clearBinding,
  ensureWritePermission,
  fingerprintOf,
  getStoredBinding,
  MAX_BROWSER_ARCHIVE_BYTES,
  pickOpenHandle,
  pickSaveHandle,
  storeBinding,
  supportsFileSystemAccess,
  writeToHandle,
} from "@/lib/browserFiles";
import { platformStorageLabel } from "@/lib/platform";
import initWasm, { VektaWasmEngine } from "@/wasm-pkg/vekta_wasm";

type PendingIntent = { kind: "new" } | { kind: "open" } | { kind: "close" };
type PendingFileConflict = {
  path: string;
  expectedFingerprint: string | null;
  currentFingerprint: string | null;
};
type SaveRetryOptions = {
  targetPath?: string;
  expectedFingerprint?: string | null;
  overwriteConfirmed?: boolean;
  overwriteFingerprint?: string | null;
};

type EditorAction =
  | "new"
  | "open"
  | "save"
  | "save-as"
  | "undo"
  | "redo"
  | "copy"
  | "paste"
  | "duplicate"
  | "delete"
  | "group"
  | "ungroup"
  | "zoom-in"
  | "zoom-out"
  | "zoom-100"
  | "zoom-selection"
  | "fit-page"
  | "fit-content"
  | "fit-frame"
  | "toggle-guides"
  | "toggle-ui"
  | "tool-select"
  | "tool-hand"
  | "tool-rectangle"
  | "tool-frame";

type EditorMenuItem = {
  label: string;
  action: EditorAction;
  shortcut?: string;
  disabled?: boolean;
};

function EditorMenu({
  label,
  items,
  onAction,
}: {
  label: string;
  items: EditorMenuItem[];
  onAction: (action: EditorAction) => void;
}) {
  const detailsRef = useRef<HTMLDetailsElement>(null);

  useEffect(() => {
    const closeOnOutsidePointer = (event: PointerEvent) => {
      if (
        detailsRef.current?.open &&
        event.target instanceof Node &&
        !detailsRef.current.contains(event.target)
      ) {
        detailsRef.current.open = false;
      }
    };
    document.addEventListener("pointerdown", closeOnOutsidePointer);
    return () => document.removeEventListener("pointerdown", closeOnOutsidePointer);
  }, []);

  const handleKeyDown = (event: React.KeyboardEvent<HTMLDetailsElement>) => {
    const details = detailsRef.current;
    if (!details) return;
    const menuItems = Array.from(
      details.querySelectorAll<HTMLButtonElement>('[role="menuitem"]:not(:disabled)'),
    );
    const currentIndex = menuItems.indexOf(event.target as HTMLButtonElement);
    if (event.key === "Escape") {
      event.preventDefault();
      details.open = false;
      details.querySelector("summary")?.focus();
    } else if (event.target === details.querySelector("summary") && event.key === "ArrowDown") {
      event.preventDefault();
      details.open = true;
      menuItems[0]?.focus();
    } else if (event.key === "ArrowDown" && currentIndex >= 0) {
      event.preventDefault();
      menuItems[(currentIndex + 1) % menuItems.length]?.focus();
    } else if (event.key === "ArrowUp" && currentIndex >= 0) {
      event.preventDefault();
      menuItems[(currentIndex - 1 + menuItems.length) % menuItems.length]?.focus();
    } else if (event.key === "Home" && currentIndex >= 0) {
      event.preventDefault();
      menuItems[0]?.focus();
    } else if (event.key === "End" && currentIndex >= 0) {
      event.preventDefault();
      menuItems.at(-1)?.focus();
    }
  };

  return (
    <details ref={detailsRef} className="relative" onKeyDown={handleKeyDown}>
      <summary
        aria-haspopup="menu"
        className="list-none rounded px-2 py-1 text-xs text-foreground hover:bg-accent focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-ring cursor-pointer"
      >
        {label}
      </summary>
      <div
        role="menu"
        aria-label={`${label} menu`}
        className="absolute left-0 top-full z-50 mt-1 min-w-48 rounded-md border border-border bg-popover p-1 text-popover-foreground shadow-lg"
      >
        {items.map((item) => (
          <button
            key={item.action}
            type="button"
            role="menuitem"
            disabled={item.disabled}
            onClick={() => {
              if (detailsRef.current) detailsRef.current.open = false;
              detailsRef.current?.querySelector("summary")?.focus();
              onAction(item.action);
            }}
            className="flex w-full items-center justify-between gap-5 rounded px-2 py-1.5 text-left text-xs hover:bg-accent disabled:opacity-45 disabled:pointer-events-none focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-ring"
          >
            <span>{item.label}</span>
            {item.shortcut && (
              <span className="text-[10px] text-muted-foreground">{item.shortcut}</span>
            )}
          </button>
        ))}
      </div>
    </details>
  );
}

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
  const [nativeSessionReady, setNativeSessionReady] = useState(() => !isTauriRuntime());
  const [tool, setTool] = useState<CanvasTool>("select");
  const [zoomPercent, setZoomPercent] = useState(100);
  const [uiHidden, setUiHidden] = useState(false);
  const [editingTitle, setEditingTitle] = useState(false);
  const [draftTitle, setDraftTitle] = useState("");
  const [zoomMenuOpen, setZoomMenuOpen] = useState(false);
  const [diagnosticsOpen, setDiagnosticsOpen] = useState(false);
  const [browserNotice, setBrowserNotice] = useState<string | null>(null);
  const browserFileInputRef = useRef<HTMLInputElement | null>(null);
  const browserFileResolverRef = useRef<((file: File | null) => void) | null>(null);
  const browserAutosaveTimerRef = useRef<number | null>(null);
  const [themePreference, setThemePreference] = useState<ThemePreference>(loadThemePreference);

  useEffect(() => {
    applyTheme(themePreference);
    saveThemePreference(themePreference);
  }, [themePreference]);

  useEffect(() => {
    if (themePreference !== "system") return;
    const media = window.matchMedia("(prefers-color-scheme: dark)");
    const onChange = () => applyTheme("system");
    media.addEventListener("change", onChange);
    return () => media.removeEventListener("change", onChange);
  }, [themePreference]);
  const [renderPref, setRenderPref] = useState<RendererPreference>(
    resolveInitialRendererPreference,
  );
  const [gpuRecoverySignal, setGpuRecoverySignal] = useState(0);
  const [gpuManualRetrySignal, setGpuManualRetrySignal] = useState(0);
  const [activeBackend, setActiveBackend] = useState<ActiveBackend>("initializing");
  const [fallbackReason, setFallbackReason] = useState<string | null>(null);

  const [startupError, setStartupError] = useState<string | null>(null);
  const [currentFilePath, setCurrentFilePath] = useState<string | null>(null);
  // Informational historical path from recovery metadata. Deliberately NOT
  // an authorized save destination (S13): saving requires a fresh native
  // dialog selection, which is the only path that grants authorization.
  const [recoveredFilePath, setRecoveredFilePath] = useState<string | null>(null);
  const [showRetireOriginalPrompt, setShowRetireOriginalPrompt] = useState(false);
  const [currentFileFingerprint, setCurrentFileFingerprint] = useState<string | null>(null);
  const [createdAtUnixMs, setCreatedAtUnixMs] = useState<number | null>(null);
  const [recoveryPendingCount, setRecoveryPendingCount] = useState<number>(0);
  const [recoveryError, setRecoveryError] = useState<string | null>(null);
  const [statusError, setStatusError] = useState<string | null>(null);

  const [dirtyGuardIntent, setDirtyGuardIntent] = useState<PendingIntent | null>(null);
  const [pendingFileConflict, setPendingFileConflict] = useState<PendingFileConflict | null>(null);
  const [confirmConflictReload, setConfirmConflictReload] = useState(false);
  const [pendingRecovery, setPendingRecovery] = useState<PendingRecoveryPayload | null>(null);
  const [spacePressed, setSpacePressed] = useState<boolean>(false);
  const [layersCollapsed, setLayersCollapsed] = useState(false);
  const [inspectorCollapsed, setInspectorCollapsed] = useState(false);
  const [contextMenuPosition, setContextMenuPosition] = useState<{ x: number; y: number } | null>(
    null,
  );
  // Browser autosave preference persists across sessions (P3
  // consistency: boot restore is gated on it, so it must survive
  // reloads). Native preference behavior is unchanged.
  const [autosaveEnabled, setAutosaveEnabled] = useState<boolean>(() => {
    if (isTauriRuntime()) return false;
    try {
      return window.localStorage.getItem("vekta-browser-autosave-enabled") === "true";
    } catch {
      return false;
    }
  });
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

  const recoveryFlushQueueRef = useRef<RecoveryFlushQueue | null>(null);
  const recoveryCompactionRunningRef = useRef(false);
  const txSinceCheckpointRef = useRef(0);
  const lastRevisionTrackedRef = useRef(0);
  const lastCommittedAtMsRef = useRef(0);
  const autosaveTimerRef = useRef<number | null>(null);
  const autosaveEnabledRef = useRef(false);
  const createdAtUnixMsRef = useRef<number | null>(null);
  const saveLockRef = useRef<Promise<boolean>>(Promise.resolve(false));
  const lifecycleLockRef = useRef<Promise<void>>(Promise.resolve());
  const engineRef = useRef<VektaWasmEngine | null>(null);
  const sessionGenerationRef = useRef("");
  const currentFilePathRef = useRef<string | null>(null);
  const recoveredFilePathRef = useRef<string | null>(null);
  const degradedOriginalRef = useRef<{
    originalDocumentId: string;
    snapshotSha256: string;
    newDocumentId: string;
  } | null>(null);
  // PR4D RLC-01 boundary tracking: acked depths mirror what snapshot+journal
  // replay would reconstruct; checkpoint baselines record live-vs-retained
  // depths at the last successful checkpoint. Undo/redo journal records are
  // replay-safe only while live depth stays above the pruned-away count.
  const ackedUndoDepthRef = useRef(0);
  const ackedRedoDepthRef = useRef(0);
  const checkpointLiveUndoRef = useRef(0);
  const checkpointLiveRedoRef = useRef(0);
  const checkpointRetainedUndoRef = useRef(0);
  const checkpointRetainedRedoRef = useRef(0);

  const recordCheckpointBaselines = useCallback(
    (snapshotJson: string, liveUndoAtExport: number, liveRedoAtExport: number) => {
      try {
        const parsed = JSON.parse(snapshotJson) as {
          undo_stack?: unknown[];
          redo_stack?: unknown[];
        };
        checkpointRetainedUndoRef.current = parsed.undo_stack?.length ?? 0;
        checkpointRetainedRedoRef.current = parsed.redo_stack?.length ?? 0;
        checkpointLiveUndoRef.current = liveUndoAtExport;
        checkpointLiveRedoRef.current = liveRedoAtExport;
      } catch {
        // Keep previous baselines; boundary forcing stays conservative.
      }
    },
    [],
  );
  const currentFileFingerprintRef = useRef<string | null>(null);
  const lastSaveConflictRef = useRef(false);

  useEffect(() => {
    if (!contextMenuPosition) return;
    document
      .querySelector<HTMLButtonElement>(
        "[data-editor-context-menu] [role='menuitem']:not(:disabled)",
      )
      ?.focus();
    const closeOnOutsidePointer = (event: PointerEvent) => {
      if (
        event.target instanceof Node &&
        !document.querySelector("[data-editor-context-menu]")?.contains(event.target)
      ) {
        setContextMenuPosition(null);
      }
    };
    document.addEventListener("pointerdown", closeOnOutsidePointer);
    return () => document.removeEventListener("pointerdown", closeOnOutsidePointer);
  }, [contextMenuPosition]);
  const conflictIntentRef = useRef<PendingIntent | null>(null);
  const commitInspectorRef = useRef<(() => void) | null>(null);
  const canvasHandleRef = useRef<EditorCanvasHandle | null>(null);

  useEffect(() => {
    currentFilePathRef.current = currentFilePath;
  }, [currentFilePath]);

  useEffect(() => {
    recoveredFilePathRef.current = recoveredFilePath;
  }, [recoveredFilePath]);

  useEffect(() => {
    currentFileFingerprintRef.current = currentFileFingerprint;
  }, [currentFileFingerprint]);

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

  const enqueueLifecycle = useCallback(<T,>(task: () => Promise<T>): Promise<T> => {
    const run = lifecycleLockRef.current.then(task, task);
    lifecycleLockRef.current = run.then(
      () => undefined,
      () => undefined,
    );
    return run;
  }, []);

  const syncViewFromEngine = useCallback((eng: VektaWasmEngine) => {
    const parsed = JSON.parse(eng.view_state_json()) as EditorViewState;
    setView(parsed);
    setRecoveryPendingCount(eng.pending_journal_count());
    canvasHandleRef.current?.syncCamera();
    return parsed;
  }, []);

  const runRecoveryCompaction = useCallback(async (): Promise<number | null> => {
    const eng = engineRef.current;
    if (!eng || !isTauriRuntime()) return null;
    if (recoveryCompactionRunningRef.current) return null;

    recoveryCompactionRunningRef.current = true;
    const prevCount = txSinceCheckpointRef.current;
    const generation = sessionGenerationRef.current;
    try {
      const currentView = JSON.parse(eng.view_state_json()) as EditorViewState;
      const ckptRev = currentView.revision;
      const createdAt = createdAtUnixMsRef.current;
      const snapshotJson = eng.export_snapshot_json(
        currentFilePathRef.current ?? recoveredFilePathRef.current,
        createdAt !== null ? BigInt(createdAt) : null,
      );
      const liveUndoAtExport = eng.undo_depth();
      const liveRedoAtExport = eng.redo_depth();
      txSinceCheckpointRef.current = 0;
      await recoveryCompactCheckpointNative(generation, ckptRev, snapshotJson);
      if (sessionGenerationRef.current !== generation || engineRef.current !== eng) return null;
      recordCheckpointBaselines(snapshotJson, liveUndoAtExport, liveRedoAtExport);
      setRecoveryError(null);
      return ckptRev;
    } catch (err) {
      if (sessionGenerationRef.current === generation && engineRef.current === eng) {
        txSinceCheckpointRef.current = Math.max(txSinceCheckpointRef.current, prevCount);
        setRecoveryError(err instanceof Error ? err.message : String(err));
      }
      return null;
    } finally {
      recoveryCompactionRunningRef.current = false;
    }
  }, [recordCheckpointBaselines]);

  const maybeCompactRecovery = useCallback(async () => {
    if (txSinceCheckpointRef.current < RECOVERY_COMPACTION_TX_INTERVAL) return;
    await runRecoveryCompaction();
  }, [runRecoveryCompaction]);

  // M02.9 recovery-queue correctness: scheduling/liveness (single drain
  // owner, lost-wakeup-safe retries with bounded backoff, generation
  // fencing at every await, pending-count synchronization on every exit)
  // lives in RecoveryFlushQueue; this shell wires it to the engine, the
  // RLC-01 simulation, checkpoint compaction, and native append/ack.
  // Acknowledgement happens only after durable native persistence (append
  // resolution or checkpoint resolution) and only when the engine applies
  // it to the captured document.
  const flushRecoveryQueue = useCallback(() => {
    let queue = recoveryFlushQueueRef.current;
    if (!queue) {
      queue = new RecoveryFlushQueue({
        isEnabled: () => engineRef.current !== null && isTauriRuntime(),
        captureContext: () => {
          const eng = engineRef.current;
          if (!eng) return null;
          const documentId = (JSON.parse(eng.view_state_json()) as EditorViewState).document_id;
          return {
            generation: sessionGenerationRef.current,
            documentId,
            engineToken: eng,
          };
        },
        isCurrent: (ctx) => {
          const eng = engineRef.current;
          if (!eng || eng !== ctx.engineToken) return false;
          if (sessionGenerationRef.current !== ctx.generation) return false;
          return (
            (JSON.parse(eng.view_state_json()) as EditorViewState).document_id === ctx.documentId
          );
        },
        fetchRecordsJson: () => engineRef.current?.unacked_journal_records_json() ?? "[]",
        prepareBatch: (recordsJson) => {
          const records = JSON.parse(recordsJson) as Array<{
            action?: { kind?: string };
          }>;
          // RLC-01 boundary simulation over this batch, from acked depths:
          // an Undo/Redo record is replay-safe only while the simulated
          // live depth stays above the count pruned away at checkpoint.
          const droppedUndo = Math.max(
            0,
            checkpointLiveUndoRef.current - checkpointRetainedUndoRef.current,
          );
          const droppedRedo = Math.max(
            0,
            checkpointLiveRedoRef.current - checkpointRetainedRedoRef.current,
          );
          const simulation = simulateJournalBatch(
            ackedUndoDepthRef.current,
            ackedRedoDepthRef.current,
            droppedUndo,
            droppedRedo,
            records.map((record) => record.action?.kind ?? "apply_transaction"),
          );
          return {
            crossed: simulation.crossed,
            undoAfter: simulation.undoAfter,
            redoAfter: simulation.redoAfter,
          };
        },
        compact: () => runRecoveryCompaction(),
        append: (ctx, recordsJson) =>
          recoveryAppendRecordsNative(ctx.documentId, ctx.generation, recordsJson),
        ackAppended: (ctx, revision, undoAfter, redoAfter) => {
          const eng = engineRef.current;
          if (!eng || eng !== ctx.engineToken) return false;
          const applied = eng.ack_journal_revision(ctx.documentId, BigInt(revision));
          if (applied) {
            ackedUndoDepthRef.current = undoAfter;
            ackedRedoDepthRef.current = redoAfter;
          }
          return applied;
        },
        ackCheckpoint: (ctx, revision) => {
          const eng = engineRef.current;
          if (!eng || eng !== ctx.engineToken) return false;
          const applied = eng.ack_journal_revision(ctx.documentId, BigInt(revision));
          if (applied) {
            ackedUndoDepthRef.current = checkpointLiveUndoRef.current;
            ackedRedoDepthRef.current = checkpointLiveRedoRef.current;
          }
          return applied;
        },
        syncPending: () => {
          const eng = engineRef.current;
          if (eng) setRecoveryPendingCount(eng.pending_journal_count());
        },
        setError: setRecoveryError,
        maybeCompact: () => maybeCompactRecovery(),
        schedule: (fn, delayMs) => setTimeout(fn, delayMs),
      });
      recoveryFlushQueueRef.current = queue;
    }
    queue.flush();
  }, [maybeCompactRecovery, runRecoveryCompaction]);

  const initNativeRecoverySnapshot = useCallback(
    async (
      eng: VektaWasmEngine,
      filePath: string | null,
      createdAt: number | null,
      generation: string,
    ) => {
      if (!isTauriRuntime()) return;
      try {
        const snapshotJson = eng.export_snapshot_json(
          filePath,
          createdAt !== null ? BigInt(createdAt) : null,
        );
        await recoveryInitSnapshotNative(snapshotJson, generation);
        recordCheckpointBaselines(snapshotJson, eng.undo_depth(), eng.redo_depth());
        setRecoveryError(null);
      } catch (err) {
        setRecoveryError(err instanceof Error ? err.message : String(err));
        throw err;
      }
    },
    [recordCheckpointBaselines],
  );

  const activateNativeRecoverySession = useCallback(
    async (
      eng: VektaWasmEngine,
      filePath: string | null,
      createdAt: number | null,
      resetRecovery = false,
    ) => {
      if (!isTauriRuntime()) return;
      const sessionView = JSON.parse(eng.view_state_json()) as EditorViewState;
      const generation = crypto.randomUUID();
      await recoveryActivateSessionNative(
        sessionView.document_id,
        generation,
        filePath,
        resetRecovery,
      );
      sessionGenerationRef.current = generation;
      await initNativeRecoverySnapshot(eng, filePath, createdAt, generation);
    },
    [initNativeRecoverySnapshot],
  );

  // Initialize WASM engine and check crash recovery on mount
  useEffect(() => {
    let disposed = false;
    async function boot() {
      try {
        await initWasm();
      } catch (err) {
        // Startup failure must surface explicitly (5.4): previously this
        // rejection left the app on "Initializing…" forever.
        if (!disposed) {
          setStartupError(err instanceof Error ? err.message : String(err));
        }
        return;
      }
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
          await activateNativeRecoverySession(eng, null, null);
          if (!isTauriRuntime() && !disposed) {
            // Experimental browser autosave restore (OPFS/IndexedDB).
            // Whole-archive snapshot only — not journal recovery.
            try {
              const saved = await loadBrowserAutosave();
              if (saved && saved.byteLength > MAX_BROWSER_ARCHIVE_BYTES) {
                // Oversized stored snapshot (P5 ingress bound): discard
                // without applying; fresh document boots instead.
                void clearBrowserAutosave();
                setBrowserNotice("Browser autosave was too large and was discarded");
              } else if (saved && !autosaveEnabledRef.current) {
                // Preference consistency (P3): autosave off means no
                // restore and no stale snapshot carried forward.
                void clearBrowserAutosave();
              } else if (saved && !disposed) {
                const payload = JSON.parse(eng.load_archive_bytes(saved)) as {
                  document_json: string;
                  created_at_unix_ms: number;
                };
                eng.load_document_json(payload.document_json, false);
                sessionGenerationRef.current = crypto.randomUUID();
                createdAtUnixMsRef.current = payload.created_at_unix_ms;
                setCreatedAtUnixMs(payload.created_at_unix_ms);
                setBrowserNotice("Recovered browser autosave (experimental)");
                syncViewFromEngine(eng);
              }
            } catch {
              // Corrupt/unreadable browser autosave: clear it so it is
              // not retried every boot, and fall through to the fresh
              // document; downloads remain the durable save.
              void clearBrowserAutosave();
            }
          }
          setNativeSessionReady(true);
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
  }, [activateNativeRecoverySession, syncViewFromEngine]);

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
    async (
      forceSaveAs: boolean,
      isAutosave: boolean,
      retryOptions?: SaveRetryOptions,
    ): Promise<boolean> => {
      return enqueueSave(async () => {
        lastSaveConflictRef.current = false;
        const eng = engineRef.current;
        if (!eng) return false;
        const currentView = JSON.parse(eng.view_state_json()) as EditorViewState;
        const generationAtStart = sessionGenerationRef.current;

        if (isAutosave) {
          if (
            !isTauriRuntime() ||
            !autosaveEnabledRef.current ||
            !currentFilePathRef.current ||
            !currentView.dirty
          ) {
            return false;
          }
          const elapsed = Date.now() - lastCommittedAtMsRef.current;
          if (elapsed < FILE_AUTOSAVE_IDLE_MS - 50) {
            return false;
          }
        }

        const isSameDocument = () =>
          engineRef.current === eng &&
          sessionGenerationRef.current === generationAtStart &&
          (JSON.parse(eng.view_state_json()) as EditorViewState).document_id ===
            currentView.document_id;

        if (!isTauriRuntime()) {
          // Browser saving (M02.9 P2): File System Access where supported
          // (Save updates the retained handle; Save As rebinds only after
          // a successful close; mark_saved only after persistence), else
          // an explicitly labeled Download Copy that never claims saved.
          if (isAutosave || !isSameDocument()) return false;
          const capturedRevision = currentView.revision;
          const docId = currentView.document_id;
          const suggestedName = `${(currentView.title || "Untitled").replace(/[\\/:*?"<>|]/g, "_")}.vekta`;
          if (supportsFileSystemAccess()) {
            try {
              let handle: Awaited<ReturnType<typeof pickSaveHandle>>;
              if (forceSaveAs) {
                handle = await pickSaveHandle(suggestedName);
                if (!handle) return false; // cancelled: handle/dirty preserved
              } else {
                const binding = await getStoredBinding(docId);
                if (binding) {
                  const fp = await fingerprintOf(binding.handle);
                  if (fp.size !== binding.size || fp.lastModified !== binding.lastModified) {
                    setStatusError(
                      `"${binding.handle.name}" changed outside Vekta. Use Save As to choose a destination.`,
                    );
                    return false;
                  }
                  if (!(await ensureWritePermission(binding.handle))) {
                    setStatusError(
                      `Permission denied for "${binding.handle.name}". Use Save As to choose a destination.`,
                    );
                    return false;
                  }
                  handle = binding.handle;
                } else {
                  handle = await pickSaveHandle(suggestedName);
                  if (!handle) return false; // cancelled first save: still untitled/dirty
                }
              }
              if (!isSameDocument()) return false;
              const bytes = eng.export_archive_bytes(createdAtUnixMsRef.current);
              await writeToHandle(handle, bytes); // resolves only after close
              if (!isSameDocument()) return false; // stale completion: never ack
              const fpAfter = await fingerprintOf(handle);
              eng.mark_saved(BigInt(capturedRevision), null);
              eng.ack_journal_revision(docId, BigInt(capturedRevision));
              // Bind only after successful close + ack (Save As rebind
              // point); binding persistence failure is non-fatal.
              await storeBinding(docId, { handle, ...fpAfter });
              const liveRevision = (JSON.parse(eng.view_state_json()) as EditorViewState).revision;
              if (liveRevision === capturedRevision) txSinceCheckpointRef.current = 0;
              setRecoveryError(null);
              setStatusError(null);
              currentFilePathRef.current = handle.name;
              setCurrentFilePath(handle.name);
              currentFileFingerprintRef.current = `${fpAfter.size}:${fpAfter.lastModified}`;
              setCurrentFileFingerprint(`${fpAfter.size}:${fpAfter.lastModified}`);
              setBrowserNotice(`Saved ${handle.name}`);
              syncViewFromEngine(eng);
              return true;
            } catch (err) {
              setStatusError(`Save failed: ${err instanceof Error ? err.message : String(err)}`);
              return false;
            }
          }
          // Download Copy fallback (unsupported browsers): downloads a
          // copy only — never marks saved, never acks as persisted.
          try {
            const bytes = eng.export_archive_bytes(createdAtUnixMsRef.current);
            const blob = new Blob([bytes as unknown as BlobPart], {
              type: "application/octet-stream",
            });
            const url = URL.createObjectURL(blob);
            const anchor = document.createElement("a");
            anchor.href = url;
            anchor.download = suggestedName;
            document.body.appendChild(anchor);
            anchor.click();
            anchor.remove();
            window.setTimeout(() => URL.revokeObjectURL(url), 1000);
            setBrowserNotice(`Downloaded copy of ${suggestedName} (not saved)`);
            return false;
          } catch (err) {
            setStatusError(err instanceof Error ? err.message : String(err));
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
        let targetPath =
          retryOptions?.targetPath ?? (forceSaveAs ? null : currentFilePathRef.current);
        let expectedFingerprint =
          retryOptions && "expectedFingerprint" in retryOptions
            ? (retryOptions.expectedFingerprint ?? null)
            : forceSaveAs
              ? null
              : currentFileFingerprintRef.current;
        let overwriteConfirmed = retryOptions?.overwriteConfirmed ?? false;
        let overwriteFingerprint = retryOptions?.overwriteFingerprint ?? null;
        for (let attempt = 0; attempt < 2; attempt++) {
          let phase: "picker" | "serialize" | "persist" = "picker";
          try {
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
              expectedFingerprint = null;
            }

            phase = "serialize";
            const docJson = eng.export_document_json();
            const effectiveCreatedAt = forceSaveAs ? null : createdAtUnixMsRef.current;
            const snapJson = eng.export_snapshot_json(
              targetPath,
              effectiveCreatedAt !== null ? BigInt(effectiveCreatedAt) : null,
            );
            phase = "persist";
            const saved = await saveVektaDocumentNative({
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
              lastSaveConflictRef.current = true;
              setPendingFileConflict({
                path: targetPath,
                expectedFingerprint,
                currentFingerprint: saved.current_fingerprint,
              });
              setStatusError(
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
              txSinceCheckpointRef.current = 0;
              setRecoveryError(null);
              setStatusError(null);
            } else {
              setRecoveryError(saved.warning);
              setStatusError(
                `Saved "${saved.saved.path}" at revision ${saved.saved.saved_revision}, but recovery checkpointing failed: ${saved.warning}`,
              );
            }
            createdAtUnixMsRef.current = saved.saved.created_at_unix_ms;
            currentFilePathRef.current = saved.saved.path;
            currentFileFingerprintRef.current = saved.fingerprint;
            setCurrentFilePath(saved.saved.path);
            setRecoveredFilePath(null);
            setCurrentFileFingerprint(saved.fingerprint);
            setCreatedAtUnixMs(saved.saved.created_at_unix_ms);
            setPendingFileConflict(null);
            setConfirmConflictReload(false);
            if (degradedOriginalRef.current) {
              setShowRetireOriginalPrompt(true);
            }
            syncViewFromEngine(eng);
            return true;
          } catch (err) {
            const message = err instanceof Error ? err.message : String(err);
            if (message.includes("access denied") && targetPath === recoveredFilePathRef.current) {
              // S13: the historical recovered path is informational only and
              // is not an authorized save destination. Drop it as a target.
              // A manual save retries ONCE through the native dialog within
              // this same queued task (bounded loop above — never a
              // recursive re-enqueue, which deadlocked the save queue);
              // autosave silently stops targeting it (edits remain safe in
              // crash recovery).
              currentFilePathRef.current = null;
              setCurrentFilePath(null);
              currentFileFingerprintRef.current = null;
              setCurrentFileFingerprint(null);
              if (!isAutosave && attempt === 0) {
                targetPath = null;
                expectedFingerprint = null;
                overwriteConfirmed = false;
                overwriteFingerprint = null;
                continue;
              }
              if (!isAutosave) {
                setStatusError(
                  `Save failed: access denied for "${targetPath}". Choose a different location.`,
                );
              }
              return false;
            }
            setStatusError(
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
      void enqueueLifecycle(() => executeSerializedSave(false, true));
    }, FILE_AUTOSAVE_IDLE_MS);
  }, [cancelPendingAutosave, enqueueLifecycle, executeSerializedSave]);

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

  // Browser autosave (experimental): debounced whole-archive write to
  // OPFS/IndexedDB. Only when the user enabled autosave in the browser;
  // native file autosave remains the Tauri path.
  const scheduleBrowserAutosave = useCallback(() => {
    if (isTauriRuntime() || !autosaveEnabledRef.current) return;
    const engAtSchedule = engineRef.current;
    if (!engAtSchedule) return;
    // Generation fencing (M02.9 P3): capture session generation +
    // document identity now; a transition before the timer fires (or
    // during the write) drops the stale snapshot instead of letting
    // it resurrect the previous document after New/Open.
    const genAtSchedule = sessionGenerationRef.current;
    let docIdAtSchedule = "";
    try {
      docIdAtSchedule = (JSON.parse(engAtSchedule.view_state_json()) as EditorViewState)
        .document_id;
    } catch {
      return;
    }
    if (browserAutosaveTimerRef.current !== null) {
      window.clearTimeout(browserAutosaveTimerRef.current);
    }
    browserAutosaveTimerRef.current = window.setTimeout(() => {
      browserAutosaveTimerRef.current = null;
      if (sessionGenerationRef.current !== genAtSchedule) return;
      const eng = engineRef.current;
      if (!eng) return;
      try {
        const liveId = (JSON.parse(eng.view_state_json()) as EditorViewState).document_id;
        if (liveId !== docIdAtSchedule) return;
        if (sessionGenerationRef.current !== genAtSchedule) return;
        const bytes = eng.export_archive_bytes(createdAtUnixMsRef.current);
        void saveBrowserAutosave(bytes);
      } catch {
        // Storage unavailable/full: downloads remain the durable save.
      }
    }, 1500);
  }, []);

  const handleTransactionCommitted = useCallback(
    (operationError?: string) => {
      const eng = engineRef.current;
      // Drain every queued outcome in commit order (3.2): the engine queue
      // is bounded and ordered; a single take could strand earlier ones.
      const outcomes: Array<{ view: { revision: number }; render_error: string | null }> = [];
      let outcomeJson = eng?.take_mutation_outcome_json();
      while (outcomeJson) {
        outcomes.push(
          JSON.parse(outcomeJson) as {
            view: { revision: number };
            render_error: string | null;
          },
        );
        outcomeJson = eng?.take_mutation_outcome_json();
      }
      if (outcomes.length === 0) {
        if (operationError?.includes("GPU_RECOVERY_REQUIRED:")) {
          setGpuRecoverySignal((signal) => signal + 1);
        }
        if (operationError) setStatusError(operationError);
        return false;
      }
      const outcome = outcomes[outcomes.length - 1];

      const nextView = refreshViewState();
      lastCommittedAtMsRef.current = Date.now();
      for (const drained of outcomes) {
        if (nextView && drained.view.revision !== lastRevisionTrackedRef.current) {
          lastRevisionTrackedRef.current = drained.view.revision;
          txSinceCheckpointRef.current += 1;
        }
      }
      scheduleAutosaveIfEligible();
      scheduleBrowserAutosave();
      void flushRecoveryQueue();
      const renderError =
        [...outcomes].reverse().find((o) => o.render_error)?.render_error ?? operationError;
      if (renderError?.includes("GPU_RECOVERY_REQUIRED:")) {
        setGpuRecoverySignal((signal) => signal + 1);
      }
      setStatusError(
        renderError?.startsWith("INSPECTOR_EDIT_REJECTED:")
          ? `Pending inspector edit was rejected and discarded: ${renderError.slice("INSPECTOR_EDIT_REJECTED:".length).trim()}`
          : renderError
            ? `Edit committed at revision ${outcome.view.revision}, but rendering failed: ${renderError}`
            : null,
      );
      return true;
    },
    [flushRecoveryQueue, refreshViewState, scheduleAutosaveIfEligible, scheduleBrowserAutosave],
  );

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
        handleTransactionCommitted(err instanceof Error ? err.message : String(err));
      }
    },
    [handleTransactionCommitted],
  );

  const commitDocumentTitle = useCallback(() => {
    setEditingTitle(false);
    const trimmed = draftTitle.trim();
    if (!trimmed || !view || trimmed === view.title) return;
    runCommands("Rename Document", [{ type: "set_document_title", title: trimmed }]);
  }, [draftTitle, runCommands, view]);

  const handleDuplicatePage = useCallback(
    (pageId: string) => {
      const eng = engineRef.current;
      if (!eng) return;
      try {
        eng.duplicate_page(pageId);
        handleTransactionCommitted();
      } catch (err) {
        handleTransactionCommitted(err instanceof Error ? err.message : String(err));
      }
    },
    [handleTransactionCommitted],
  );

  const handleUndo = useCallback(() => {
    const eng = engineRef.current;
    if (!eng) return;
    try {
      eng.undo();
      handleTransactionCommitted();
    } catch (err) {
      const message = err instanceof Error ? err.message : String(err);
      if (!message.toLowerCase().includes("nothing to undo")) {
        handleTransactionCommitted(message);
      }
    }
  }, [handleTransactionCommitted]);

  const handleRedo = useCallback(() => {
    const eng = engineRef.current;
    if (!eng) return;
    try {
      eng.redo();
      handleTransactionCommitted();
    } catch (err) {
      const message = err instanceof Error ? err.message : String(err);
      if (!message.toLowerCase().includes("nothing to redo")) {
        handleTransactionCommitted(message);
      }
    }
  }, [handleTransactionCommitted]);

  const handleSelectTool = useCallback((next: CanvasTool) => {
    setTool(next);
    engineRef.current?.set_tool(next);
  }, []);

  const handleToggleGuides = useCallback(() => {
    const eng = engineRef.current;
    if (!eng) return;
    const currentView = JSON.parse(eng.view_state_json()) as EditorViewState;
    eng.set_guides_visible(!currentView.guides_visible);
    refreshViewState();
  }, [refreshViewState]);

  const handleGroupSelection = useCallback(() => {
    const eng = engineRef.current;
    if (!eng) return;
    try {
      if (eng.group_selection()) {
        setStatusError(null);
        handleTransactionCommitted();
      }
    } catch (err) {
      setStatusError(err instanceof Error ? err.message : String(err));
    }
  }, [handleTransactionCommitted]);

  const handleUngroupSelection = useCallback(() => {
    const eng = engineRef.current;
    if (!eng) return;
    try {
      if (eng.ungroup_selection()) {
        setStatusError(null);
        handleTransactionCommitted();
      }
    } catch (err) {
      setStatusError(err instanceof Error ? err.message : String(err));
    }
  }, [handleTransactionCommitted]);

  const performSave = useCallback(
    async (forceSaveAs: boolean): Promise<boolean> => {
      cancelPendingAutosave();
      commitInspectorRef.current?.();
      return enqueueLifecycle(() => executeSerializedSave(forceSaveAs, false));
    },
    [cancelPendingAutosave, enqueueLifecycle, executeSerializedSave],
  );

  const executeNewSession = useCallback(async () => {
    const eng = engineRef.current;
    if (!eng) return;
    cancelPendingAutosave();
    const prevDocId = (JSON.parse(eng.view_state_json()) as EditorViewState).document_id;
    const resetForFreshDocument = () => {
      ackedUndoDepthRef.current = 0;
      ackedRedoDepthRef.current = 0;
      txSinceCheckpointRef.current = 0;
      lastRevisionTrackedRef.current = 0;
      createdAtUnixMsRef.current = null;
      currentFilePathRef.current = null;
      currentFileFingerprintRef.current = null;
      setCurrentFilePath(null);
      setCurrentFileFingerprint(null);
      setRecoveredFilePath(null);
      degradedOriginalRef.current = null;
      setCreatedAtUnixMs(null);
      setStatusError(null);
    };
    try {
      if (isTauriRuntime()) {
        // M02.9 P6: create and activate the new session first; retire the
        // previous recovery only after the switch succeeded, so a failed
        // creation/activation never destroys previous recovery evidence.
        const prevGeneration = sessionGenerationRef.current;
        const outcome = await switchDocument({
          load: () => {
            setNativeSessionReady(false);
            eng.new_untitled();
            resetForFreshDocument();
          },
          activate: () => activateNativeRecoverySession(eng, null, null),
          shouldRetirePrevious: () => true,
          retirePrevious: () => recoveryRetirePreviousAfterSwitchNative(prevDocId, prevGeneration),
        });
        if (outcome.retireError) {
          setStatusError(
            `Previous recovery could not be retired: ${outcome.retireError instanceof Error ? outcome.retireError.message : String(outcome.retireError)}`,
          );
        }
      } else {
        void clearBrowserAutosave();
        void clearBinding(prevDocId);
        // Browser session-generation advancement (P2/P3 fencing base):
        // stale async completions from the previous document must
        // never ack into the new one.
        sessionGenerationRef.current = crypto.randomUUID();
        setBrowserNotice(null);
        setNativeSessionReady(false);
        eng.new_untitled();
        resetForFreshDocument();
        await activateNativeRecoverySession(eng, null, null);
      }
      setNativeSessionReady(true);
      syncViewFromEngine(eng);
    } catch (err) {
      setStatusError(err instanceof Error ? err.message : String(err));
    }
  }, [activateNativeRecoverySession, cancelPendingAutosave, syncViewFromEngine]);

  // Legacy file-input cancellation settlement (M02.9 P3 finding 4):
  // Chromium fires `cancel` on the input when the picker is dismissed;
  // without this the pending promise (and the lifecycle queue holding
  // it) never settles.
  useEffect(() => {
    const el = browserFileInputRef.current;
    if (!el) return;
    const onCancel = () => {
      const resolve = browserFileResolverRef.current;
      browserFileResolverRef.current = null;
      resolve?.(null);
    };
    el.addEventListener("cancel", onCancel);
    return () => el.removeEventListener("cancel", onCancel);
  }, []);

  const pickBrowserFile = useCallback((): Promise<File | null> => {
    return new Promise((resolve) => {
      // A previous pending pick (dialog cancelled without a change
      // event) resolves as cancelled so no caller hangs or races.
      browserFileResolverRef.current?.(null);
      browserFileResolverRef.current = resolve;
      browserFileInputRef.current?.click();
    });
  }, []);

  const executeOpenSession = useCallback(async () => {
    const eng = engineRef.current;
    if (!eng) return;

    if (!isTauriRuntime()) {
      const prevDocIdForOpen = (JSON.parse(eng.view_state_json()) as EditorViewState).document_id;
      let file: File | null = null;
      let pickedHandle: Awaited<ReturnType<typeof pickOpenHandle>> = null;
      if (supportsFileSystemAccess()) {
        try {
          pickedHandle = await pickOpenHandle();
        } catch (err) {
          setStatusError(
            `Open dialog could not be opened: ${err instanceof Error ? err.message : String(err)}`,
          );
          return;
        }
        if (!pickedHandle) return; // cancelled: state preserved
        try {
          file = await pickedHandle.getFile();
        } catch (err) {
          setStatusError(
            `Could not read the selected file: ${err instanceof Error ? err.message : String(err)}`,
          );
          return;
        }
      } else {
        file = await pickBrowserFile();
        if (!file) return;
      }
      // Ingress bound (M02.9 P5): reject from metadata BEFORE reading
      // the file into memory; active document untouched on rejection.
      if (file.size > MAX_BROWSER_ARCHIVE_BYTES) {
        setStatusError(archiveTooLargeMessage(file.size));
        return;
      }
      try {
        const bytes = new Uint8Array(await file.arrayBuffer());
        const payload = JSON.parse(eng.load_archive_bytes(bytes)) as {
          document_json: string;
          created_at_unix_ms: number;
          file_fingerprint: string;
        };
        cancelPendingAutosave();
        setNativeSessionReady(false);
        eng.load_document_json(payload.document_json, true);
        ackedUndoDepthRef.current = 0;
        ackedRedoDepthRef.current = 0;
        const loadedView = JSON.parse(eng.view_state_json()) as EditorViewState;
        txSinceCheckpointRef.current = 0;
        lastRevisionTrackedRef.current = loadedView.revision;
        createdAtUnixMsRef.current = payload.created_at_unix_ms;
        currentFilePathRef.current = file.name;
        currentFileFingerprintRef.current = payload.file_fingerprint;
        setCurrentFilePath(file.name);
        setCurrentFileFingerprint(payload.file_fingerprint);
        setRecoveredFilePath(null);
        degradedOriginalRef.current = null;
        setCreatedAtUnixMs(payload.created_at_unix_ms);
        setStatusError(null);
        setPendingFileConflict(null);
        setConfirmConflictReload(false);
        setNativeSessionReady(true);
        // Browser transition: advance generation (fencing), drop the
        // previous document's file binding, retain the new handle.
        sessionGenerationRef.current = crypto.randomUUID();
        if (prevDocIdForOpen !== loadedView.document_id) {
          void clearBinding(prevDocIdForOpen);
        }
        if (pickedHandle) {
          try {
            await storeBinding(loadedView.document_id, {
              handle: pickedHandle,
              ...(await fingerprintOf(pickedHandle)),
            });
          } catch {
            // Binding is an optimization; import already succeeded.
          }
        }
        syncViewFromEngine(eng);
        // Make the imported document the browser autosave immediately,
        // so a reload restores it rather than the previous document.
        try {
          void saveBrowserAutosave(eng.export_archive_bytes(payload.created_at_unix_ms));
        } catch {
          // Downloads/import source file remain durable.
        }
        setBrowserNotice(`Opened ${file.name} (browser import)`);
      } catch (err) {
        setStatusError(err instanceof Error ? err.message : String(err));
      }
      return;
    }

    let chosenPath: string | null;
    try {
      chosenPath = await pickOpenVektaPath();
    } catch (err) {
      // Picker execution inside the error boundary (M02.9 P4): dialog
      // failures surface as status errors, never unhandled rejections.
      setStatusError(
        `Open dialog could not be opened: ${err instanceof Error ? err.message : String(err)}`,
      );
      return;
    }
    if (!chosenPath) {
      // Canceled picker leaves current document & undo history intact.
      return;
    }

    try {
      // Validate target before replacing the current session.
      const loaded = await openVektaDocumentNative(chosenPath);
      cancelPendingAutosave();
      const prevDocId = (JSON.parse(eng.view_state_json()) as EditorViewState).document_id;
      const loadedDoc = JSON.parse(loaded.document_json) as {
        id?: string;
        revision?: number;
      };
      // M02.9 P6: load and activate the opened document first; retire the
      // previous recovery only after both succeed (Finding 9 ordering).
      const prevGeneration = sessionGenerationRef.current;
      let loadedView: EditorViewState | null = null;
      const outcome = await switchDocument({
        load: () => {
          setNativeSessionReady(false);
          eng.load_document_json(loaded.document_json, true);
          ackedUndoDepthRef.current = 0;
          ackedRedoDepthRef.current = 0;
          loadedView = JSON.parse(eng.view_state_json()) as EditorViewState;
          txSinceCheckpointRef.current = 0;
          lastRevisionTrackedRef.current = loadedDoc.revision ?? 0;
          createdAtUnixMsRef.current = loaded.created_at_unix_ms;
          currentFilePathRef.current = loaded.path;
          currentFileFingerprintRef.current = loaded.file_fingerprint;
          setCurrentFilePath(loaded.path);
          setCurrentFileFingerprint(loaded.file_fingerprint);
          setRecoveredFilePath(null);
          degradedOriginalRef.current = null;
          setCreatedAtUnixMs(loaded.created_at_unix_ms);
          setStatusError(null);
        },
        activate: () =>
          activateNativeRecoverySession(
            eng,
            loaded.path,
            loaded.created_at_unix_ms,
            loadedView?.document_id === prevDocId,
          ),
        shouldRetirePrevious: () => isTauriRuntime() && loadedDoc.id !== prevDocId,
        retirePrevious: () => recoveryRetirePreviousAfterSwitchNative(prevDocId, prevGeneration),
      });
      if (outcome.retireError) {
        setStatusError(
          `Previous recovery could not be retired: ${outcome.retireError instanceof Error ? outcome.retireError.message : String(outcome.retireError)}`,
        );
      }
      setNativeSessionReady(true);
      syncViewFromEngine(eng);
    } catch (err) {
      setStatusError(err instanceof Error ? err.message : String(err));
    }
  }, [activateNativeRecoverySession, cancelPendingAutosave, pickBrowserFile, syncViewFromEngine]);

  const executeCloseApp = useCallback(async () => {
    try {
      const eng = engineRef.current;
      if (eng && isTauriRuntime()) {
        const docId = (JSON.parse(eng.view_state_json()) as EditorViewState).document_id;
        await recoveryRetireDocumentNative(docId, sessionGenerationRef.current);
      }
      await confirmCloseWindowNative();
    } catch (err) {
      setStatusError(err instanceof Error ? err.message : String(err));
    }
  }, []);

  const resumeConflictIntent = useCallback(async () => {
    const intent = conflictIntentRef.current;
    conflictIntentRef.current = null;
    if (!intent) return;
    if (intent.kind === "new") await executeNewSession();
    if (intent.kind === "open") await executeOpenSession();
    if (intent.kind === "close") await executeCloseApp();
  }, [executeCloseApp, executeNewSession, executeOpenSession]);

  const overwriteFileConflict = useCallback(async () => {
    await enqueueLifecycle(async () => {
      const conflict = pendingFileConflict;
      if (!conflict) return;
      const saved = await executeSerializedSave(false, false, {
        targetPath: conflict.path,
        expectedFingerprint: conflict.expectedFingerprint,
        overwriteConfirmed: true,
        overwriteFingerprint: conflict.currentFingerprint,
      });
      if (saved) await resumeConflictIntent();
    });
  }, [enqueueLifecycle, executeSerializedSave, pendingFileConflict, resumeConflictIntent]);

  const saveFileConflictAs = useCallback(async () => {
    await enqueueLifecycle(async () => {
      const saved = await executeSerializedSave(true, false);
      if (saved) await resumeConflictIntent();
    });
  }, [enqueueLifecycle, executeSerializedSave, resumeConflictIntent]);

  const reloadFileConflict = useCallback(
    async (discardUnsavedEdits = false) => {
      await enqueueLifecycle(async () => {
        const conflict = pendingFileConflict;
        const eng = engineRef.current;
        if (!conflict || !eng || !conflict.currentFingerprint) return;
        const currentView = JSON.parse(eng.view_state_json()) as EditorViewState;
        if (currentView.dirty && !discardUnsavedEdits) {
          setConfirmConflictReload(true);
          return;
        }

        try {
          const loaded = await openVektaDocumentNative(conflict.path);
          if (loaded.file_fingerprint !== conflict.currentFingerprint) {
            setPendingFileConflict({
              ...conflict,
              currentFingerprint: loaded.file_fingerprint,
            });
            setStatusError(
              "The file changed again while reloading. Review the new version before continuing.",
            );
            setConfirmConflictReload(false);
            return;
          }
          const previousDocumentId = currentView.document_id;
          const loadedDocument = JSON.parse(loaded.document_json) as {
            id?: string;
            revision?: number;
          };
          // M02.9 P6 (Finding 9): load and activate first; retire the
          // previous recovery only after both succeed, so a failed load
          // can no longer destroy the previous recovery evidence. The
          // fingerprint re-check above already ran before any of this.
          const prevGeneration = sessionGenerationRef.current;
          let loadedView: EditorViewState | null = null;
          const outcome = await switchDocument({
            load: () => {
              setNativeSessionReady(false);
              eng.load_document_json(loaded.document_json, true);
              ackedUndoDepthRef.current = 0;
              ackedRedoDepthRef.current = 0;
              loadedView = JSON.parse(eng.view_state_json()) as EditorViewState;
              txSinceCheckpointRef.current = 0;
              lastRevisionTrackedRef.current = loadedDocument.revision ?? 0;
              createdAtUnixMsRef.current = loaded.created_at_unix_ms;
              currentFilePathRef.current = loaded.path;
              currentFileFingerprintRef.current = loaded.file_fingerprint;
              setCurrentFilePath(loaded.path);
              setCurrentFileFingerprint(loaded.file_fingerprint);
              setRecoveredFilePath(null);
              degradedOriginalRef.current = null;
              setCreatedAtUnixMs(loaded.created_at_unix_ms);
            },
            activate: () =>
              activateNativeRecoverySession(
                eng,
                loaded.path,
                loaded.created_at_unix_ms,
                loadedView?.document_id === previousDocumentId,
              ),
            shouldRetirePrevious: () =>
              isTauriRuntime() && loadedDocument.id !== previousDocumentId,
            retirePrevious: () =>
              recoveryRetirePreviousAfterSwitchNative(previousDocumentId, prevGeneration),
          });
          setNativeSessionReady(true);
          setPendingFileConflict(null);
          setConfirmConflictReload(false);
          setStatusError(null);
          syncViewFromEngine(eng);
          if (outcome.retireError) {
            setStatusError(
              `Previous recovery could not be retired: ${outcome.retireError instanceof Error ? outcome.retireError.message : String(outcome.retireError)}`,
            );
          }
          await resumeConflictIntent();
        } catch (err) {
          setStatusError(err instanceof Error ? err.message : String(err));
        }
      });
    },
    [
      enqueueLifecycle,
      activateNativeRecoverySession,
      pendingFileConflict,
      resumeConflictIntent,
      syncViewFromEngine,
    ],
  );

  const runIntentWithDirtyCheck = useCallback(
    async (intent: PendingIntent) => {
      await enqueueLifecycle(async () => {
        cancelPendingAutosave();
        commitInspectorRef.current?.();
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
      });
    },
    [
      cancelPendingAutosave,
      enqueueLifecycle,
      executeCloseApp,
      executeNewSession,
      executeOpenSession,
    ],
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
        handleTransactionCommitted();
      }
    } catch (err) {
      handleTransactionCommitted(err instanceof Error ? err.message : String(err));
    }
  }, [handleTransactionCommitted]);

  const handleDuplicateSelection = useCallback(() => {
    const eng = engineRef.current;
    if (!eng) return;
    try {
      if (eng.duplicate_selection()) {
        handleTransactionCommitted();
      }
    } catch (err) {
      handleTransactionCommitted(err instanceof Error ? err.message : String(err));
    }
  }, [handleTransactionCommitted]);

  const runEditorAction = useCallback(
    (action: EditorAction) => {
      switch (action) {
        case "new":
          void runIntentWithDirtyCheck({ kind: "new" });
          break;
        case "open":
          void runIntentWithDirtyCheck({ kind: "open" });
          break;
        case "save":
          void performSave(false);
          break;
        case "save-as":
          void performSave(true);
          break;
        case "undo":
          handleUndo();
          break;
        case "redo":
          handleRedo();
          break;
        case "copy":
          void handleCopySelection();
          break;
        case "paste":
          void handlePasteClipboard();
          break;
        case "duplicate":
          handleDuplicateSelection();
          break;
        case "delete": {
          const eng = engineRef.current;
          if (!eng) break;
          const currentView = JSON.parse(eng.view_state_json()) as EditorViewState;
          if (currentView.selection.length > 0) {
            runCommands("Delete Selection", [
              { type: "delete_nodes", node_ids: currentView.selection },
            ]);
          }
          break;
        }
        case "group":
          handleGroupSelection();
          break;
        case "ungroup":
          handleUngroupSelection();
          break;
        case "zoom-in":
          engineRef.current?.zoom_step(1);
          canvasHandleRef.current?.syncCamera();
          break;
        case "zoom-out":
          engineRef.current?.zoom_step(-1);
          canvasHandleRef.current?.syncCamera();
          break;
        case "zoom-100":
          engineRef.current?.zoom_100();
          canvasHandleRef.current?.syncCamera();
          break;
        case "zoom-selection":
          engineRef.current?.zoom_selection();
          canvasHandleRef.current?.syncCamera();
          break;
        case "fit-page":
          engineRef.current?.fit_active_page();
          canvasHandleRef.current?.syncCamera();
          break;
        case "fit-content":
          engineRef.current?.fit_content();
          canvasHandleRef.current?.syncCamera();
          break;
        case "fit-frame": {
          const eng = engineRef.current;
          if (eng) {
            const current = JSON.parse(eng.view_state_json()) as EditorViewState;
            const frameId = current.selection[0];
            if (frameId) eng.fit_frame(frameId);
          }
          canvasHandleRef.current?.syncCamera();
          break;
        }
        case "toggle-guides":
          handleToggleGuides();
          break;
        case "toggle-ui":
          setUiHidden((prev) => !prev);
          break;
        case "tool-select":
          handleSelectTool("select");
          break;
        case "tool-hand":
          handleSelectTool("hand");
          break;
        case "tool-rectangle":
          handleSelectTool("rectangle");
          break;
        case "tool-frame":
          handleSelectTool("frame");
          break;
      }
    },
    [
      handleCopySelection,
      handleDuplicateSelection,
      handleGroupSelection,
      handlePasteClipboard,
      handleRedo,
      handleSelectTool,
      handleToggleGuides,
      handleUndo,
      handleUngroupSelection,
      performSave,
      runCommands,
      runIntentWithDirtyCheck,
    ],
  );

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
      // Escape closes the canvas context menu even when focus is outside it
      // (the guard below would otherwise swallow the key entirely).
      if (e.key === "Escape" && document.querySelector("[data-editor-context-menu]")) {
        e.preventDefault();
        setContextMenuPosition(null);
        return;
      }
      if (
        !nativeSessionReady ||
        dirtyGuardIntent !== null ||
        pendingFileConflict !== null ||
        confirmConflictReload ||
        pendingRecovery !== null ||
        document.querySelector('details[open] [role="menu"]') ||
        document.querySelector("[data-editor-context-menu]") ||
        document.querySelector('[role="dialog"]')
      ) {
        return;
      }
      const target = e.target as HTMLElement | null;
      const isEditingInput =
        target?.tagName === "INPUT" || target?.tagName === "TEXTAREA" || target?.isContentEditable;

      const mod = e.ctrlKey || e.metaKey;
      if (mod && e.key.toLowerCase() === "s") {
        e.preventDefault();
        runEditorAction(e.shiftKey ? "save-as" : "save");
        return;
      }
      if (mod && e.key.toLowerCase() === "o") {
        e.preventDefault();
        runEditorAction("open");
        return;
      }
      if (mod && e.key.toLowerCase() === "n") {
        e.preventDefault();
        runEditorAction("new");
        return;
      }

      // Let focused text/number inputs handle their own undo/redo, copy/paste, and editing keys.
      if (isEditingInput) return;

      // Space-pan ownership: never hijack Space from interactive elements
      // (buttons, tree items, menu items, tabs, summaries...), where Space
      // is the native activation key. Canvas/body keep space-pan.
      const isInteractiveTarget =
        target?.closest?.(
          'button, a[href], input, select, textarea, [contenteditable="true"], [role="button"], [role="treeitem"], [role="menuitem"], [role="menuitemradio"], [role="tab"], [role="option"], summary',
        ) != null;

      if (e.code === "Space" && !mod && !e.altKey && !isInteractiveTarget) {
        e.preventDefault();
        if (!e.repeat) {
          setSpacePressed(true);
        }
        return;
      }

      if (mod && (e.key === "=" || e.key === "+" || e.code === "Equal" || e.code === "NumpadAdd")) {
        e.preventDefault();
        runEditorAction("zoom-in");
        return;
      }
      if (
        mod &&
        (e.key === "-" || e.key === "_" || e.code === "Minus" || e.code === "NumpadSubtract")
      ) {
        e.preventDefault();
        runEditorAction("zoom-out");
        return;
      }
      if (mod && (e.code === "Digit0" || e.code === "Numpad0" || e.key === "0")) {
        e.preventDefault();
        runEditorAction("fit-page");
        return;
      }
      if (!mod && !e.altKey && e.shiftKey && e.code === "Digit1") {
        e.preventDefault();
        runEditorAction("fit-content");
        return;
      }
      if (!mod && !e.altKey && e.shiftKey && e.code === "Digit2") {
        e.preventDefault();
        runEditorAction("zoom-selection");
        return;
      }
      if (mod && !e.shiftKey && (e.code === "Digit1" || e.code === "Numpad1" || e.key === "1")) {
        e.preventDefault();
        runEditorAction("zoom-100");
        return;
      }
      if (mod && (e.code === "Semicolon" || e.key === ";")) {
        e.preventDefault();
        runEditorAction("toggle-guides");
        return;
      }
      if (mod && e.key.toLowerCase() === "g") {
        e.preventDefault();
        runEditorAction(e.shiftKey ? "ungroup" : "group");
        return;
      }

      if (mod && !e.shiftKey && e.key.toLowerCase() === "c") {
        e.preventDefault();
        runEditorAction("copy");
        return;
      }
      if (mod && !e.shiftKey && e.key.toLowerCase() === "v") {
        e.preventDefault();
        runEditorAction("paste");
        return;
      }
      if (mod && !e.shiftKey && e.key.toLowerCase() === "d") {
        e.preventDefault();
        runEditorAction("duplicate");
        return;
      }

      if (mod && e.key.toLowerCase() === "z" && !e.shiftKey) {
        e.preventDefault();
        runEditorAction("undo");
        return;
      }
      if (mod && ((e.key.toLowerCase() === "z" && e.shiftKey) || e.key.toLowerCase() === "y")) {
        e.preventDefault();
        runEditorAction("redo");
        return;
      }
      if (mod && e.key === "\\") {
        e.preventDefault();
        setUiHidden((prev) => !prev);
        return;
      }

      if (!mod && !e.altKey && !e.shiftKey && e.key.toLowerCase() === "v") {
        runEditorAction("tool-select");
      } else if (!mod && !e.altKey && !e.shiftKey && e.key.toLowerCase() === "r") {
        runEditorAction("tool-rectangle");
      } else if (!mod && !e.altKey && !e.shiftKey && e.key.toLowerCase() === "f") {
        runEditorAction("tool-frame");
      } else if (!mod && !e.altKey && !e.shiftKey && e.key.toLowerCase() === "h") {
        runEditorAction("tool-hand");
      } else if (e.key === "Escape") {
        const canceled = engineRef.current?.cancel_gesture() ?? false;
        if (!canceled) {
          const exited = engineRef.current?.exit_scope() ?? false;
          if (exited) {
            refreshViewState();
          } else if (view?.selection.length) {
            try {
              engineRef.current?.select_node(null);
              handleTransactionCommitted();
            } catch (err) {
              handleTransactionCommitted(err instanceof Error ? err.message : String(err));
            }
            refreshViewState();
          }
        }
      } else if ((e.key === "Delete" || e.key === "Backspace") && view?.selection.length) {
        e.preventDefault();
        runEditorAction("delete");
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
    confirmConflictReload,
    dirtyGuardIntent,
    handleTransactionCommitted,
    nativeSessionReady,
    pendingFileConflict,
    pendingRecovery,
    refreshViewState,
    runEditorAction,
    view?.selection,
  ]);

  const handleDirtyGuardAction = async (choice: "save" | "discard" | "cancel") => {
    await enqueueLifecycle(async () => {
      const intent = dirtyGuardIntent;
      if (!intent) return;
      if (choice === "cancel") {
        setDirtyGuardIntent(null);
        return;
      }
      if (choice === "save") {
        conflictIntentRef.current = intent;
        const saved = await executeSerializedSave(false, false);
        if (!saved) {
          if (lastSaveConflictRef.current) {
            setDirtyGuardIntent(null);
            return;
          }
          conflictIntentRef.current = null;
          setDirtyGuardIntent(null);
          return;
        }
      }
      conflictIntentRef.current = null;
      setDirtyGuardIntent(null);
      if (intent.kind === "new") await executeNewSession();
      if (intent.kind === "open") await executeOpenSession();
      if (intent.kind === "close") await executeCloseApp();
    });
  };

  const handleRecoverSession = async (recover: boolean) => {
    const eng = engineRef.current;
    const bundle = pendingRecovery;
    if (!eng || !bundle) return;

    if (recover) {
      try {
        eng.load_recovery_json(bundle.bundle_json);
        const parsedBundle = JSON.parse(bundle.bundle_json) as {
          snapshot?: {
            created_at_unix_ms?: number | null;
            undo_stack?: unknown[];
            redo_stack?: unknown[];
          };
        };
        ackedUndoDepthRef.current = parsedBundle.snapshot?.undo_stack?.length ?? 0;
        ackedRedoDepthRef.current = parsedBundle.snapshot?.redo_stack?.length ?? 0;
        const recoveredPath = bundle.file_path;
        const recoveredCreatedAt = parsedBundle.snapshot?.created_at_unix_ms ?? null;
        // S13: the recovered path is informational metadata only. It must
        // not become the save target or enable file autosave; the user
        // picks (and thereby authorizes) a destination via the native
        // dialog on first save. Crash-recovery journaling is unaffected.
        setRecoveredFilePath(bundle.file_path);
        if (
          bundle.kind === "degraded" &&
          bundle.original_snapshot_sha256 &&
          bundle.original_document_id
        ) {
          degradedOriginalRef.current = {
            originalDocumentId: bundle.original_document_id,
            snapshotSha256: bundle.original_snapshot_sha256,
            newDocumentId: bundle.document_id,
          };
        }
        createdAtUnixMsRef.current = recoveredCreatedAt;
        setCreatedAtUnixMs(recoveredCreatedAt);
        const recoveredView = syncViewFromEngine(eng);
        txSinceCheckpointRef.current = 0;
        lastRevisionTrackedRef.current = recoveredView.revision;
        await activateNativeRecoverySession(eng, recoveredPath, recoveredCreatedAt, true);
        setPendingRecovery(null);
        setNativeSessionReady(true);
      } catch (err) {
        setStatusError(err instanceof Error ? err.message : String(err));
      }
    } else {
      try {
        const discardGeneration = crypto.randomUUID();
        await recoveryActivateSessionNative(
          bundle.document_id,
          discardGeneration,
          bundle.file_path,
        );
        sessionGenerationRef.current = discardGeneration;
        await recoveryRetireDocumentNative(bundle.document_id, discardGeneration);
        setRecoveredFilePath(null);
        degradedOriginalRef.current = null;
        setPendingRecovery(null);
        txSinceCheckpointRef.current = 0;
        ackedUndoDepthRef.current = 0;
        ackedRedoDepthRef.current = 0;
        await activateNativeRecoverySession(eng, null, null);
        setNativeSessionReady(true);
      } catch (err) {
        setStatusError(err instanceof Error ? err.message : String(err));
      }
    }
  };

  const retryNativeSessionSetup = async () => {
    setStatusError(null);
    try {
      const pending = await recoveryCheckPendingNative();
      if (pending) {
        setPendingRecovery(pending);
        return;
      }
      const eng = engineRef.current;
      if (!eng) throw new Error("Editor engine is not initialized");
      await activateNativeRecoverySession(
        eng,
        currentFilePathRef.current ?? recoveredFilePathRef.current,
        createdAtUnixMsRef.current,
      );
      setNativeSessionReady(true);
      setRecoveryError(null);
      syncViewFromEngine(eng);
      setStatusError(null);
    } catch (err) {
      setStatusError(err instanceof Error ? err.message : String(err));
    }
  };

  const toggleRendererBackend = () => {
    const nextPreference = activeBackend === "cpu" ? "gpu" : "cpu";
    setActiveBackend("initializing");
    setFallbackReason(null);
    setRenderPref(nextPreference);
    setGpuManualRetrySignal((signal) => signal + 1);
  };

  if (startupError) {
    return (
      <div className="flex h-screen w-screen flex-col items-center justify-center gap-4 bg-background p-6 text-center text-sm text-foreground">
        <h1 className="text-lg font-semibold text-white">Failed to start Vekta</h1>
        <p className="max-w-lg text-muted-foreground">{startupError}</p>
        <Button variant="default" onClick={() => window.location.reload()}>
          Reload
        </Button>
      </div>
    );
  }

  if (!engine || !view) {
    return (
      <div className="flex h-screen w-screen items-center justify-center bg-background text-xs text-muted-foreground">
        Initializing Vekta engine...
      </div>
    );
  }

  if (!nativeSessionReady) {
    return (
      <div className="flex h-screen w-screen flex-col items-center justify-center gap-4 bg-background p-6 text-center text-sm text-foreground">
        {pendingRecovery ? (
          <>
            <h1 className="text-lg font-semibold text-white">Recover unsaved work?</h1>
            <p className="max-w-lg text-muted-foreground">
              Vekta found an unretired recovery journal
              {pendingRecovery.file_path
                ? ` for ${pendingRecovery.file_path}`
                : " for an untitled document"}
              . Restore your uncommitted changes or discard them?
            </p>
            <div className="flex gap-3">
              <Button onClick={() => void handleRecoverSession(true)}>Recover</Button>
              <Button variant="outline" onClick={() => void handleRecoverSession(false)}>
                Discard recovery
              </Button>
            </div>
          </>
        ) : (
          <>
            <p>{statusError ?? "Preparing the native recovery session..."}</p>
            {statusError && (
              <Button variant="outline" onClick={() => void retryNativeSessionSetup()}>
                Retry
              </Button>
            )}
          </>
        )}
      </div>
    );
  }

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

  // Browser fallback honesty (M02.9 P2): without File System Access,
  // browser "saves" are downloads of a copy — label them as such.
  const browserDownloadOnly = !isTauriRuntime() && !supportsFileSystemAccess();
  const editorMenus: { label: string; items: EditorMenuItem[] }[] = [
    {
      label: "File",
      items: [
        { label: "New", action: "new", shortcut: "Ctrl+N" },
        { label: "Open…", action: "open", shortcut: "Ctrl+O" },
        {
          label: browserDownloadOnly ? "Download Copy" : "Save",
          action: "save",
          shortcut: "Ctrl+S",
        },
        {
          label: browserDownloadOnly ? "Download Copy As…" : "Save As…",
          action: "save-as",
          shortcut: "Ctrl+Shift+S",
        },
      ],
    },
    {
      label: "Edit",
      items: [
        { label: "Undo", action: "undo", shortcut: "Ctrl+Z", disabled: !view.can_undo },
        { label: "Redo", action: "redo", shortcut: "Ctrl+Shift+Z", disabled: !view.can_redo },
        { label: "Copy", action: "copy", shortcut: "Ctrl+C", disabled: !view.selection.length },
        { label: "Paste", action: "paste", shortcut: "Ctrl+V" },
        {
          label: "Duplicate",
          action: "duplicate",
          shortcut: "Ctrl+D",
          disabled: !view.selection.length,
        },
        {
          label: "Delete",
          action: "delete",
          shortcut: "Delete",
          disabled: !view.selection.length,
        },
        {
          label: "Group",
          action: "group",
          shortcut: "Ctrl+G",
          disabled: view.selection.length < 2,
        },
        {
          label: "Ungroup",
          action: "ungroup",
          shortcut: "Ctrl+Shift+G",
          disabled: !view.selection.length,
        },
      ],
    },
    {
      label: "View",
      items: [
        { label: "Zoom In", action: "zoom-in", shortcut: "Ctrl++" },
        { label: "Zoom Out", action: "zoom-out", shortcut: "Ctrl+-" },
        { label: "Zoom to 100%", action: "zoom-100", shortcut: "Ctrl+1" },
        {
          label: "Zoom to Selection",
          action: "zoom-selection",
          shortcut: "Shift+2",
          disabled: !view.selection.length,
        },
        { label: "Fit Page", action: "fit-page", shortcut: "Ctrl+0" },
        { label: "Fit Content", action: "fit-content", shortcut: "Shift+1" },
        {
          label: "Fit Frame",
          action: "fit-frame",
          disabled: !(view.selection.length === 1 && view.selected_node?.kind === "frame"),
        },
        {
          label: uiHidden ? "Show UI" : "Hide UI",
          action: "toggle-ui",
          shortcut: "Ctrl+\\",
        },
        {
          label: view.guides_visible ? "Hide Guides" : "Show Guides",
          action: "toggle-guides",
          shortcut: "Ctrl+;",
        },
      ],
    },
    {
      label: "Object",
      items: [
        {
          label: "Group",
          action: "group",
          shortcut: "Ctrl+G",
          disabled: view.selection.length < 2,
        },
        {
          label: "Ungroup",
          action: "ungroup",
          shortcut: "Ctrl+Shift+G",
          disabled: !view.selection.length,
        },
        {
          label: "Duplicate",
          action: "duplicate",
          shortcut: "Ctrl+D",
          disabled: !view.selection.length,
        },
        { label: "Delete", action: "delete", shortcut: "Delete", disabled: !view.selection.length },
      ],
    },
  ];

  return (
    <TooltipProvider delayDuration={300}>
      <div
        className={`flex h-screen w-screen flex-col bg-background text-foreground ${uiHidden ? "vekta-ui-hidden" : ""}`}
      >
        {/* Top Studio Toolbar */}
        <header
          className={`flex h-11 shrink-0 items-center justify-between border-b border-border bg-card px-3 ${uiHidden ? "hidden" : ""}`}
        >
          <div className="flex items-center gap-2">
            <div className="flex items-center gap-2 pr-2">
              <VektaMark className="h-6 w-6 shrink-0" />
              <span className="text-xs font-semibold tracking-tight">Vekta</span>
            </div>

            <div className="h-4 w-px bg-border" />

            <nav aria-label="Editor commands" className="flex items-center gap-1">
              {editorMenus.map((menu) => (
                <EditorMenu
                  key={menu.label}
                  label={menu.label}
                  items={menu.items}
                  onAction={runEditorAction}
                />
              ))}
            </nav>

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
            {editingTitle ? (
              <input
                autoFocus
                value={draftTitle}
                onChange={(e) => setDraftTitle(e.target.value)}
                onBlur={commitDocumentTitle}
                onKeyDown={(e) => {
                  if (e.key === "Enter") {
                    e.currentTarget.blur();
                  } else if (e.key === "Escape") {
                    e.stopPropagation();
                    setEditingTitle(false);
                  }
                }}
                aria-label="Document title"
                className="h-6 w-44 rounded border border-primary bg-background px-1.5 text-xs text-foreground outline-none focus-visible:ring-1 focus-visible:ring-ring"
              />
            ) : (
              <span
                className="font-medium text-foreground cursor-text"
                title="Double-click to rename document"
                onDoubleClick={() => {
                  setDraftTitle(view.title);
                  setEditingTitle(true);
                }}
              >
                {view.title}
              </span>
            )}
            {view.dirty && (
              <span
                className="inline-block h-2 w-2 rounded-full bg-warning"
                title="Unsaved changes"
              />
            )}
            <span className="rounded bg-secondary px-1.5 py-0.5 text-[10px] text-muted-foreground">
              r{view.revision}
            </span>
          </div>

          {/* Right Status: Theme + Autosave + Recovery Status + Renderer Backend */}
          <div className="flex items-center gap-2">
            <div className="relative">
              <Button
                variant="outline"
                size="sm"
                aria-haspopup="menu"
                aria-expanded={zoomMenuOpen}
                aria-label={`Zoom ${zoomPercent} percent. Open zoom menu.`}
                onClick={() => {
                  setZoomMenuOpen((prev) => !prev);
                  setDiagnosticsOpen(false);
                }}
              >
                {zoomPercent}%
              </Button>
              {zoomMenuOpen && (
                <>
                  <button
                    type="button"
                    aria-hidden="true"
                    tabIndex={-1}
                    className="fixed inset-0 z-30 cursor-default"
                    onClick={() => setZoomMenuOpen(false)}
                  />
                  <div
                    role="menu"
                    aria-label="Zoom"
                    className="absolute right-0 top-full z-40 mt-1 min-w-44 rounded-md border border-border bg-popover p-1 text-popover-foreground shadow-lg"
                    onKeyDown={(e) => {
                      if (e.key === "Escape") setZoomMenuOpen(false);
                    }}
                  >
                    {(
                      [
                        { label: "Zoom In", action: "zoom-in", shortcut: "Ctrl++" },
                        { label: "Zoom Out", action: "zoom-out", shortcut: "Ctrl+-" },
                        { label: "Zoom to 100%", action: "zoom-100", shortcut: "Ctrl+1" },
                        {
                          label: "Zoom to Selection",
                          action: "zoom-selection",
                          shortcut: "Shift+2",
                          disabled: !view.selection.length,
                        },
                        { label: "Fit Page", action: "fit-page", shortcut: "Ctrl+0" },
                        { label: "Fit Content", action: "fit-content", shortcut: "Shift+1" },
                        {
                          label: "Fit Frame",
                          action: "fit-frame",
                          disabled: !(
                            view.selection.length === 1 && view.selected_node?.kind === "frame"
                          ),
                        },
                      ] as const
                    ).map((item) => (
                      <button
                        key={item.action}
                        type="button"
                        role="menuitem"
                        disabled={"disabled" in item ? item.disabled : false}
                        className="flex w-full items-center justify-between rounded px-2 py-1.5 text-left text-xs hover:bg-accent disabled:pointer-events-none disabled:opacity-45 focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-ring"
                        onClick={() => {
                          setZoomMenuOpen(false);
                          runEditorAction(
                            item.action as
                              | "zoom-in"
                              | "zoom-out"
                              | "zoom-100"
                              | "zoom-selection"
                              | "fit-page"
                              | "fit-content"
                              | "fit-frame",
                          );
                        }}
                      >
                        <span>{item.label}</span>
                        <span className="text-muted-foreground">
                          {"shortcut" in item ? item.shortcut : ""}
                        </span>
                      </button>
                    ))}
                  </div>
                </>
              )}
            </div>

            <div className="relative">
              <Tooltip>
                <TooltipTrigger asChild>
                  <Button
                    variant="outline"
                    size="icon"
                    aria-label="Diagnostics"
                    aria-haspopup="true"
                    aria-expanded={diagnosticsOpen}
                    onClick={() => {
                      setDiagnosticsOpen((prev) => !prev);
                      setZoomMenuOpen(false);
                    }}
                  >
                    <Info />
                  </Button>
                </TooltipTrigger>
                <TooltipContent>Diagnostics</TooltipContent>
              </Tooltip>
              {diagnosticsOpen && (
                <>
                  <button
                    type="button"
                    aria-hidden="true"
                    tabIndex={-1}
                    className="fixed inset-0 z-30 cursor-default"
                    onClick={() => setDiagnosticsOpen(false)}
                  />
                  <div
                    aria-label="Diagnostics details"
                    tabIndex={-1}
                    ref={(el) => el?.focus()}
                    className="absolute right-0 top-full z-40 mt-1 w-64 rounded-md border border-border bg-popover p-3 text-xs text-popover-foreground shadow-lg focus-visible:outline-none"
                    onKeyDown={(e) => {
                      if (e.key === "Escape") setDiagnosticsOpen(false);
                    }}
                  >
                    <div className="mb-2 font-medium">Diagnostics</div>
                    <dl className="space-y-1">
                      <div className="flex justify-between gap-3">
                        <dt className="text-muted-foreground">Revision</dt>
                        <dd>r{view.revision}</dd>
                      </div>
                      <div className="flex justify-between gap-3">
                        <dt className="text-muted-foreground">Renderer</dt>
                        <dd>{activeBackend}</dd>
                      </div>
                      {fallbackReason && (
                        <div className="flex justify-between gap-3">
                          <dt className="text-muted-foreground">Fallback</dt>
                          <dd className="text-right">{fallbackReason}</dd>
                        </div>
                      )}
                      <div className="flex justify-between gap-3">
                        <dt className="text-muted-foreground">Recovery</dt>
                        <dd>
                          {recoveryError ??
                            (isTauriRuntime()
                              ? recoveryPendingCount > 0
                                ? `Pending (${recoveryPendingCount})`
                                : "Synced"
                              : platformStorageLabel())}
                        </dd>
                      </div>
                      <div className="flex justify-between gap-3">
                        <dt className="text-muted-foreground">Saving</dt>
                        <dd>{view.dirty ? "Unsaved changes" : "Saved"}</dd>
                      </div>
                    </dl>
                  </div>
                </>
              )}
            </div>

            <Tooltip>
              <TooltipTrigger asChild>
                <Button
                  variant="outline"
                  size="sm"
                  onClick={() => setThemePreference(nextThemePreference(themePreference))}
                  aria-label={`Theme: ${themePreference}. Click to change.`}
                >
                  {themePreference === "light" ? (
                    <Sun />
                  ) : themePreference === "dark" ? (
                    <Moon />
                  ) : (
                    <Monitor />
                  )}
                  <span className="capitalize">{themePreference}</span>
                </Button>
              </TooltipTrigger>
              <TooltipContent>
                Theme: {themePreference}. Click to cycle system, light, dark.
              </TooltipContent>
            </Tooltip>

            <Tooltip>
              <TooltipTrigger asChild>
                <Button
                  variant={autosaveEnabled ? "activeTool" : "outline"}
                  size="sm"
                  onClick={() => {
                    const next = !autosaveEnabled;
                    setAutosaveEnabled(next);
                    if (!isTauriRuntime()) {
                      try {
                        window.localStorage.setItem("vekta-browser-autosave-enabled", String(next));
                      } catch {
                        // Preference persistence is best-effort.
                      }
                    }
                  }}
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
                className="rounded border border-warning/40 bg-warning/10 px-2 py-0.5 text-[11px] text-warning"
                title={recoveryError ?? "Recovery journal write pending"}
              >
                Recovery pending ({recoveryPendingCount})
              </span>
            ) : (
              <span className="text-[11px] text-muted-foreground">
                {isTauriRuntime() ? "Recovery synced" : platformStorageLabel()}
              </span>
            )}

            {browserNotice && (
              <span
                className="rounded border border-border bg-secondary px-2 py-0.5 text-[11px] text-muted-foreground"
                title={browserNotice}
              >
                {browserNotice}
              </span>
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
          <div
            className={`flex items-center justify-between border-b border-destructive/40 bg-destructive/15 px-3 py-1.5 text-xs text-destructive ${uiHidden ? "hidden" : ""}`}
          >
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
          {/* Left Structure & Layers Sidebar */}
          <aside
            data-panel="layers"
            style={{ width: layersCollapsed ? 34 : layersWidth }}
            className="flex shrink-0 flex-col bg-card"
          >
            {layersCollapsed ? (
              <button
                type="button"
                aria-label="Expand Layers panel"
                title="Expand Layers panel"
                onClick={() => setLayersCollapsed(false)}
                className="flex h-8 items-center justify-center border-b border-border text-muted-foreground hover:bg-accent hover:text-foreground focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-ring"
              >
                <ChevronRight aria-hidden="true" className="size-4" />
              </button>
            ) : (
              <>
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
                      engine.create_page(null, "infinite");
                      handleTransactionCommitted();
                    } catch (err) {
                      handleTransactionCommitted(err instanceof Error ? err.message : String(err));
                    }
                  }}
                  onRenamePage={(pageId, name) => {
                    runCommands("Rename Page", [{ type: "rename_node", node_id: pageId, name }]);
                  }}
                  onDuplicatePage={handleDuplicatePage}
                  onDeletePage={(pageId) => {
                    try {
                      engine.delete_page(pageId);
                      handleTransactionCommitted();
                    } catch (err) {
                      handleTransactionCommitted(err instanceof Error ? err.message : String(err));
                    }
                  }}
                  onReorderPage={(pageId, newIndex) => {
                    try {
                      engine.reorder_page(pageId, newIndex);
                      handleTransactionCommitted();
                    } catch (err) {
                      handleTransactionCommitted(err instanceof Error ? err.message : String(err));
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
                    // Resolve pending inspector edits BEFORE the
                    // selection-driven engine render (alpha.7 flicker
                    // fix): the commit lands through the normal
                    // transaction path first, so no stale-fill frame
                    // can present. The engine also resolves previews
                    // defensively on select for non-shell callers; a
                    // resolve rejection surfaces via
                    // handleTransactionCommitted instead of silently
                    // dropping the pending edit.
                    commitInspectorRef.current?.();
                    try {
                      engine.toggle_select_node(layerId, shiftKey);
                      // Drain any engine-implicit commit outcome
                      // (journal + autosave) before syncing.
                      handleTransactionCommitted();
                    } catch (err) {
                      handleTransactionCommitted(err instanceof Error ? err.message : String(err));
                    }
                    refreshViewState();
                  }}
                  onEnterScope={(containerId) => {
                    commitInspectorRef.current?.();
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
                      engine.reparent_nodes(
                        JSON.stringify(nodeIds),
                        newParentId,
                        index ?? undefined,
                      );
                      handleTransactionCommitted();
                    } catch (err) {
                      handleTransactionCommitted(err instanceof Error ? err.message : String(err));
                    }
                  }}
                  onCollapse={() => setLayersCollapsed(true)}
                />
              </>
            )}
          </aside>

          {!layersCollapsed && (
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
          )}

          {/* Center Interactive WASM Canvas */}
          <main
            data-panel="canvas"
            className="relative min-w-0 flex-1"
            onContextMenu={(event) => {
              event.preventDefault();
              setContextMenuPosition({
                x: Math.min(event.clientX, window.innerWidth - 180),
                y: Math.min(event.clientY, window.innerHeight - 150),
              });
            }}
          >
            <EditorCanvas
              engine={engine}
              preference={renderPref}
              tool={tool}
              pageWidth={view.page_width}
              pageHeight={view.page_height}
              guidesVisible={view.guides_visible}
              spacePressed={spacePressed}
              canvasHandleRef={canvasHandleRef}
              gpuRecoverySignal={gpuRecoverySignal}
              gpuManualRetrySignal={gpuManualRetrySignal}
              onBackendChange={(backend, reason) => {
                setActiveBackend(backend);
                setFallbackReason(reason);
                if (backend !== "initializing") {
                  setStatusError((current) =>
                    current?.includes("GPU_RECOVERY_REQUIRED:") ? null : current,
                  );
                }
              }}
              onToolSync={setTool}
              onToggleGuides={handleToggleGuides}
              onViewStateSync={() => {
                // Canvas selection can implicitly commit a pending
                // inspector preview inside the engine (pointer-down
                // resolve). Drain its outcome (journal/autosave/status)
                // before syncing; a no-op when nothing is pending.
                handleTransactionCommitted();
                refreshViewState();
              }}
              onTransactionCommitted={handleTransactionCommitted}
              onZoomChange={setZoomPercent}
            />
            {!uiHidden && <ToolDock tool={tool} onSelectTool={handleSelectTool} />}
            {contextMenuPosition && (
              <div
                role="menu"
                aria-label="Object context menu"
                data-editor-context-menu
                ref={(el) => {
                  if (el) {
                    el.querySelector<HTMLButtonElement>(
                      '[role="menuitem"]:not(:disabled)',
                    )?.focus();
                  }
                }}
                className="fixed z-50 min-w-44 rounded-md border border-border bg-popover p-1 text-popover-foreground shadow-lg"
                style={{ left: contextMenuPosition.x, top: contextMenuPosition.y }}
                onKeyDown={(event) => {
                  const items = Array.from(
                    event.currentTarget.querySelectorAll<HTMLButtonElement>(
                      '[role="menuitem"]:not(:disabled)',
                    ),
                  );
                  const currentIndex = items.indexOf(event.target as HTMLButtonElement);
                  if (event.key === "Escape") {
                    event.preventDefault();
                    event.stopPropagation();
                    setContextMenuPosition(null);
                  } else if (event.key === "ArrowDown" && items.length > 0) {
                    event.preventDefault();
                    event.stopPropagation();
                    items[(currentIndex + 1) % items.length]?.focus();
                  } else if (event.key === "ArrowUp" && items.length > 0) {
                    event.preventDefault();
                    event.stopPropagation();
                    items[(currentIndex - 1 + items.length) % items.length]?.focus();
                  } else if (event.key === "Home" && items.length > 0) {
                    event.preventDefault();
                    event.stopPropagation();
                    items[0]?.focus();
                  } else if (event.key === "End" && items.length > 0) {
                    event.preventDefault();
                    event.stopPropagation();
                    items[items.length - 1]?.focus();
                  }
                }}
              >
                {(
                  [
                    { label: "Duplicate", action: "duplicate" },
                    { label: "Group", action: "group" },
                    { label: "Ungroup", action: "ungroup" },
                    { label: "Delete", action: "delete" },
                  ] satisfies EditorMenuItem[]
                ).map((item) => (
                  <button
                    key={item.action}
                    type="button"
                    role="menuitem"
                    disabled={
                      !view.selection.length ||
                      (item.action === "group" && view.selection.length < 2)
                    }
                    className="flex w-full rounded px-2 py-1.5 text-left text-xs hover:bg-accent disabled:pointer-events-none disabled:opacity-45 focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-ring"
                    onClick={() => {
                      setContextMenuPosition(null);
                      runEditorAction(item.action);
                    }}
                  >
                    {item.label}
                  </button>
                ))}
              </div>
            )}
          </main>

          {/* Right Inspector Panel */}
          {inspectorCollapsed ? (
            <aside
              data-panel="inspector"
              style={{ width: 34 }}
              className="flex shrink-0 flex-col bg-card"
            >
              <button
                type="button"
                aria-label="Expand Inspector panel"
                title="Expand Inspector panel"
                onClick={() => setInspectorCollapsed(false)}
                className="flex h-8 items-center justify-center border-b border-border text-muted-foreground hover:bg-accent hover:text-foreground focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-ring"
              >
                <ChevronLeft aria-hidden="true" className="size-4" />
              </button>
            </aside>
          ) : (
            <>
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
                  runCommands("Resize Page", [
                    { type: "resize_page", page_id: pageId, width, height },
                  ]);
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
                onCollapse={() => {
                  commitInspectorRef.current?.();
                  setInspectorCollapsed(true);
                }}
                tool={tool}
                onCreateFramePreset={(w, h, name) => {
                  const eng = engineRef.current;
                  if (!eng) return;
                  try {
                    eng.create_frame_preset(w, h, name ?? null);
                    handleTransactionCommitted();
                  } catch (err) {
                    handleTransactionCommitted(err instanceof Error ? err.message : String(err));
                  }
                }}
              />
            </>
          )}
        </div>
      </div>

      {/* External File Conflict Dialog */}
      <Dialog open={pendingFileConflict !== null} onOpenChange={() => {}}>
        <DialogContent>
          <DialogHeader>
            <DialogTitle>File changed outside Vekta</DialogTitle>
            <DialogDescription>
              No data was written to &ldquo;{pendingFileConflict?.path}&rdquo;. Reload the current
              file, save your edits to another file, or overwrite the exact version Vekta observed.
              Overwrite will be rejected and ask again if the file changes again.
            </DialogDescription>
          </DialogHeader>
          <DialogFooter>
            <Button
              variant="ghost"
              onClick={() => {
                setPendingFileConflict(null);
                setConfirmConflictReload(false);
                conflictIntentRef.current = null;
              }}
            >
              Cancel
            </Button>
            <Button
              variant="secondary"
              disabled={!pendingFileConflict?.currentFingerprint}
              onClick={() => void reloadFileConflict()}
            >
              Reload
            </Button>
            <Button variant="secondary" onClick={() => void saveFileConflictAs()}>
              Save As
            </Button>
            <Button variant="destructive" onClick={() => void overwriteFileConflict()}>
              Overwrite
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      <Dialog open={confirmConflictReload} onOpenChange={() => {}}>
        <DialogContent>
          <DialogHeader>
            <DialogTitle>Discard unsaved edits and reload?</DialogTitle>
            <DialogDescription>
              Reloading replaces the open document with the external file and discards its unsaved
              edits. This cannot be undone.
            </DialogDescription>
          </DialogHeader>
          <DialogFooter>
            <Button variant="ghost" onClick={() => setConfirmConflictReload(false)}>
              Keep my edits
            </Button>
            <Button variant="destructive" onClick={() => void reloadFileConflict(true)}>
              Discard edits and reload
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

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
            <DialogTitle>
              {pendingRecovery?.kind === "degraded"
                ? "Recover snapshot copy?"
                : "Recover unsaved work?"}
            </DialogTitle>
            <DialogDescription>
              {pendingRecovery?.kind === "degraded" ? (
                <>
                  Vekta found a recovery snapshot
                  {pendingRecovery?.file_path
                    ? ` (${pendingRecovery.file_path})`
                    : " (Untitled)"}{" "}
                  that cannot be fully restored (
                  {pendingRecovery.degraded_reason === "budget_exhausted"
                    ? "its history exceeds the supported recovery budget"
                    : pendingRecovery.degraded_reason === "history_invalid"
                      ? "its undo history is invalid"
                      : "its recovery journal is invalid"}
                  ). Restoring it opens the last valid snapshot (revision{" "}
                  {pendingRecovery.original_revision ?? "?"}) as a separate document: journal
                  changes after that revision may be missing, undo history will start empty, and
                  saving requires choosing a destination with Save As. The original recovery files
                  are preserved.
                </>
              ) : (
                <>
                  Vekta found an unretired recovery journal from a previous session
                  {pendingRecovery?.file_path ? ` (${pendingRecovery.file_path})` : " (Untitled)"}.
                  Restore your uncommitted changes or discard them?
                </>
              )}
            </DialogDescription>
          </DialogHeader>
          <DialogFooter>
            <Button variant="secondary" onClick={() => void handleRecoverSession(false)}>
              Discard
            </Button>
            <Button variant="default" onClick={() => void handleRecoverSession(true)}>
              {pendingRecovery?.kind === "degraded" ? "Recover snapshot copy" : "Recover"}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      {/* Browser file import (Phase 3W): native builds use dialogs. */}
      <input
        ref={browserFileInputRef}
        type="file"
        accept=".vekta"
        aria-hidden="true"
        tabIndex={-1}
        className="hidden"
        onChange={(e) => {
          const file = e.target.files?.[0] ?? null;
          e.target.value = "";
          const resolve = browserFileResolverRef.current;
          browserFileResolverRef.current = null;
          resolve?.(file);
        }}
      />

      {/* Original-evidence retirement prompt (after first save of a degraded recovery) */}
      <Dialog open={showRetireOriginalPrompt}>
        <DialogContent>
          <DialogHeader>
            <DialogTitle>Remove original recovery files?</DialogTitle>
            <DialogDescription>
              The recovered document is saved. The original pre-recovery files are no longer needed
              and can be removed. Keeping them is always safe.
            </DialogDescription>
          </DialogHeader>
          <DialogFooter>
            <Button
              variant="secondary"
              onClick={() => {
                setShowRetireOriginalPrompt(false);
                degradedOriginalRef.current = null;
              }}
            >
              Keep files
            </Button>
            <Button
              variant="default"
              onClick={() => {
                const degraded = degradedOriginalRef.current;
                setShowRetireOriginalPrompt(false);
                if (!degraded) return;
                void (async () => {
                  try {
                    await retireOriginalRecoveryNative({
                      documentId: degraded.originalDocumentId,
                      snapshotSha256: degraded.snapshotSha256,
                      newDocumentId: degraded.newDocumentId,
                    });
                    degradedOriginalRef.current = null;
                  } catch (err) {
                    setStatusError(err instanceof Error ? err.message : String(err));
                  }
                })();
              }}
            >
              Remove original files
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </TooltipProvider>
  );
}
